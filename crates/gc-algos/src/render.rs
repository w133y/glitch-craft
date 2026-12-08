//! CPU-рендер стеку шарів із кешем.
//!
//! Ключі ланцюжкові: `acc₀ = H(source)`, для шару `out = H(acc_in ‖ content)`,
//! `acc_out = H(out ‖ blend ‖ opacity ‖ mask)`. Тому зміна шару N інвалідує лише N і вище,
//! а зміна opacity / blend / маски — лише перезмішування (вихід ефекту береться з кешу).
use crate::Accel;
use crate::adjust::apply_adjustments_with;
use crate::blend::{mix_layer, source_over};
use crate::pipeline::{EffectSettings, run_with};
use crate::postfx::apply_post_with;
use crate::registry::get;
use gc_core::{BlendMode, Document, EffectInstance, Image, Layer, LayerId, LayerKind};
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

type Key = [u8; 32];

/// Застосувати шар-ефект: pre-корекції → алгоритм (з пайплайном) → post-FX.
pub fn apply_effect_instance(e: &EffectInstance, img: &Image) -> Result<Image, String> {
    apply_effect_instance_with(e, img, None)
}

/// Те саме з прискорювачем (GPU) для підтримуваних частин.
pub fn apply_effect_instance_with(
    e: &EffectInstance,
    img: &Image,
    accel: Option<&dyn Accel>,
) -> Result<Image, String> {
    let effect = get(&e.algo_id).ok_or_else(|| format!("unknown algorithm '{}'", e.algo_id))?;
    let pre = apply_adjustments_with(img, &e.pre, accel);
    let settings = EffectSettings {
        palette: e.palette.clone(),
        color_depth: e.color_depth,
        dpi_scale: e.dpi_scale,
        lum_threshold: e.lum_threshold,
        seed: e.seed,
    };
    let out = run_with(effect, &pre, &settings, &e.params, accel);
    Ok(apply_post_with(&out, &e.post, e.seed, accel))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RenderStats {
    /// Скільки разів реально обчислено вихід шару (ефект / корекція).
    pub layer_runs: u64,
    pub cache_hits: u64,
}

pub struct Rendered {
    pub image: Arc<Image>,
    /// Шари, які не вдалося застосувати (пропущені), з причиною.
    pub errors: Vec<(LayerId, String)>,
}

struct Entry {
    image: Arc<Image>,
    bytes: usize,
    tick: u64,
}

pub struct Renderer {
    accel: Option<Arc<dyn Accel>>,
    cache: HashMap<Key, Entry>,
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

/// Вміст шару без його власних blend/opacity/маски: параметри + пікселі вкладених шарів.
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
    hash_parts(&[out, &blend, &l.opacity.to_le_bytes(), &mask, &falloff])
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
            cache: HashMap::new(),
            failures: HashMap::new(),
            limit: limit_bytes,
            used: 0,
            tick: 0,
            stats: RenderStats::default(),
        }
    }

    /// Рендер із прискорювачем (GPU); непідтримувані операції йдуть CPU-шляхом.
    pub fn with_accel(limit_bytes: usize, accel: Arc<dyn Accel>) -> Self {
        Self {
            accel: Some(accel),
            ..Self::new(limit_bytes)
        }
    }

    /// Увімкнути/вимкнути прискорювач; кеш очищується, бо GPU- і CPU-результати можуть
    /// відрізнятися на ±1.
    pub fn set_accel(&mut self, accel: Option<Arc<dyn Accel>>) {
        self.accel = accel;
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

    pub fn clear(&mut self) {
        self.cache.clear();
        self.failures.clear();
        self.used = 0;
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

    /// `None`, якщо `cancel` встановлено (перевіряється між шарами).
    pub fn render_cancellable(&mut self, doc: &Document, cancel: &AtomicBool) -> Option<Rendered> {
        let src = &doc.source;
        let key = hash_parts(&[
            &src.width().to_le_bytes(),
            &src.height().to_le_bytes(),
            src.as_raw(),
        ]);
        let mut errors = Vec::new();
        let (image, _) =
            self.render_list(&doc.layers, Arc::new(src.clone()), key, &mut errors, cancel)?;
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
        // Прямий прохід: ключі після кожного шару.
        let mut keys = Vec::with_capacity(layers.len());
        let mut k = input_key;
        for l in layers {
            if l.visible {
                let out = hash_parts(&[&k, &content_key(l)]);
                k = composite_key(&out, l);
                keys.push(Some((out, k)));
            } else {
                keys.push(None);
            }
        }
        // Найвищий шар, чий результат уже в кеші.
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
            acc = match &l.kind {
                LayerKind::Image(im) => {
                    let mask = crate::falloff::effective_mask(l, acc.width(), acc.height());
                    Arc::new(source_over(
                        &acc,
                        &im.image,
                        im.x,
                        im.y,
                        l.blend,
                        l.opacity,
                        mask.as_deref(),
                    ))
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
                        let accel = self.accel.as_deref();
                        let res = catch_unwind(AssertUnwindSafe(|| match kind {
                            LayerKind::Effect(e) => apply_effect_instance_with(e, &acc, accel),
                            LayerKind::Adjustment(a) => Ok(apply_adjustments_with(&acc, a, accel)),
                            _ => unreachable!("image and group handled above"),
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
                    // Колір за відстанню — на вихід шару, до змішування.
                    let out = match &l.falloff {
                        Some(f) if crate::falloff::has_color(l) => {
                            Arc::new(crate::falloff::apply_color(&out, f))
                        }
                        _ => out,
                    };
                    let mask = crate::falloff::effective_mask(l, acc.width(), acc.height());
                    if l.blend == BlendMode::Normal && l.opacity >= 1.0 && mask.is_none() {
                        out
                    } else {
                        let mask = mask.as_deref();
                        let mixed = self
                            .accel
                            .as_deref()
                            .and_then(|a| a.mix(&acc, &out, l.blend, l.opacity, mask))
                            .unwrap_or_else(|| mix_layer(&acc, &out, l.blend, l.opacity, mask));
                        Arc::new(mixed)
                    }
                }
            };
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
        // Інший центр: вихід шару з кешу, але результат інший.
        let mut d2 = d.clone();
        d2.layers[0].falloff.as_mut().unwrap().center = [0.1, 0.1];
        let img2 = r.render(&d2).image;
        assert_eq!(r.stats().layer_runs, runs);
        assert_ne!(img, img2);
        assert_eq!(*img2.get_pixel(5, 3), inv(*s.get_pixel(5, 3)));
    }

    #[test]
    fn empty_stack_is_source() {
        let d = doc(vec![]);
        assert_eq!(*Renderer::new(1 << 30).render(&d).image, d.source);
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
        // Opacity верхнього шару: лише перезмішування.
        d.layers[2].opacity = 0.5;
        r.render(&d);
        assert_eq!(r.stats().layer_runs, 3);
        // Параметр шару 2 → перерахунок шарів 2 і 3.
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
        assert_eq!(*r.render(&d).image, d.source);
        d.layers[0].visible = true;
        d.layers[0].mask = Some(Mask::filled(48, 32, 0));
        assert_eq!(*r.render(&d).image, d.source, "zero mask hides layer");
        let im = Image::from_pixel(4, 4, Rgba([255, 0, 0, 255]));
        d.layers.push(Layer::new(
            2,
            "img",
            LayerKind::Image(ImageLayer {
                image: im,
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
        // Помилка повідомляється й при повністю кешованому рендері.
        assert_eq!(r.render(&d).errors.len(), 1);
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
