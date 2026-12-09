//! CPU rendering of the layer stack with a cache.
//!
//! The keys are chained: `acc₀ = H(source)`, for a layer `out = H(acc_in ‖ content)`,
//! `acc_out = H(out ‖ blend ‖ opacity ‖ mask)`. So a change to layer N invalidates only N and above,
//! and a change to opacity / blend / mask — only re-mixing (the effect output comes from the cache).
use crate::Accel;
use crate::adjust::apply_adjustments_at;
use crate::blend::{mix_layer, source_over};
use crate::pipeline::{EffectSettings, run_with};
use crate::postfx::apply_post_at;
use crate::registry::get;
use gc_core::{BlendMode, Document, EffectInstance, Image, Layer, LayerId, LayerKind, Mask};
use std::borrow::Cow;
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

type Key = [u8; 32];

/// Apply an effect layer: pre adjustments → algorithm (with the pipeline) → post FX.
pub fn apply_effect_instance(e: &EffectInstance, img: &Image) -> Result<Image, String> {
    apply_effect_instance_with(e, img, None)
}

/// The same with the accelerator (GPU) for the supported parts.
pub fn apply_effect_instance_with(
    e: &EffectInstance,
    img: &Image,
    accel: Option<&dyn Accel>,
) -> Result<Image, String> {
    apply_effect_instance_at(e, img, accel, 1.0)
}

/// The same on an image `k` times larger than the one the layer was set up on
/// (high-quality export): pixel sizes of the effect, its adjustments and post FX grow `k` times.
pub fn apply_effect_instance_at(
    e: &EffectInstance,
    img: &Image,
    accel: Option<&dyn Accel>,
    k: f32,
) -> Result<Image, String> {
    let effect = get(&e.algo_id).ok_or_else(|| format!("unknown algorithm '{}'", e.algo_id))?;
    let pre = apply_adjustments_at(img, &e.pre, accel, k);
    let settings = EffectSettings {
        palette: e.palette.clone(),
        color_depth: e.color_depth,
        dpi_scale: e.dpi_scale,
        lum_threshold: e.lum_threshold,
        seed: e.seed,
        phase: e.phase,
        res_scale: k,
    };
    let out = run_with(effect, &pre, &settings, &e.params, accel);
    Ok(apply_post_at(&out, &e.post, e.seed, accel, k))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RenderStats {
    /// How many times a layer output was actually computed (effect / adjustment).
    pub layer_runs: u64,
    pub cache_hits: u64,
}

pub struct Rendered {
    pub image: Arc<Image>,
    /// Layers that failed to apply (skipped), with the reason.
    pub errors: Vec<(LayerId, String)>,
}

struct Entry {
    image: Arc<Image>,
    bytes: usize,
    tick: u64,
}

/// Text layer rasters by content key (and document size).
type TextCache = HashMap<Key, Option<Arc<crate::typeset::Raster>>>;

/// Pixels of a layer with its own alpha: a picture (borrowed) or a text raster.
enum Pix<'a> {
    Image(&'a gc_core::ImageLayer),
    Text(Arc<crate::typeset::Raster>),
}

impl Pix<'_> {
    fn parts(&self) -> (&Image, i32, i32) {
        match self {
            Pix::Image(im) => (&im.image, im.x, im.y),
            Pix::Text(r) => (&r.image, r.x, r.y),
        }
    }
}

/// The alpha of `img` at position (x, y) into the mask (maximum with what is already there).
fn stamp_alpha(m: &mut Mask, img: &Image, x: i32, y: i32) {
    let (w, h) = (m.width as i64, m.height as i64);
    for (ix, iy, p) in img.enumerate_pixels() {
        let (dx, dy) = (x as i64 + ix as i64, y as i64 + iy as i64);
        if dx >= 0 && dy >= 0 && dx < w && dy < h {
            let i = (dy * w + dx) as usize;
            m.data[i] = m.data[i].max(p.0[3]);
        }
    }
}

/// The product of two masks of the same size.
fn multiply(a: &Mask, b: &Mask) -> Mask {
    let mut out = a.clone();
    for (o, v) in out.data.iter_mut().zip(b.data.iter()) {
        *o = ((*o as u32 * *v as u32 + 127) / 255) as u8;
    }
    out
}

/// The clipping mask base is the nearest lower unclipped layer.
enum Base {
    /// The base acts on the whole frame (an effect / adjustment without a mask).
    Full,
    /// The base is hidden — the clipped layers are not visible either.
    Hidden,
    Alpha(Mask),
}

pub struct Renderer {
    accel: Option<Arc<dyn Accel>>,
    /// How many times larger the rendered document is than the one it was set up on
    /// (see [`Renderer::set_res_scale`]).
    res_scale: f32,
    cache: HashMap<Key, Entry>,
    text: TextCache,
    failures: HashMap<Key, String>,
    limit: usize,
    used: usize,
    tick: u64,
    stats: RenderStats,
}

fn hash_parts(parts: &[&[u8]]) -> Key {
    let mut h = blake3::Hasher::new();
    for p in parts {
        h.update(&(p.len() as u64).to_le_bytes());
        if p.len() > 1 << 20 {
            h.update_rayon(p);
        } else {
            h.update(p);
        }
    }
    *h.finalize().as_bytes()
}

/// The layer content without its own blend/opacity/mask: parameters + pixels of nested layers.
fn content_key(l: &Layer) -> Key {
    let json = serde_json::to_vec(&l.kind).expect("layer serializes");
    let mut h = blake3::Hasher::new();
    h.update(&json);
    l.walk(&mut |sub| {
        if let LayerKind::Image(im) = &sub.kind {
            h.update(&[1]);
            h.update(&im.image.width().to_le_bytes());
            h.update_rayon(im.image.as_raw());
        }
        if sub.id != l.id
            && let Some(m) = &sub.mask
        {
            h.update(&[2]);
            h.update(&sub.id.to_le_bytes());
            h.update_rayon(&m.data);
        }
    });
    *h.finalize().as_bytes()
}

fn composite_key(out: &Key, l: &Layer) -> Key {
    let blend = serde_json::to_vec(&l.blend).expect("blend serializes");
    let mask: Vec<u8> = l.mask.as_ref().map_or(vec![0], |m| {
        let mut v = vec![1];
        v.extend_from_slice(&m.width.to_le_bytes());
        v.extend_from_slice(&m.data);
        v
    });
    let falloff = l.falloff.as_ref().map_or(vec![0], |f| {
        serde_json::to_vec(f).expect("falloff serializes")
    });
    let style = l
        .style
        .as_deref()
        .filter(|s| s.is_active())
        .map_or(vec![0], |s| {
            serde_json::to_vec(s).expect("style serializes")
        });
    hash_parts(&[
        out,
        &blend,
        &l.opacity.to_le_bytes(),
        &mask,
        &falloff,
        &style,
    ])
}

fn panic_text(p: Box<dyn std::any::Any + Send>) -> String {
    p.downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| p.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "panic".into())
}

impl Renderer {
    pub fn new(limit_bytes: usize) -> Self {
        Self {
            accel: None,
            res_scale: 1.0,
            cache: HashMap::new(),
            text: HashMap::new(),
            failures: HashMap::new(),
            limit: limit_bytes,
            used: 0,
            tick: 0,
            stats: RenderStats::default(),
        }
    }

    /// Render with the accelerator (GPU); unsupported operations take the CPU path.
    pub fn with_accel(limit_bytes: usize, accel: Arc<dyn Accel>) -> Self {
        Self {
            accel: Some(accel),
            ..Self::new(limit_bytes)
        }
    }

    /// Turn the accelerator on/off; the cache is cleared because GPU and CPU results may
    /// differ by ±1.
    pub fn set_accel(&mut self, accel: Option<Arc<dyn Accel>>) {
        self.accel = accel;
        self.clear();
    }

    /// Render a document enlarged `k` times (high-quality export): effects, adjustments and
    /// post FX adapt their pixel sizes. The cache is cleared.
    pub fn set_res_scale(&mut self, k: f32) {
        self.res_scale = if k.is_finite() && k > 0.0 { k } else { 1.0 };
        self.clear();
    }

    pub fn has_accel(&self) -> bool {
        self.accel.is_some()
    }

    pub fn stats(&self) -> RenderStats {
        self.stats
    }

    pub fn cached_bytes(&self) -> usize {
        self.used
    }

    pub fn set_limit(&mut self, limit_bytes: usize) {
        self.limit = limit_bytes;
        self.evict(0);
    }

    /// Cache access counter (for [`Renderer::forget_before`]).
    pub fn tick(&self) -> u64 {
        self.tick
    }

    /// Forget the entries not touched since `tick`: video frames do not repeat, so
    /// the previous frame's intermediate results would only take memory.
    pub fn forget_before(&mut self, tick: u64) {
        self.cache.retain(|_, e| e.tick > tick);
        self.used = self.cache.values().map(|e| e.bytes).sum();
    }

    pub fn clear(&mut self) {
        self.cache.clear();
        self.text.clear();
        self.failures.clear();
        self.used = 0;
    }

    /// The raster of a text layer (cached by content and document size).
    fn text_raster(
        &mut self,
        l: &Layer,
        t: &gc_core::TextLayer,
        w: u32,
        h: u32,
    ) -> Option<Arc<crate::typeset::Raster>> {
        let k = hash_parts(&[&content_key(l), &w.to_le_bytes(), &h.to_le_bytes()]);
        if self.text.len() > 64 {
            self.text.clear();
        }
        self.text
            .entry(k)
            .or_insert_with(|| crate::typeset::rasterize(t, w, h).map(Arc::new))
            .clone()
    }

    /// Pixels of a layer with its own alpha (picture, text).
    fn placed<'a>(&mut self, l: &'a Layer, w: u32, h: u32) -> Option<Pix<'a>> {
        match &l.kind {
            LayerKind::Image(im) => Some(Pix::Image(im)),
            LayerKind::Text(t) => self.text_raster(l, t, w, h).map(Pix::Text),
            LayerKind::Path(p) => {
                let k = hash_parts(&[&content_key(l), &w.to_le_bytes(), &h.to_le_bytes()]);
                if self.text.len() > 64 {
                    self.text.clear();
                }
                self.text
                    .entry(k)
                    .or_insert_with(|| crate::path::rasterize(p, w, h).map(Arc::new))
                    .clone()
                    .map(Pix::Text)
            }
            _ => None,
        }
    }

    /// The layer's alpha as a clipping base (ignoring visibility).
    fn base_alpha(&mut self, l: &Layer, w: u32, h: u32) -> Option<Mask> {
        let own = match &l.kind {
            LayerKind::Image(_) | LayerKind::Text(_) | LayerKind::Path(_) => {
                let mut m = Mask::filled(w, h, 0);
                if let Some(p) = self.placed(l, w, h) {
                    let (img, x, y) = p.parts();
                    stamp_alpha(&mut m, img, x, y);
                }
                Some(m)
            }
            LayerKind::Group { children } => {
                // The union of the alphas of pictures and texts inside (if there are none — the whole frame).
                let mut m: Option<Mask> = None;
                let mut stack: Vec<&Layer> = children.iter().collect();
                while let Some(c) = stack.pop() {
                    if !c.visible {
                        continue;
                    }
                    if let Some(ch) = c.children() {
                        stack.extend(ch.iter());
                    } else if let Some(p) = self.placed(c, w, h) {
                        let (img, x, y) = p.parts();
                        stamp_alpha(m.get_or_insert_with(|| Mask::filled(w, h, 0)), img, x, y);
                    }
                }
                m
            }
            _ => None,
        };
        let eff = crate::falloff::effective_mask(l, w, h);
        match (own, eff) {
            (None, None) => None,
            (Some(a), None) => Some(a),
            (None, Some(e)) => Some(e.into_owned()),
            (Some(a), Some(e)) => Some(multiply(&a, &e)),
        }
    }

    /// The output of an effect layer for input `acc` (from the cache or computed). `None` — the effect failed
    /// (the error is recorded).
    fn effect_out(
        &mut self,
        l: &Layer,
        acc: &Arc<Image>,
        out_key: Key,
        errors: &mut Vec<(LayerId, String)>,
    ) -> Option<Arc<Image>> {
        if let Some(o) = self.lookup(&out_key) {
            return Some(o);
        }
        let LayerKind::Effect(e) = &l.kind else {
            return None;
        };
        self.stats.layer_runs += 1;
        let (accel, k) = (self.accel.as_deref(), self.res_scale);
        let res = catch_unwind(AssertUnwindSafe(|| {
            apply_effect_instance_at(e, acc, accel, k)
        }))
        .unwrap_or_else(|p| Err(panic_text(p)));
        match res {
            Ok(img) => {
                let o = Arc::new(img);
                self.store(out_key, &o);
                Some(o)
            }
            Err(msg) => {
                errors.push((l.id, msg.clone()));
                self.failures.insert(out_key, msg);
                None
            }
        }
    }

    /// The layer shape for the style: picture / text — their alpha × mask (with clipping);
    /// effect / adjustment / group — the mask or the whole frame.
    fn style_shape(
        &mut self,
        l: &Layer,
        mask: Option<&Mask>,
        w: u32,
        h: u32,
    ) -> crate::style::Plane {
        match &l.kind {
            LayerKind::Image(_) | LayerKind::Text(_) | LayerKind::Path(_) => {
                let mut m = Mask::filled(w, h, 0);
                if let Some(p) = self.placed(l, w, h) {
                    let (img, x, y) = p.parts();
                    stamp_alpha(&mut m, img, x, y);
                }
                let m = match mask {
                    Some(k) => multiply(&m, k),
                    None => m,
                };
                crate::style::Plane::from_mask(Some(&m), w, h)
            }
            _ => crate::style::Plane::from_mask(mask, w, h),
        }
    }

    /// The effective mask of layer `layers[i]` (painted × falloff × clipping base).
    /// `None` — the base is hidden, the layer has no effect; `Some(None)` — applies everywhere.
    fn layer_mask<'a>(
        &mut self,
        layers: &'a [Layer],
        i: usize,
        w: u32,
        h: u32,
    ) -> Option<Option<Cow<'a, Mask>>> {
        let l = &layers[i];
        let own = crate::falloff::effective_mask(l, w, h);
        let base = if l.clip {
            (0..i).rev().find(|&j| !layers[j].clip)
        } else {
            None
        };
        let Some(j) = base else {
            return Some(own);
        };
        match self.base(&layers[j], w, h) {
            Base::Hidden => None,
            Base::Full => Some(own),
            Base::Alpha(m) => Some(Some(Cow::Owned(match own {
                Some(o) => multiply(&o, &m),
                None => m,
            }))),
        }
    }

    fn base(&mut self, l: &Layer, w: u32, h: u32) -> Base {
        if !l.visible {
            return Base::Hidden;
        }
        match self.base_alpha(l, w, h) {
            Some(m) => Base::Alpha(m),
            None => Base::Full,
        }
    }

    fn lookup(&mut self, k: &Key) -> Option<Arc<Image>> {
        self.tick += 1;
        let tick = self.tick;
        self.cache.get_mut(k).map(|e| {
            e.tick = tick;
            self.stats.cache_hits += 1;
            e.image.clone()
        })
    }

    fn evict(&mut self, incoming: usize) {
        while self.used + incoming > self.limit && !self.cache.is_empty() {
            let oldest = *self
                .cache
                .iter()
                .min_by_key(|(_, e)| e.tick)
                .map(|(k, _)| k)
                .expect("non-empty");
            let e = self.cache.remove(&oldest).expect("present");
            self.used -= e.bytes;
        }
    }

    fn store(&mut self, k: Key, image: &Arc<Image>) {
        let bytes = image.as_raw().len();
        if bytes > self.limit || self.cache.contains_key(&k) {
            return;
        }
        self.evict(bytes);
        self.tick += 1;
        self.used += bytes;
        self.cache.insert(
            k,
            Entry {
                image: image.clone(),
                bytes,
                tick: self.tick,
            },
        );
    }

    pub fn render(&mut self, doc: &Document) -> Rendered {
        self.render_cancellable(doc, &AtomicBool::new(false))
            .expect("not cancelled")
    }

    /// `None` if `cancel` is set (checked between layers).
    pub fn render_cancellable(&mut self, doc: &Document, cancel: &AtomicBool) -> Option<Rendered> {
        let src = &doc.source;
        let key = hash_parts(&[
            &src.width().to_le_bytes(),
            &src.height().to_le_bytes(),
            src.as_raw(),
        ]);
        let mut errors = Vec::new();
        let (image, _) = self.render_list(&doc.layers, src.arc(), key, &mut errors, cancel)?;
        Some(Rendered { image, errors })
    }

    fn render_list(
        &mut self,
        layers: &[Layer],
        input: Arc<Image>,
        input_key: Key,
        errors: &mut Vec<(LayerId, String)>,
        cancel: &AtomicBool,
    ) -> Option<(Arc<Image>, Key)> {
        // Forward pass: the keys after each layer.
        let mut keys = Vec::with_capacity(layers.len());
        let mut k = input_key;
        // The clipping base key: content, mask, blend and visibility of the lower unclipped layer.
        let mut base_key: Option<Key> = None;
        for l in layers {
            let ck = content_key(l);
            let clip_base = if l.clip { base_key } else { None };
            if !l.clip {
                base_key = Some(hash_parts(&[
                    &ck,
                    &composite_key(&[0; 32], l),
                    &[l.visible as u8],
                ]));
            }
            if l.visible {
                let out = hash_parts(&[&k, &ck]);
                k = composite_key(&out, l);
                if let Some(b) = clip_base {
                    k = hash_parts(&[&k, &b]);
                }
                keys.push(Some((out, k)));
            } else {
                keys.push(None);
            }
        }
        // The topmost layer whose result is already cached.
        let mut start = 0;
        let mut acc = input;
        let mut acc_key = input_key;
        for i in (0..layers.len()).rev() {
            if let Some((_, ak)) = keys[i]
                && let Some(img) = self.lookup(&ak)
            {
                start = i + 1;
                acc = img;
                acc_key = ak;
                break;
            }
        }
        for (l, k) in layers[..start].iter().zip(&keys) {
            if let Some((out, _)) = k
                && let Some(msg) = self.failures.get(out)
            {
                errors.push((l.id, msg.clone()));
            }
        }
        for (i, l) in layers.iter().enumerate().skip(start) {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let Some((out_key, next_key)) = keys[i] else {
                continue;
            };
            let (w, h) = (acc.width(), acc.height());
            // The layer mask with clipping applied; a hidden base — the layer is skipped.
            let Some(mask) = self.layer_mask(layers, i, w, h) else {
                acc_key = next_key;
                self.store(acc_key, &acc);
                continue;
            };
            // Style: the layer shape; outer components go under the content.
            let style = l.style.as_deref().filter(|s| s.is_active());
            // An effect that draws over the photo, with a style or blend mode: the output first,
            // because the layer shape is what was drawn (output minus input), not the whole frame.
            let over = match &l.kind {
                LayerKind::Effect(e)
                    if crate::motion::draws_over(&e.algo_id)
                        && (style.is_some() || l.blend != BlendMode::Normal) =>
                {
                    match self.effect_out(l, &acc, out_key, errors) {
                        Some(out) => {
                            let drawn = crate::motion::drawn_alpha(&acc, &out);
                            let m = match mask.as_deref() {
                                Some(k) => multiply(&drawn, k),
                                None => drawn,
                            };
                            Some((out, m))
                        }
                        None => {
                            acc_key = next_key;
                            continue;
                        }
                    }
                }
                _ => None,
            };
            let shape = style.map(|_| match &over {
                Some((_, m)) => crate::style::Plane::from_mask(Some(m), w, h),
                None => self.style_shape(l, mask.as_deref(), w, h),
            });
            let opacity = l.opacity * style.map_or(1.0, |s| s.fill_opacity);
            let backdrop = match (style, &shape) {
                (Some(st), Some(a)) if st.shadow.enabled || st.outer_glow.enabled => {
                    let mut b = (*acc).clone();
                    crate::style::outer(&mut b, a, st, l.opacity);
                    Arc::new(b)
                }
                _ => acc.clone(),
            };
            acc = match &l.kind {
                LayerKind::Image(_) | LayerKind::Text(_) | LayerKind::Path(_) => {
                    match self.placed(l, w, h) {
                        Some(p) => {
                            let (img, x, y) = p.parts();
                            Arc::new(source_over(
                                &backdrop,
                                img,
                                x,
                                y,
                                l.blend,
                                opacity,
                                mask.as_deref(),
                            ))
                        }
                        None => backdrop,
                    }
                }
                LayerKind::Effect(_) if over.is_some() => {
                    let (out, m) = over.as_ref().expect("checked");
                    let out = match &l.falloff {
                        Some(f) if crate::falloff::has_color(l) => {
                            Arc::new(crate::falloff::apply_color(out, f))
                        }
                        _ => out.clone(),
                    };
                    let m = Some(m);
                    let mixed = self
                        .accel
                        .as_deref()
                        .and_then(|a| a.mix(&backdrop, &out, l.blend, opacity, m))
                        .unwrap_or_else(|| mix_layer(&backdrop, &out, l.blend, opacity, m));
                    Arc::new(mixed)
                }
                kind => {
                    let out = if let Some(o) = self.lookup(&out_key) {
                        o
                    } else if let LayerKind::Group { children } = kind {
                        let (o, _) =
                            self.render_list(children, acc.clone(), acc_key, errors, cancel)?;
                        self.store(out_key, &o);
                        o
                    } else {
                        self.stats.layer_runs += 1;
                        let (accel, k) = (self.accel.as_deref(), self.res_scale);
                        let res = catch_unwind(AssertUnwindSafe(|| match kind {
                            LayerKind::Effect(e) => apply_effect_instance_at(e, &acc, accel, k),
                            LayerKind::Adjustment(a) => Ok(apply_adjustments_at(&acc, a, accel, k)),
                            _ => unreachable!("image, text and group handled above"),
                        }))
                        .unwrap_or_else(|p| Err(panic_text(p)));
                        match res {
                            Ok(img) => {
                                let o = Arc::new(img);
                                self.store(out_key, &o);
                                o
                            }
                            Err(msg) => {
                                errors.push((l.id, msg.clone()));
                                self.failures.insert(out_key, msg);
                                acc_key = next_key;
                                continue;
                            }
                        }
                    };
                    // Colour by distance — on the layer output, before mixing.
                    let out = match &l.falloff {
                        Some(f) if crate::falloff::has_color(l) => {
                            Arc::new(crate::falloff::apply_color(&out, f))
                        }
                        _ => out,
                    };
                    if l.blend == BlendMode::Normal && opacity >= 1.0 && mask.is_none() {
                        out
                    } else {
                        let mask = mask.as_deref();
                        let mixed = self
                            .accel
                            .as_deref()
                            .and_then(|a| a.mix(&backdrop, &out, l.blend, opacity, mask))
                            .unwrap_or_else(|| mix_layer(&backdrop, &out, l.blend, opacity, mask));
                        Arc::new(mixed)
                    }
                }
            };
            if let (Some(st), Some(a)) = (style, &shape) {
                let mut img = Arc::unwrap_or_clone(acc);
                crate::style::inner(&mut img, a, st, l.opacity);
                acc = Arc::new(img);
            }
            acc_key = next_key;
            self.store(acc_key, &acc);
        }
        Some((acc, acc_key))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gc_core::{Adjustments, ImageLayer, Mask, ParamMap};
    use image::Rgba;

    fn src() -> Image {
        Image::from_fn(48, 32, |x, y| {
            Rgba([(x * 5) as u8, (y * 8) as u8, ((x + y) * 3) as u8, 255])
        })
    }

    fn fx(id: LayerId, algo: &str) -> Layer {
        Layer::new(
            id,
            algo,
            LayerKind::Effect(Box::new(EffectInstance::new(algo))),
        )
    }

    fn adj(id: LayerId, f: impl FnOnce(&mut Adjustments)) -> Layer {
        let mut a = Adjustments::default();
        f(&mut a);
        Layer::new(id, "adj", LayerKind::Adjustment(a))
    }

    fn doc(layers: Vec<Layer>) -> Document {
        let mut d = Document::new(src());
        d.layers = layers;
        d.next_id = 100;
        d
    }

    #[test]
    fn falloff_limits_layer_and_reuses_content() {
        let mut l = adj(1, |a| a.invert = true);
        l.falloff = Some(gc_core::Falloff {
            radius: 0.25,
            spread: 5.0,
            ..Default::default()
        });
        let d = doc(vec![l]);
        let mut r = Renderer::new(1 << 30);
        let img = r.render(&d).image;
        let s = &d.source;
        let inv = |p: Rgba<u8>| Rgba([255 - p[0], 255 - p[1], 255 - p[2], p[3]]);
        assert_eq!(
            *img.get_pixel(24, 16),
            inv(*s.get_pixel(24, 16)),
            "centre inverted"
        );
        assert_eq!(img.get_pixel(0, 0), s.get_pixel(0, 0), "corner untouched");
        let runs = r.stats().layer_runs;
        // A different centre: the layer output comes from the cache, but the result differs.
        let mut d2 = d.clone();
        d2.layers[0].falloff.as_mut().unwrap().center = [0.1, 0.1];
        let img2 = r.render(&d2).image;
        assert_eq!(r.stats().layer_runs, runs);
        assert_ne!(img, img2);
        assert_eq!(*img2.get_pixel(5, 3), inv(*s.get_pixel(5, 3)));
    }

    fn text(id: LayerId) -> Layer {
        let t = gc_core::TextLayer {
            text: "II".into(),
            size: 30.0,
            font: gc_core::FontRef {
                bold: true,
                ..Default::default()
            },
            x: 24.0,
            y: 16.0,
            ..Default::default()
        };
        Layer::new(id, "t", LayerKind::Text(Box::new(t)))
    }

    #[test]
    fn res_scale_enlarges_effects_and_adjustments() {
        // A 2× document rendered with res_scale 2 matches the 1× render pixel for pixel
        // when the source is a nearest-neighbour enlargement (blocks and blur both grow).
        let mut m = fx(1, "mosaic");
        if let LayerKind::Effect(e) = &mut m.kind {
            e.params = ParamMap::new().with("blockSize", 4.0);
        }
        let one = doc(vec![m.clone(), adj(2, |a| a.invert = true)]);
        let mut two = one.clone();
        two.source = crate::util::upscale_nearest(&one.source, 96, 64, 2).into();
        (two.width, two.height) = (96, 64);
        let small = Renderer::new(1 << 30).render(&one).image;
        let mut r = Renderer::new(1 << 30);
        r.set_res_scale(2.0);
        let big = r.render(&two).image;
        assert!(crate::util::downscale_box(&big, 2) == *small);
        // Without the scale the blocks stay 4 px and the picture changes.
        let plain = Renderer::new(1 << 30).render(&two).image;
        assert!(crate::util::downscale_box(&plain, 2) != *small);
    }

    #[test]
    fn text_layer_composites() {
        let d = doc(vec![text(1)]);
        let out = Renderer::new(1 << 30).render(&d).image;
        assert_eq!(out.get_pixel(0, 0), d.source.get_pixel(0, 0));
        let white = out.pixels().filter(|p| p.0 == [255, 255, 255, 255]).count();
        assert!(white > 20, "letters drawn: {white}");
    }

    #[test]
    fn clipped_layer_follows_base_alpha() {
        let inv = |p: &Rgba<u8>| Rgba([255 - p[0], 255 - p[1], 255 - p[2], p[3]]);
        let plain = Renderer::new(1 << 30).render(&doc(vec![text(1)])).image;
        let alpha = match Renderer::new(1 << 30).placed(&text(1), 48, 32) {
            Some(Pix::Text(r)) => r,
            _ => panic!("text raster"),
        };
        let a_at = |x: u32, y: u32| {
            let (lx, ly) = (x as i32 - alpha.x, y as i32 - alpha.y);
            if lx < 0
                || ly < 0
                || lx >= alpha.image.width() as i32
                || ly >= alpha.image.height() as i32
            {
                0
            } else {
                alpha.image.get_pixel(lx as u32, ly as u32)[3]
            }
        };
        let mut clipped = adj(2, |a| a.invert = true);
        clipped.clip = true;
        let mut r = Renderer::new(1 << 30);
        let out = r.render(&doc(vec![text(1), clipped.clone()])).image;
        let (mut inside, mut outside) = (0, 0);
        for (x, y, p) in out.enumerate_pixels() {
            match a_at(x, y) {
                0 => {
                    assert_eq!(p, plain.get_pixel(x, y), "untouched at {x},{y}");
                    outside += 1;
                }
                255 => {
                    assert_eq!(*p, inv(plain.get_pixel(x, y)), "inverted at {x},{y}");
                    inside += 1;
                }
                _ => {}
            }
        }
        assert!(inside > 20 && outside > 20);
        // Without clipping, the whole frame is inverted.
        let mut free = clipped.clone();
        free.clip = false;
        let all = r.render(&doc(vec![text(1), free])).image;
        assert!(
            all.enumerate_pixels()
                .all(|(x, y, p)| *p == inv(plain.get_pixel(x, y)))
        );
        // A hidden base — the clipped layer has no effect.
        let mut hidden = text(1);
        hidden.visible = false;
        let d = doc(vec![hidden, clipped.clone()]);
        assert_eq!(*r.render(&d).image, *d.source);
        // A clipped bottom layer acts as a normal one.
        let d = doc(vec![clipped]);
        let out = r.render(&d).image;
        assert_eq!(*out.get_pixel(3, 3), inv(d.source.get_pixel(3, 3)));
    }

    #[test]
    fn drawn_over_effects_blend_and_style_only_their_particles() {
        let grey = Image::from_pixel(200, 150, image::Rgba([128, 128, 128, 255]));
        let mk = |l: Layer| {
            let mut d = Document::new(grey.clone());
            d.layers = vec![l];
            d.next_id = 100;
            d
        };
        let plain = Renderer::new(1 << 30).render(&mk(fx(1, "confetti"))).image;
        // Pixels without particles and with them.
        let free: Vec<usize> = (0..(200 * 150))
            .filter(|&i| plain.as_raw()[i * 4..i * 4 + 3] == [128, 128, 128])
            .collect();
        let drawn = 200 * 150 - free.len();
        assert!(drawn > 50 && free.len() > 1000, "drawn {drawn}");
        // "Multiply" acts only on the confetti: the photo outside them does not darken (it used to be the whole frame).
        let mut l = fx(1, "confetti");
        l.blend = BlendMode::Multiply;
        let mul = Renderer::new(1 << 30).render(&mk(l)).image;
        assert!(free.iter().all(|&i| mul.as_raw()[i * 4] == 128));
        assert_ne!(*mul, *plain);
        // The shadow comes from the confetti: some free pixels darken, not none.
        let mut l = fx(1, "confetti");
        let mut st = gc_core::LayerStyle::default();
        st.shadow.enabled = true;
        st.shadow.distance = 4.0;
        st.shadow.size = 3.0;
        st.shadow.opacity = 1.0;
        l.style = Some(Box::new(st));
        let sh = Renderer::new(1 << 30).render(&mk(l)).image;
        let darker = free
            .iter()
            .filter(|&&i| (sh.as_raw()[i * 4] as i32) + 8 < 128)
            .count();
        assert!(darker > 20 && darker < free.len() / 2, "shadow {darker}");
    }

    #[test]
    fn layer_style_renders_and_caches() {
        let plain = Renderer::new(1 << 30).render(&doc(vec![text(1)])).image;
        // The shadow changes pixels outside the letters.
        let mut t = text(1);
        let mut st = gc_core::LayerStyle::default();
        st.shadow.enabled = true;
        st.shadow.distance = 3.0;
        st.shadow.size = 2.0;
        t.style = Some(Box::new(st.clone()));
        let shadowed = Renderer::new(1 << 30).render(&doc(vec![t.clone()])).image;
        let darker = plain
            .pixels()
            .zip(shadowed.pixels())
            .filter(|(a, b)| (b[0] as i32) + 10 < a[0] as i32)
            .count();
        assert!(darker > 20, "shadow pixels {darker}");
        // Fill opacity 0 + stroke: the background inside, the stroke at the edge.
        let mut st0 = gc_core::LayerStyle {
            fill_opacity: 0.0,
            ..Default::default()
        };
        st0.stroke.enabled = true;
        st0.stroke.size = 2.0;
        st0.stroke.position = gc_core::style::StrokePosition::Inside;
        st0.stroke.fill = gc_core::Fill::Solid {
            color: gc_palette::Rgb(255, 0, 0),
        };
        t.style = Some(Box::new(st0));
        let d = doc(vec![t]);
        let out = Renderer::new(1 << 30).render(&d).image;
        assert!(out.pixels().any(|p| p.0 == [255, 0, 0, 255]));
        assert!(
            out.pixels().all(|p| p.0 != [255, 255, 255, 255]),
            "no white fill"
        );
        // Changing an effect's style does not recompute the effect itself.
        let mut e = fx(2, "atkinson");
        let mut es = gc_core::LayerStyle::default();
        es.stroke.enabled = true;
        es.stroke.position = gc_core::style::StrokePosition::Inside;
        e.style = Some(Box::new(es));
        let mut d = doc(vec![e]);
        let mut r = Renderer::new(1 << 30);
        let a = r.render(&d).image;
        let runs = r.stats().layer_runs;
        d.layers[0].style.as_mut().unwrap().stroke.size = 2.0;
        let b = r.render(&d).image;
        assert_eq!(r.stats().layer_runs, runs);
        assert_ne!(a, b);
    }

    #[test]
    fn empty_stack_is_source() {
        let d = doc(vec![]);
        assert_eq!(*Renderer::new(1 << 30).render(&d).image, *d.source);
    }

    #[test]
    fn cache_skips_unchanged_layers() {
        let mut d = doc(vec![
            adj(1, |a| a.contrast = 150.0),
            fx(2, "atkinson"),
            adj(3, |a| a.invert = true),
        ]);
        let mut r = Renderer::new(1 << 30);
        let first = r.render(&d).image;
        assert_eq!(r.stats().layer_runs, 3);
        assert_eq!(r.render(&d).image, first);
        assert_eq!(r.stats().layer_runs, 3, "fully cached");
        // Top layer opacity: only re-mixing.
        d.layers[2].opacity = 0.5;
        r.render(&d);
        assert_eq!(r.stats().layer_runs, 3);
        // Layer 2 parameter → layers 2 and 3 are recomputed.
        if let LayerKind::Effect(e) = &mut d.layers[1].kind {
            e.params = ParamMap::new().with("errorReduction", 1.5);
        }
        r.render(&d);
        assert_eq!(r.stats().layer_runs, 5);
    }

    #[test]
    fn group_equals_flat_stack() {
        let flat = doc(vec![fx(1, "floyd-steinberg"), adj(2, |a| a.hue = 90.0)]);
        let mut g = Layer::new(
            3,
            "g",
            LayerKind::Group {
                children: flat.layers.clone(),
            },
        );
        g.opacity = 1.0;
        let grouped = doc(vec![g]);
        let a = Renderer::new(1 << 30).render(&flat).image;
        let b = Renderer::new(1 << 30).render(&grouped).image;
        assert_eq!(a, b);
    }

    #[test]
    fn hidden_layers_masks_and_images() {
        let mut d = doc(vec![adj(1, |a| a.invert = true)]);
        d.layers[0].visible = false;
        let mut r = Renderer::new(1 << 30);
        assert_eq!(*r.render(&d).image, *d.source);
        d.layers[0].visible = true;
        d.layers[0].mask = Some(Mask::filled(48, 32, 0));
        assert_eq!(*r.render(&d).image, *d.source, "zero mask hides layer");
        let im = Image::from_pixel(4, 4, Rgba([255, 0, 0, 255]));
        d.layers.push(Layer::new(
            2,
            "img",
            LayerKind::Image(ImageLayer {
                image: im.into(),
                x: 10,
                y: 5,
            }),
        ));
        let out = r.render(&d).image;
        assert_eq!(out.get_pixel(11, 6).0, [255, 0, 0, 255]);
        assert_eq!(out.get_pixel(0, 0), d.source.get_pixel(0, 0));
    }

    #[test]
    fn failing_layer_is_skipped_and_reported() {
        let d = doc(vec![fx(1, "no-such-algo"), adj(2, |a| a.invert = true)]);
        let mut r = Renderer::new(1 << 30);
        let res = r.render(&d);
        assert_eq!(res.errors.len(), 1);
        assert_eq!(res.errors[0].0, 1);
        let only_invert = doc(vec![adj(2, |a| a.invert = true)]);
        assert_eq!(res.image, Renderer::new(1 << 30).render(&only_invert).image);
        // The error is reported even with a fully cached render.
        assert_eq!(r.render(&d).errors.len(), 1);
    }

    #[test]
    fn forget_before_keeps_only_recent() {
        let mut d = doc(vec![fx(1, "atkinson"), adj(2, |a| a.invert = true)]);
        let mut r = Renderer::new(1 << 30);
        r.render(&d);
        let t = r.tick();
        d.source = Image::from_pixel(d.width, d.height, image::Rgba([7, 7, 7, 255])).into();
        r.render(&d);
        let both = r.cached_bytes();
        r.forget_before(t);
        assert!(r.cached_bytes() > 0 && r.cached_bytes() < both);
    }

    #[test]
    fn zero_limit_and_cancel() {
        let d = doc(vec![fx(1, "atkinson"), adj(2, |a| a.invert = true)]);
        let mut r = Renderer::new(0);
        let a = r.render(&d).image;
        assert_eq!(r.cached_bytes(), 0);
        assert_eq!(r.render(&d).image, a);
        assert_eq!(r.stats().layer_runs, 4);
        let mut small = Renderer::new(48 * 32 * 4 * 2);
        small.render(&d);
        assert!(small.cached_bytes() <= 48 * 32 * 4 * 2);
        let cancel = AtomicBool::new(true);
        assert!(r.render_cancellable(&d, &cancel).is_none());
    }
}
