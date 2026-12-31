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
use rayon::prelude::*;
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
        objects: e.objects.clone(),
    };
    let out = run_with(effect, &pre, &settings, &e.params, accel);
    let out = apply_post_at(&out, &e.post, e.seed, accel, k);
    Ok(if e.place.is_identity() {
        out
    } else {
        place_result(&out, img, &e.place)
    })
}

/// The effect result moved and scaled about the centre (`place`), nearest pixels; where it
/// does not reach, the layer input `fill` shows (the layer is blended over its own input).
pub fn place_result(out: &Image, fill: &Image, place: &gc_core::Place) -> Image {
    use rayon::prelude::*;
    let (w, h) = out.dimensions();
    let (wf, hf) = (w as f32, h as f32);
    let (cx, cy) = (wf / 2.0, hf / 2.0);
    let s = place.scale.abs().max(1e-3).copysign(place.scale);
    let (ox, oy) = (place.x * wf, place.y * hf);
    let src = out.as_raw();
    let wu = w as usize;
    let mut res = fill.clone();
    res.par_chunks_mut(wu * 4).enumerate().for_each(|(y, row)| {
        let sy = ((y as f32 + 0.5 - cy - oy) / s + cy).floor();
        if !(0.0..hf).contains(&sy) {
            return;
        }
        let sy = sy as usize;
        for x in 0..wu {
            let sx = ((x as f32 + 0.5 - cx - ox) / s + cx).floor();
            if !(0.0..wf).contains(&sx) {
                continue;
            }
            let i = (sy * wu + sx as usize) * 4;
            row[x * 4..x * 4 + 4].copy_from_slice(&src[i..i + 4]);
        }
    });
    res
}

/// What can be done to the objects of an effect taken apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ObjCaps {
    /// Particles with their own animation: sped up or stopped; resized as a whole.
    pub speed: bool,
    /// Pieces: stretched in width and height.
    pub stretch: bool,
    /// Given their own colour.
    pub color: bool,
    /// The fills a piece can be given (ids; their order is what `ObjEdit::fill` counts).
    pub fills: &'static [&'static str],
    /// The pieces follow the picture's detail: looked up at full size, where they are drawn.
    pub full_size: bool,
}

const PARTICLES: ObjCaps = ObjCaps {
    speed: true,
    stretch: false,
    color: false,
    fills: &[],
    full_size: false,
};

const PIECES: ObjCaps = ObjCaps {
    speed: false,
    stretch: true,
    color: true,
    fills: &[],
    full_size: true,
};

/// Effects made of pieces that can be taken apart (see [`crate::pieces`]).
const PIECE_EFFECTS: &[&str] = &[
    "triangle-mosaic",
    "hex-mosaic",
    "pentagon-mosaic",
    "low-poly",
    "circle-grid",
    "diamond-grid",
    "heart-grid",
    "grout-tiles",
    "ben-day",
    "glass-blocks",
    "stained-glass",
    "broken-glass",
    "truchet-tiles",
    "penrose-mosaic",
    "isometric-cubes",
    "phyllotaxis",
    "circle-packing",
    "bubble-wrap",
];

/// Shapes drawn from a list: moved, resized as a whole, hidden.
const SHAPES: ObjCaps = ObjCaps {
    speed: false,
    stretch: false,
    color: false,
    fills: &[],
    full_size: true,
};

/// What the effect's objects allow, if it can be taken apart.
pub fn object_caps(algo_id: &str) -> Option<ObjCaps> {
    if matches!(algo_id, "ornaments" | "light-orbs" | "contour-nodes") {
        Some(SHAPES)
    } else if crate::motion::draws_over(algo_id) {
        Some(PARTICLES)
    } else if algo_id == "editorial-grid" {
        Some(ObjCaps {
            fills: crate::lab::GRID_FILLS,
            ..PIECES
        })
    } else if PIECE_EFFECTS.contains(&algo_id) {
        Some(PIECES)
    } else if algo_id == "pixel-memory" {
        // Windows: moved and stretched; their look comes from where they were taken.
        Some(ObjCaps {
            color: false,
            ..PIECES
        })
    } else {
        None
    }
}

/// Effects that can be taken apart into objects.
pub fn has_objects(algo_id: &str) -> bool {
    object_caps(algo_id).is_some()
}

/// Where each object of the effect is drawn over `img` in this frame (for picking one on the
/// canvas). Hidden objects are not listed.
pub fn particle_objects(e: &EffectInstance, img: &Image) -> Vec<crate::ObjHit> {
    particle_objects_at(e, img, 1.0)
}

/// The same on an image `k` times the size the layer was set up on (a reduced copy for
/// picking: `k` < 1); the positions are in `img`'s pixels.
pub fn particle_objects_at(e: &EffectInstance, img: &Image, k: f32) -> Vec<crate::ObjHit> {
    let Some(effect) = get(&e.algo_id).filter(|_| has_objects(&e.algo_id)) else {
        return Vec::new();
    };
    // A layout follows the picture as the effect sees it, after its own adjustments.
    let pre;
    let img = if e.pre.is_identity() {
        img
    } else {
        pre = apply_adjustments_at(img, &e.pre, None, k);
        &pre
    };
    let probe = std::sync::Mutex::new(Vec::new());
    let settings = EffectSettings {
        palette: e.palette.clone(),
        color_depth: e.color_depth,
        dpi_scale: e.dpi_scale,
        lum_threshold: e.lum_threshold,
        seed: e.seed,
        phase: e.phase,
        res_scale: k,
        objects: e.objects.clone(),
    };
    crate::pipeline::run_probed(effect, img, &settings, &e.params, None, Some(&probe));
    let mut hits = probe.into_inner().unwrap_or_default();
    if !e.place.is_identity() {
        let (w, h) = (img.width() as f32, img.height() as f32);
        for o in &mut hits {
            [o.x, o.y] = e.place.apply([o.x, o.y], w, h);
            let s = e.place.scale.abs();
            o.r *= s;
            o.hw *= s;
            o.hh *= s;
        }
    }
    hits
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RenderStats {
    /// How many times a layer output was actually computed (effect / adjustment).
    pub layer_runs: u64,
    pub cache_hits: u64,
    /// Of `layer_runs`: effects run again on only the part of the frame that changed.
    pub partial_runs: u64,
}

/// An effect layer's last run: its settings (and how it ran), input and output — for running
/// it again on only what changed (see [`crate::partial`]).
struct LastRun {
    key: Key,
    input: Arc<Image>,
    output: Arc<Image>,
    tick: u64,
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

/// The cell an effect layer keeps whole at the edges of a picture or mask, when it is set to,
/// and whether whole cells are opaque. A moved result is off the grid: then none.
pub fn whole_cells(e: &EffectInstance, k: f32) -> Option<((u32, u32), bool)> {
    let solid = match e.cell_edges {
        gc_core::CellEdges::Cut => return None,
        gc_core::CellEdges::Soft => false,
        gc_core::CellEdges::Solid => true,
    };
    e.place.is_identity().then_some(())?;
    Some((effect_cell(e, k)?, solid))
}

/// The cell the effect draws in (its symbols, blocks or "pixels" of several pixels) on an
/// image `k` times the size the layer was set up on; `None` — single pixels or free shapes.
pub fn effect_cell(e: &EffectInstance, k: f32) -> Option<(u32, u32)> {
    let effect = get(&e.algo_id)?;
    if crate::motion::draws_over(&e.algo_id) {
        return None;
    }
    let s = EffectSettings {
        dpi_scale: e.dpi_scale,
        res_scale: k,
        ..EffectSettings::default()
    };
    crate::pipeline::cell_size(effect, &s, &e.params)
}

/// Each `cw`×`ch` cell (a grid from the top left corner) of a `w`×`h` plane of values — every
/// `step`-th byte of `data` — made whole: all of it takes its strongest value (`solid`: fully
/// opaque if it has any). A soft or slanted edge becomes steps along the cells, and a cell the
/// picture reaches at all is drawn whole, covering the picture's own edge under it.
fn snap_cells(data: &mut [u8], step: usize, w: u32, h: u32, ((cw, ch), solid): ((u32, u32), bool)) {
    let (w, h, cw, ch) = (
        w as usize,
        h as usize,
        cw.max(1) as usize,
        ch.max(1) as usize,
    );
    data.par_chunks_mut(w * ch * step).for_each(|band| {
        let rows = (band.len() / step).div_ceil(w).min(h);
        for x0 in (0..w).step_by(cw) {
            let x1 = (x0 + cw).min(w);
            let at = |x: usize, y: usize| (y * w + x) * step;
            let mut v = 0u8;
            for y in 0..rows {
                for x in x0..x1 {
                    if let Some(&a) = band.get(at(x, y)) {
                        v = v.max(a);
                    }
                }
            }
            if solid && v > 0 {
                v = 255;
            }
            for y in 0..rows {
                for x in x0..x1 {
                    if let Some(d) = band.get_mut(at(x, y)) {
                        *d = v;
                    }
                }
            }
        }
    });
}

/// The product of two masks of the same size.
fn multiply(a: &Mask, b: &Mask) -> Mask {
    let mut out = a.clone();
    for (o, v) in out.data.iter_mut().zip(b.data.iter()) {
        *o = ((*o as u32 * *v as u32 + 127) / 255) as u8;
    }
    out
}

/// The alpha channel of an image as a mask.
fn alpha_of(img: &Image) -> Mask {
    Mask {
        width: img.width(),
        height: img.height(),
        data: img
            .as_raw()
            .chunks(4)
            .map(|p| p[3])
            .collect::<Vec<u8>>()
            .into(),
    }
}

/// The image laid over an opaque grey `v` (straight alpha).
fn over_bg(img: &Image, v: u8) -> Image {
    let mut o = img.clone();
    o.par_chunks_mut(4).for_each(|p| {
        let a = p[3] as u32;
        for c in &mut p[..3] {
            *c = ((*c as u32 * a + v as u32 * (255 - a) + 127) / 255) as u8;
        }
        p[3] = 255;
    });
    o
}

/// The content's colours spread over its transparent surroundings (pull-push: averaged down a
/// pyramid, filled back up), alpha unchanged. Effects look at neighbours; without this they would
/// see black around a picture on transparency and fringe its edges.
fn bleed(img: &Image) -> Cow<'_, Image> {
    if img.as_raw().chunks(4).all(|p| p[3] == 255) {
        return Cow::Borrowed(img);
    }
    let (w, h) = (img.width() as usize, img.height() as usize);
    // Each level: straight colour and weight 0…1.
    let mut levels: Vec<(usize, usize, Vec<[f32; 4]>)> = vec![(
        w,
        h,
        img.as_raw()
            .chunks(4)
            .map(|p| [p[0] as f32, p[1] as f32, p[2] as f32, p[3] as f32 / 255.0])
            .collect(),
    )];
    while let Some((lw, lh, px)) = levels.last()
        && (*lw > 1 || *lh > 1)
    {
        let (nw, nh) = (lw.div_ceil(2), lh.div_ceil(2));
        let mut next = vec![[0.0f32; 4]; nw * nh];
        for (i, n) in next.iter_mut().enumerate() {
            let (x, y) = (i % nw * 2, i / nw * 2);
            let mut acc = [0.0f32; 4];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (sx, sy) = (x + dx, y + dy);
                if sx < *lw && sy < *lh {
                    let p = px[sy * lw + sx];
                    for c in 0..3 {
                        acc[c] += p[c] * p[3];
                    }
                    acc[3] += p[3];
                }
            }
            if acc[3] > 0.0 {
                *n = [
                    acc[0] / acc[3],
                    acc[1] / acc[3],
                    acc[2] / acc[3],
                    acc[3].min(1.0),
                ];
            }
        }
        levels.push((nw, nh, next));
    }
    // Back up: a pixel keeps its own colour by its weight and takes the rest from its parent.
    for l in (0..levels.len() - 1).rev() {
        let (upper, lower) = levels.split_at_mut(l + 1);
        let (lw, _, px) = &mut upper[l];
        let (pw, _, parent) = &lower[0];
        for (i, p) in px.iter_mut().enumerate() {
            let q = parent[(i / *lw / 2) * pw + i % *lw / 2];
            for c in 0..3 {
                p[c] = p[c] * p[3] + q[c] * (1.0 - p[3]);
            }
            p[3] = 1.0;
        }
    }
    let filled = &levels[0].2;
    let mut out = img.clone();
    for (p, f) in out.chunks_mut(4).zip(filled) {
        if p[3] == 0 {
            for c in 0..3 {
                p[c] = f[c].round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    Cow::Owned(out)
}

/// Difference matting: the same picture rendered over black and over white gives back its
/// colour and alpha. Light added on top (glows) keeps its hue: the alpha follows the brightest
/// channel.
fn matte(on_black: &Image, on_white: &Image) -> Image {
    let mut o = on_black.clone();
    o.par_chunks_mut(4)
        .zip(on_white.par_chunks(4))
        .for_each(|(b, w)| {
            let d = (0..3).map(|c| w[c].saturating_sub(b[c])).min().unwrap_or(0);
            let a = 255 - d as u32;
            if a == 0 {
                b.copy_from_slice(&[0; 4]);
                return;
            }
            for c in &mut b[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
            b[3] = a as u8;
        });
    o
}

/// Sharper edges for a drawn shape. The rough shape saturates early, so at the rim of a particle
/// it would also take in the photo under it. Where the particle's own colour is known (its fully
/// drawn core, carried a few pixels out) the edge alpha is how far the pixel moved towards that
/// colour.
fn refine_edges(input: &Image, out: &Image, m: &mut Mask) {
    let (w, h) = (m.width as usize, m.height as usize);
    let full = |x: usize, y: usize| m.data[y * w + x] == 255;
    let px = |img: &Image, i: usize| {
        let p = &img.as_raw()[i * 4..i * 4 + 3];
        [p[0] as f32, p[1] as f32, p[2] as f32]
    };
    let diff: Vec<u8> = input
        .as_raw()
        .chunks(4)
        .zip(out.as_raw().chunks(4))
        .map(|(a, b)| (0..3).map(|k| a[k].abs_diff(b[k])).max().unwrap_or(0))
        .collect();
    let mut col: Vec<Option<[f32; 3]>> = (0..w * h)
        .map(|i| {
            let (x, y) = (i % w, i / w);
            let inner = (x == 0 || full(x - 1, y))
                && (x + 1 == w || full(x + 1, y))
                && (y == 0 || full(x, y - 1))
                && (y + 1 == h || full(x, y + 1));
            // The middle of a thin stroke: it moved furthest of its neighbours.
            let ridge = || {
                (y.saturating_sub(1)..(y + 2).min(h)).all(|ny| {
                    (x.saturating_sub(1)..(x + 2).min(w)).all(|nx| diff[ny * w + nx] <= diff[i])
                })
            };
            (full(x, y) && (inner || ridge())).then(|| px(out, i))
        })
        .collect();
    let core: Vec<bool> = col.iter().map(Option::is_some).collect();
    for _ in 0..3 {
        let prev = col.clone();
        for (i, c) in col.iter_mut().enumerate() {
            if c.is_some() || m.data[i] == 0 {
                continue;
            }
            let (x, y) = (i % w, i / w);
            let (mut sum, mut n) = ([0.0f32; 3], 0.0);
            for (dx, dy) in [
                (-1, -1),
                (0, -1),
                (1, -1),
                (-1, 0),
                (1, 0),
                (-1, 1),
                (0, 1),
                (1, 1),
            ] {
                let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                if nx < 0 || ny < 0 || nx >= w as i64 || ny >= h as i64 {
                    continue;
                }
                if let Some(q) = prev[ny as usize * w + nx as usize] {
                    for k in 0..3 {
                        sum[k] += q[k];
                    }
                    n += 1.0;
                }
            }
            if n > 0.0 {
                *c = Some(sum.map(|v| v / n));
            }
        }
    }
    for (i, d) in m.data.iter_mut().enumerate() {
        let Some(c) = col[i].filter(|_| *d > 0 && !core[i]) else {
            continue;
        };
        let (a, b) = (px(input, i), px(out, i));
        let e: [f32; 3] = std::array::from_fn(|k| c[k] - a[k]);
        let ee: f32 = e.iter().map(|v| v * v).sum();
        // A particle much like the photo under it: the rough shape is all there is.
        if ee < 300.0 {
            continue;
        }
        let t: f32 = (0..3).map(|k| (b[k] - a[k]) * e[k]).sum::<f32>() / ee;
        *d = (t.clamp(0.0, 1.0) * 255.0).round() as u8;
    }
}

/// What an effect drew over its input: the colour difference and, on transparency, the alpha
/// it added.
fn drawn_shape(input: &Image, out: &Image) -> Mask {
    let mut m = crate::motion::drawn_alpha(input, out);
    refine_edges(input, out, &mut m);
    for ((d, a), b) in m
        .data
        .iter_mut()
        .zip(input.as_raw().chunks(4))
        .zip(out.as_raw().chunks(4))
    {
        *d = (*d).max(b[3].saturating_sub(a[3]));
    }
    m
}

/// A layer whose shape is what it draws: particles over the photo, an isolated group.
fn is_drawn(l: &Layer) -> bool {
    match &l.kind {
        LayerKind::Effect(e) => crate::motion::draws_over(&e.algo_id),
        LayerKind::Group { isolated, .. } => *isolated,
        _ => false,
    }
}

fn is_isolated(l: &Layer) -> bool {
    matches!(l.kind, LayerKind::Group { isolated: true, .. })
}

/// The base of a clipped layer: the nearest lower unclipped one.
fn clip_base(layers: &[Layer], i: usize) -> Option<usize> {
    if layers[i].clip {
        (0..i).rev().find(|&j| !layers[j].clip)
    } else {
        None
    }
}

/// The key of a transparent frame: where an isolated group starts.
fn clear_key(w: u32, h: u32) -> Key {
    hash_parts(&[b"transparent", &w.to_le_bytes(), &h.to_le_bytes()])
}

/// Whether a new group of these layers should be isolated: it holds pictures, text, paths or
/// particles, whose effects are meant for them alone.
pub fn wants_isolation(layers: &[Layer]) -> bool {
    let mut found = false;
    for l in layers {
        l.walk(&mut |s| {
            found |= match &s.kind {
                LayerKind::Image(_) | LayerKind::Text(_) | LayerKind::Path(_) => true,
                LayerKind::Effect(e) => crate::motion::draws_over(&e.algo_id),
                _ => false,
            };
        });
    }
    found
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
    /// The shapes of drawn layers that something is clipped to, by output key.
    shapes: HashMap<Key, Arc<Mask>>,
    text: TextCache,
    failures: HashMap<Key, String>,
    /// The last run of each effect layer that can be run on a piece (a few: they hold
    /// whole frames).
    last_runs: HashMap<LayerId, LastRun>,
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
    // An own SVG shape is named in the parameters: an edited file has the same name.
    if json.windows(5).any(|w| w == b"\"svg:") {
        h.update(&crate::motion::shapes::user_generation().to_le_bytes());
    }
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
            shapes: HashMap::new(),
            text: HashMap::new(),
            failures: HashMap::new(),
            last_runs: HashMap::new(),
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
        self.shapes.clear();
        self.last_runs.retain(|_, r| r.tick > tick);
    }

    pub fn clear(&mut self) {
        self.last_runs.clear();
        self.cache.clear();
        self.shapes.clear();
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
            LayerKind::Image(im) if im.round > 0.0 => {
                let k = hash_parts(&[&content_key(l), b"round"]);
                if self.text.len() > 64 {
                    self.text.clear();
                }
                self.text
                    .entry(k)
                    .or_insert_with(|| crate::path::round_image(im).map(Arc::new))
                    .clone()
                    .map(Pix::Text)
            }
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
            LayerKind::Group { children, .. } => {
                // The union of the alphas of pictures and texts inside (if there are none — the whole frame).
                let mut m: Option<Mask> = None;
                let mut stack: Vec<&Layer> = children.iter().collect();
                while let Some(c) = stack.pop() {
                    if !c.visible {
                        continue;
                    }
                    if let (true, Some(ch)) = (c.is_group(), c.children()) {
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
        iso: bool,
        errors: &mut Vec<(LayerId, String)>,
    ) -> Option<Arc<Image>> {
        if let Some(o) = self.lookup(&out_key) {
            return Some(o);
        }
        let LayerKind::Effect(e) = &l.kind else {
            return None;
        };
        self.stats.layer_runs += 1;
        // An effect that looks only nearby, run on this layer before with the same settings:
        // only the part of the frame where its input changed.
        let reach = (!iso)
            .then(|| crate::partial::local_reach(e, self.res_scale))
            .flatten();
        let run_key = reach.map(|_| hash_parts(&[&content_key(l), &self.res_scale.to_le_bytes()]));
        let piece = reach.zip(run_key).and_then(|((reach, align), key)| {
            let last = self
                .last_runs
                .get(&l.id)
                .filter(|r| r.key == key && r.input.dimensions() == acc.dimensions())?;
            let (w, h) = acc.dimensions();
            let Some(ch) = crate::partial::changed_rect(&last.input, acc) else {
                return Some(Ok((*last.output).clone()));
            };
            // Most of the frame: as fast to run it on the whole.
            let (p, _) = crate::partial::piece(ch, reach, align, w, h);
            let area = (p[2] - p[0]) as u64 * (p[3] - p[1]) as u64;
            (area * 10 <= w as u64 * h as u64 * 6).then(|| {
                let run = |img: &Image| self.run_effect(e, img, iso);
                crate::partial::recompute(&run, &last.output, acc, ch, reach, align)
            })
        });
        let partial = piece.is_some();
        let res = catch_unwind(AssertUnwindSafe(|| match piece {
            Some(r) => r,
            None => self.run_effect(e, acc, iso),
        }))
        .unwrap_or_else(|p| Err(panic_text(p)));
        match res {
            Ok(img) => {
                let o = Arc::new(img);
                self.store(out_key, &o);
                if partial {
                    self.stats.partial_runs += 1;
                }
                if let Some(key) = run_key {
                    self.remember_run(l.id, key, acc, &o);
                }
                Some(o)
            }
            Err(msg) => {
                errors.push((l.id, msg.clone()));
                self.failures.insert(out_key, msg);
                None
            }
        }
    }

    /// An effect on `acc`. Inside an isolated group particles have no photo to draw over, so they
    /// are drawn over black and over white and their own alpha is matted out.
    /// With whole cells, the alpha the effect carries over from a picture on transparency
    /// follows its cells.
    fn run_effect(&self, e: &EffectInstance, acc: &Image, iso: bool) -> Result<Image, String> {
        let (accel, k) = (self.accel.as_deref(), self.res_scale);
        let mut out = if iso && crate::motion::draws_over(&e.algo_id) {
            let on_black = apply_effect_instance_at(e, &over_bg(acc, 0), accel, k)?;
            let on_white = apply_effect_instance_at(e, &over_bg(acc, 255), accel, k)?;
            matte(&on_black, &on_white)
        } else if iso {
            apply_effect_instance_at(e, &bleed(acc), accel, k)?
        } else {
            apply_effect_instance_at(e, acc, accel, k)?
        };
        if let Some(c) = whole_cells(e, k) {
            let (w, h) = out.dimensions();
            let raw: &mut [u8] = &mut out;
            snap_cells(&mut raw[3..], 4, w, h, c);
        }
        Ok(out)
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
    /// `drawn` — the shape of a drawn base (particles, an isolated group).
    fn layer_mask<'a>(
        &mut self,
        layers: &'a [Layer],
        i: usize,
        w: u32,
        h: u32,
        drawn: Option<&Mask>,
    ) -> Option<Option<Cow<'a, Mask>>> {
        let l = &layers[i];
        let own = crate::falloff::effective_mask(l, w, h);
        let Some(j) = clip_base(layers, i) else {
            return Some(own);
        };
        match self.base(&layers[j], w, h, drawn) {
            Base::Hidden => None,
            Base::Full => Some(own),
            Base::Alpha(m) => Some(Some(Cow::Owned(match own {
                Some(o) => multiply(&o, &m),
                None => m,
            }))),
        }
    }

    fn base(&mut self, l: &Layer, w: u32, h: u32, drawn: Option<&Mask>) -> Base {
        if !l.visible {
            return Base::Hidden;
        }
        if is_drawn(l) {
            // Without a shape (the layer failed) nothing shows through.
            return match drawn {
                Some(d) => Base::Alpha(match crate::falloff::effective_mask(l, w, h) {
                    Some(m) => multiply(d, &m),
                    None => d.clone(),
                }),
                None => Base::Hidden,
            };
        }
        match self.base_alpha(l, w, h) {
            Some(m) => Base::Alpha(m),
            None => Base::Full,
        }
    }

    /// Keep the effect layer's last run (the oldest of too many goes: each holds two frames).
    fn remember_run(&mut self, id: LayerId, key: Key, input: &Arc<Image>, output: &Arc<Image>) {
        const KEEP: usize = 8;
        self.tick += 1;
        self.last_runs.insert(
            id,
            LastRun {
                key,
                input: input.clone(),
                output: output.clone(),
                tick: self.tick,
            },
        );
        while self.last_runs.len() > KEEP {
            let Some(old) = self.last_runs.iter().min_by_key(|r| r.1.tick).map(|r| *r.0) else {
                break;
            };
            self.last_runs.remove(&old);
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
        let (image, _) =
            self.render_list(&doc.layers, src.arc(), key, false, &mut errors, cancel)?;
        Some(Rendered { image, errors })
    }

    /// `iso` — inside an isolated group (the input is transparent where there is no content).
    fn render_list(
        &mut self,
        layers: &[Layer],
        input: Arc<Image>,
        input_key: Key,
        iso: bool,
        errors: &mut Vec<(LayerId, String)>,
        cancel: &AtomicBool,
    ) -> Option<(Arc<Image>, Key)> {
        // A picture with its own effects renders as an isolated group of it and them.
        let expanded = gc_core::expand_filters(layers);
        let layers = expanded.as_deref().unwrap_or(layers);
        let (w, h) = (input.width(), input.height());
        let clear = clear_key(w, h);
        // Forward pass: the keys after each layer.
        let mut keys = Vec::with_capacity(layers.len());
        let mut k = input_key;
        // The clipping base key: content, mask, blend and visibility of the lower unclipped layer.
        let mut base_key: Option<Key> = None;
        for l in layers {
            let ck = content_key(l);
            // An isolated group does not see what is below it.
            let out = hash_parts(&[if is_isolated(l) { &clear } else { &k }, &ck]);
            let clip_base = if l.clip { base_key } else { None };
            if !l.clip {
                // A drawn shape also depends on what the layer drew.
                let drawn: &[u8] = if is_drawn(l) { &out } else { &[] };
                base_key = Some(hash_parts(&[
                    &ck,
                    &composite_key(&[0; 32], l),
                    &[l.visible as u8],
                    drawn,
                ]));
            }
            if l.visible {
                // The group's picture does not depend on what is below, the composite does.
                let mixed = if is_isolated(l) {
                    hash_parts(&[&out, &k])
                } else {
                    out
                };
                k = composite_key(&mixed, l);
                if let Some(b) = clip_base {
                    k = hash_parts(&[&k, &b]);
                }
                keys.push(Some((out, k)));
            } else {
                keys.push(None);
            }
        }
        let bases: Vec<Option<usize>> = (0..layers.len()).map(|i| clip_base(layers, i)).collect();
        // Drawn layers that a visible layer is clipped to: their shapes are kept.
        let shaped: Vec<bool> = (0..layers.len())
            .map(|j| {
                is_drawn(&layers[j])
                    && bases
                        .iter()
                        .zip(layers)
                        .any(|(b, l)| *b == Some(j) && l.visible)
            })
            .collect();
        let shape_key = |j: usize| keys[j].map(|(out, _)| out);
        // The topmost layer whose result is already cached.
        let mut start = 0;
        let mut acc = input.clone();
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
        // A shape a layer above needs was forgotten: render from the bottom (the layer outputs
        // still come from the cache).
        let lost = (start..layers.len()).any(|i| {
            bases[i].is_some_and(|j| {
                j < start
                    && shaped[j]
                    && shape_key(j).is_some_and(|s| !self.shapes.contains_key(&s))
            })
        });
        if lost {
            start = 0;
            acc = input;
            acc_key = input_key;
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
            // An isolated group: its own picture on transparency.
            let iso_out = match &l.kind {
                LayerKind::Group {
                    children,
                    isolated: true,
                } => Some(match self.lookup(&out_key) {
                    Some(o) => o,
                    None => {
                        let empty = Arc::new(Image::new(w, h));
                        let (o, _) =
                            self.render_list(children, empty, clear, true, errors, cancel)?;
                        self.store(out_key, &o);
                        o
                    }
                }),
                _ => None,
            };
            if shaped[i] {
                let shape = match &iso_out {
                    Some(o) => Some(alpha_of(o)),
                    None => self
                        .effect_out(l, &acc, out_key, iso, errors)
                        .map(|o| drawn_shape(&acc, &o)),
                };
                if let Some(m) = shape {
                    if self.shapes.len() > 32 {
                        self.shapes.clear();
                    }
                    self.shapes.insert(out_key, Arc::new(m));
                }
            }
            // The layer mask with clipping applied; a hidden base — the layer is skipped.
            let drawn = bases[i]
                .filter(|&j| shaped[j])
                .and_then(shape_key)
                .and_then(|s| self.shapes.get(&s).cloned());
            let Some(mut mask) = self.layer_mask(layers, i, w, h, drawn.as_deref()) else {
                acc_key = next_key;
                self.store(acc_key, &acc);
                continue;
            };
            // Whole cells: the edge of the picture or mask follows the effect's cells.
            if let (LayerKind::Effect(e), Some(m)) = (&l.kind, &mut mask)
                && let Some(c) = whole_cells(e, self.res_scale)
            {
                snap_cells(&mut m.to_mut().data, 1, w, h, c);
            }
            // Style: the layer shape; outer components go under the content.
            let style = l.style.as_deref().filter(|s| s.is_active());
            // An effect that draws over the photo, with a style or blend mode: the output first,
            // because the layer shape is what was drawn (output minus input), not the whole frame.
            let over = match &l.kind {
                LayerKind::Effect(e)
                    if crate::motion::draws_over(&e.algo_id)
                        && (style.is_some() || l.blend != BlendMode::Normal) =>
                {
                    match self.effect_out(l, &acc, out_key, iso, errors) {
                        Some(out) => {
                            let drawn = drawn_shape(&acc, &out);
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
            let shape = style.map(|_| match (&over, &iso_out) {
                (Some((_, m)), _) => crate::style::Plane::from_mask(Some(m), w, h),
                (None, Some(o)) => {
                    let a = alpha_of(o);
                    let a = match mask.as_deref() {
                        Some(k) => multiply(&a, k),
                        None => a,
                    };
                    crate::style::Plane::from_mask(Some(&a), w, h)
                }
                (None, None) => self.style_shape(l, mask.as_deref(), w, h),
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
                LayerKind::Group { isolated: true, .. } => {
                    let o = iso_out.clone().expect("rendered above");
                    let o = match &l.falloff {
                        Some(f) if crate::falloff::has_color(l) => {
                            Arc::new(crate::falloff::apply_color(&o, f))
                        }
                        _ => o,
                    };
                    Arc::new(source_over(
                        &backdrop,
                        &o,
                        0,
                        0,
                        l.blend,
                        opacity,
                        mask.as_deref(),
                    ))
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
                    } else if let LayerKind::Group { children, .. } = kind {
                        let (o, _) =
                            self.render_list(children, acc.clone(), acc_key, iso, errors, cancel)?;
                        self.store(out_key, &o);
                        o
                    } else if let LayerKind::Effect(_) = kind {
                        // An effect — on a piece of the frame when it can be.
                        match self.effect_out(l, &acc, out_key, iso, errors) {
                            Some(o) => o,
                            None => {
                                acc_key = next_key;
                                continue;
                            }
                        }
                    } else {
                        self.stats.layer_runs += 1;
                        let (accel, k) = (self.accel.as_deref(), self.res_scale);
                        let res = catch_unwind(AssertUnwindSafe(|| match kind {
                            LayerKind::Adjustment(a) if iso => {
                                Ok(apply_adjustments_at(&bleed(&acc), a, accel, k))
                            }
                            LayerKind::Adjustment(a) => Ok(apply_adjustments_at(&acc, a, accel, k)),
                            _ => unreachable!("image, text, group and effect handled above"),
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

    #[test]
    fn placed_results_move_and_scale_and_the_input_shows_where_they_do_not_reach() {
        let out = Image::from_fn(8, 4, |x, _| Rgba([x as u8 * 10, 0, 0, 255]));
        let fill = Image::from_pixel(8, 4, Rgba([0, 0, 200, 255]));
        // A quarter of the width to the right: 2 px.
        let p = gc_core::Place {
            x: 0.25,
            ..Default::default()
        };
        let r = place_result(&out, &fill, &p);
        assert_eq!(r.get_pixel(0, 1), &Rgba([0, 0, 200, 255]));
        assert_eq!(r.get_pixel(1, 1), &Rgba([0, 0, 200, 255]));
        assert_eq!(r.get_pixel(2, 1), &Rgba([0, 0, 0, 255]));
        assert_eq!(r.get_pixel(7, 1), &Rgba([50, 0, 0, 255]));
        // Twice as large about the centre: the middle columns spread out.
        let p = gc_core::Place {
            scale: 2.0,
            ..Default::default()
        };
        let r = place_result(&out, &fill, &p);
        assert_eq!(r.get_pixel(0, 0), &Rgba([20, 0, 0, 255]));
        assert_eq!(r.get_pixel(7, 0), &Rgba([50, 0, 0, 255]));
        // A placed effect layer renders through it; the default place changes nothing.
        let src = Image::from_fn(16, 8, |x, y| Rgba([x as u8 * 16, y as u8 * 30, 128, 255]));
        let mut d = Document::new(src);
        let mut e = EffectInstance::new("bayer-matrix");
        d.layers
            .push(Layer::new(1, "fx", LayerKind::Effect(Box::new(e.clone()))));
        let plain = Renderer::new(0).render(&d).image;
        e.place.x = 0.5;
        d.layers[0].kind = LayerKind::Effect(Box::new(e));
        let moved = Renderer::new(0).render(&d).image;
        assert_ne!(*plain, *moved);
        assert_eq!(moved.get_pixel(0, 0), d.source.get_pixel(0, 0));
        assert_eq!(moved.get_pixel(8, 3), plain.get_pixel(0, 3));
    }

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
                isolated: false,
            },
        );
        g.opacity = 1.0;
        let grouped = doc(vec![g]);
        let a = Renderer::new(1 << 30).render(&flat).image;
        let b = Renderer::new(1 << 30).render(&grouped).image;
        assert_eq!(a, b);
    }

    fn group(id: LayerId, children: Vec<Layer>, isolated: bool) -> Layer {
        Layer::new(id, "g", LayerKind::Group { children, isolated })
    }

    /// A 16×10 opaque red picture at (8, 6).
    fn red_patch(id: LayerId) -> Layer {
        let im = Image::from_pixel(16, 10, Rgba([200, 30, 30, 255]));
        Layer::new(
            id,
            "pic",
            LayerKind::Image(ImageLayer {
                image: im.into(),
                x: 8,
                y: 6,
                frame: None,
                round: 0.0,
            }),
        )
    }

    #[test]
    fn isolated_group_keeps_effects_to_its_content() {
        let inv = || adj(2, |a| a.invert = true);
        let s = src();
        // Pass-through: the invert inside reaches the photo below.
        let pass = Renderer::new(1 << 30)
            .render(&doc(vec![group(3, vec![red_patch(1), inv()], false)]))
            .image;
        assert_eq!(pass.get_pixel(0, 0)[0], 255 - s.get_pixel(0, 0)[0]);
        // Isolated: only the picture is inverted, the photo stays as it was.
        let mut r = Renderer::new(1 << 30);
        let d = doc(vec![group(3, vec![red_patch(1), inv()], true)]);
        let iso = r.render(&d).image;
        assert_eq!(iso.get_pixel(0, 0), s.get_pixel(0, 0));
        assert_eq!(iso.get_pixel(40, 30), s.get_pixel(40, 30));
        assert_eq!(*iso.get_pixel(12, 10), Rgba([55, 225, 225, 255]));
        // The group's opacity and blend apply to its picture as a whole.
        let mut d2 = d.clone();
        d2.layers[0].opacity = 0.5;
        let half = r.render(&d2).image;
        let (p, b) = (half.get_pixel(12, 10), s.get_pixel(12, 10));
        assert!((p[0] as i32 - (55 + b[0] as i32) / 2).abs() <= 1, "{p:?}");
        assert_eq!(half.get_pixel(0, 0), s.get_pixel(0, 0));
        let mut d3 = d.clone();
        d3.layers[0].blend = BlendMode::Multiply;
        let mul = r.render(&d3).image;
        let (p, b) = (mul.get_pixel(12, 10), s.get_pixel(12, 10));
        assert_eq!(p[0] as u32, (55 * b[0] as u32 + 127) / 255);
        // A change below the group does not re-render it.
        let runs = r.stats().layer_runs;
        let mut d4 = d.clone();
        d4.layers.insert(0, adj(5, |a| a.hue = 40.0));
        r.render(&d4);
        assert_eq!(r.stats().layer_runs, runs + 1, "only the new layer runs");
    }

    #[test]
    fn a_pictures_filters_act_on_it_alone() {
        let inv = || adj(2, |a| a.invert = true);
        let s = src();
        let mut pic = red_patch(1);
        pic.filters.push(inv());
        pic.opacity = 0.5;
        let mut r = Renderer::new(1 << 30);
        let d = doc(vec![pic.clone()]);
        let img = r.render(&d).image;
        // The photo around the picture is untouched; the picture is inverted.
        assert_eq!(img.get_pixel(0, 0), s.get_pixel(0, 0));
        assert_eq!(img.get_pixel(40, 30), s.get_pixel(40, 30));
        // The same as an isolated group of the picture and its filter with the picture's opacity.
        let mut g = group(1, vec![red_patch(7), inv()], true);
        g.opacity = 0.5;
        assert_eq!(Renderer::new(1 << 30).render(&doc(vec![g])).image, img);
        // A change of the filter is seen, also inside a group.
        let mut d2 = doc(vec![group(3, vec![pic], false)]);
        let before = r.render(&d2).image;
        let LayerKind::Group { children, .. } = &mut d2.layers[0].kind else {
            unreachable!()
        };
        children[0].filters[0] = adj(2, |a| a.hue = 120.0);
        assert_ne!(r.render(&d2).image, before);
    }

    #[test]
    fn particles_in_an_isolated_group_carry_their_own_alpha() {
        let grey = Image::from_pixel(200, 150, Rgba([128, 128, 128, 255]));
        let mk = |layers: Vec<Layer>| {
            let mut d = Document::new(grey.clone());
            d.layers = layers;
            d.next_id = 100;
            d
        };
        let plain = Renderer::new(1 << 30)
            .render(&mk(vec![fx(1, "confetti")]))
            .image;
        let free = |img: &Image| -> Vec<bool> {
            img.as_raw()
                .chunks(4)
                .map(|p| p[..3] == [128, 128, 128])
                .collect()
        };
        let plain_free = free(&plain);
        // The same confetti, isolated, with an invert that must reach only them.
        let inv = adj(2, |a| a.invert = true);
        let iso = Renderer::new(1 << 30)
            .render(&mk(vec![group(3, vec![fx(1, "confetti"), inv], true)]))
            .image;
        let iso_free = free(&iso);
        let same = plain_free
            .iter()
            .zip(&iso_free)
            .filter(|(a, b)| a == b)
            .count();
        assert!(same * 100 >= plain_free.len() * 98, "same {same}");
        // Where the confetti were drawn the colours are inverted, so they differ from plain.
        let drawn: Vec<usize> = (0..plain_free.len()).filter(|&i| !plain_free[i]).collect();
        let changed = drawn
            .iter()
            .filter(|&&i| iso.as_raw()[i * 4..i * 4 + 3] != plain.as_raw()[i * 4..i * 4 + 3])
            .count();
        assert!(changed * 2 > drawn.len(), "{changed} of {}", drawn.len());
    }

    #[test]
    fn layers_clip_to_particles_and_isolated_groups() {
        let grey = Image::from_pixel(200, 150, Rgba([128, 128, 128, 255]));
        let mk = |layers: Vec<Layer>| {
            let mut d = Document::new(grey.clone());
            d.layers = layers;
            d.next_id = 100;
            d
        };
        let plain = Renderer::new(1 << 30)
            .render(&mk(vec![fx(1, "confetti")]))
            .image;
        let mut inv = adj(2, |a| a.invert = true);
        inv.clip = true;
        let mut r = Renderer::new(1 << 30);
        let d = mk(vec![fx(1, "confetti"), inv.clone()]);
        let out = r.render(&d).image;
        let mut free = 0;
        let mut inverted = 0;
        for (p, q) in plain.as_raw().chunks(4).zip(out.as_raw().chunks(4)) {
            if p[..3] == [128, 128, 128] {
                free += 1;
                assert!(q[..3] == [128, 128, 128], "the photo is not inverted");
            } else if q[0] == 255 - p[0] {
                inverted += 1;
            }
        }
        assert!(
            free > 1000 && inverted > 50,
            "free {free}, inverted {inverted}"
        );
        // From the cache with the shape forgotten: the same picture.
        r.shapes.clear();
        let mut d2 = d.clone();
        d2.layers[1].opacity = 0.99;
        r.render(&d2);
        assert_eq!(r.render(&d).image, out);
        // Clipped to an isolated group: only its picture.
        let s = src();
        let d = doc(vec![group(3, vec![red_patch(1)], true), inv]);
        let out = Renderer::new(1 << 30).render(&d).image;
        assert_eq!(out.get_pixel(0, 0), s.get_pixel(0, 0));
        assert_eq!(*out.get_pixel(12, 10), Rgba([55, 225, 225, 255]));
    }

    #[test]
    fn particles_taken_apart_move_hide_and_stop_one_by_one() {
        let grey = Image::from_pixel(200, 150, Rgba([128, 128, 128, 255]));
        for id in [
            "embers",
            "fireflies",
            "snowfall",
            "glints",
            "confetti",
            "bubbles",
            "plexus",
            "meteors",
            "floating-shapes",
            "floating-dust",
        ] {
            let mut e = EffectInstance::new(id);
            e.phase = 0.3;
            e.palette = gc_palette::find_builtin("Green Phosphor").unwrap().clone();
            let bright = Image::from_pixel(200, 150, Rgba([250, 250, 250, 255]));
            let src = if id == "glints" { &bright } else { &grey };
            let hits = particle_objects(&e, src);
            assert!(!hits.is_empty(), "{id}: no particles noted");
            let first = hits[0];
            // Moved by a tenth of the width.
            e.objects.on = true;
            e.objects.edits.insert(
                first.i,
                gc_core::ObjEdit {
                    dx: 0.1,
                    ..Default::default()
                },
            );
            let moved = particle_objects(&e, src);
            let m = moved.iter().find(|h| h.i == first.i).unwrap();
            assert!(
                (m.x - first.x - 20.0).abs() < 0.01,
                "{id}: {m:?} vs {first:?}"
            );
            // Hidden: gone from the list and from the picture.
            e.objects.edits.get_mut(&first.i).unwrap().hidden = true;
            assert!(
                particle_objects(&e, src).iter().all(|h| h.i != first.i),
                "{id}"
            );
        }
        // Stopped: the same place in every frame; the rest keep moving.
        let mut e = EffectInstance::new("confetti");
        e.objects.on = true;
        e.objects.edits.insert(
            0,
            gc_core::ObjEdit {
                speed: 0,
                hold: 0.2,
                ..Default::default()
            },
        );
        let at = |phase: f32, e: &mut EffectInstance| {
            e.phase = phase;
            particle_objects(e, &grey)
        };
        let (a, b) = (at(0.1, &mut e), at(0.6, &mut e));
        let pos = |v: &[crate::ObjHit], i| v.iter().find(|h| h.i == i).map(|h| (h.x, h.y));
        assert_eq!(pos(&a, 0), pos(&b, 0));
        assert_ne!(pos(&a, 1), pos(&b, 1));
        // Assembled back: the edits are kept but not used.
        e.objects.on = false;
        let c = at(0.6, &mut e);
        assert_ne!(pos(&c, 0), pos(&b, 0));
        assert!(has_objects("ornaments") && has_objects("snowfall") && !has_objects("halftone"));
    }

    #[test]
    fn pieces_of_every_tiled_effect_are_moved_recoloured_and_hidden() {
        let src = Image::from_fn(200, 150, |x, y| {
            let v = ((x * 7 + y * 13) % 256) as u8;
            Rgba([v, (x + y) as u8, 255 - v, 255])
        });
        let own = [12u8, 200, 90];
        for id in PIECE_EFFECTS {
            let mut e = EffectInstance::new(id);
            e.palette = gc_palette::find_builtin("RGB 64").unwrap().clone();
            let plain = apply_effect_instance(&e, &src).unwrap();
            let hits = particle_objects(&e, &src);
            assert!(hits.len() > 2, "{id}: {} pieces", hits.len());
            assert!(object_caps(id).unwrap().stretch, "{id}");
            // Taken apart with nothing edited: the very same picture.
            e.objects.on = true;
            assert_eq!(apply_effect_instance(&e, &src).unwrap(), plain, "{id}");
            // A piece near the middle.
            let mid = *hits
                .iter()
                .min_by(|a, b| {
                    let d = |h: &crate::ObjHit| (h.x - 100.0).hypot(h.y - 75.0);
                    d(a).total_cmp(&d(b))
                })
                .unwrap();
            let count = |img: &Image| img.pixels().filter(|p| p.0[..3] == own).count();
            assert_eq!(count(&plain), 0, "{id}");
            e.objects.edits.insert(
                mid.i,
                gc_core::ObjEdit {
                    dx: 0.1,
                    sx: 1.5,
                    color: Some(own),
                    ..Default::default()
                },
            );
            let moved = particle_objects(&e, &src);
            let m = moved.iter().find(|h| h.i == mid.i).expect(id);
            assert!(m.top && moved.last().map(|h| h.i) == Some(mid.i), "{id}");
            assert!((m.x - mid.x - 20.0).abs() < 0.01, "{id}: {m:?} vs {mid:?}");
            assert!((m.hw - mid.hw * 1.5).abs() < 0.01, "{id}");
            let out = apply_effect_instance(&e, &src).unwrap();
            // Its own colour, wider than it was.
            let n = count(&out);
            assert!(n as f32 > mid.hw * mid.hh * 0.5, "{id}: {n} pixels");
            // Hidden: gone from the list and the picture.
            e.objects.edits.get_mut(&mid.i).unwrap().hidden = true;
            assert!(
                particle_objects(&e, &src).iter().all(|h| h.i != mid.i),
                "{id}"
            );
            assert_eq!(count(&apply_effect_instance(&e, &src).unwrap()), 0, "{id}");
        }
    }

    #[test]
    fn shapes_drawn_from_a_list_are_moved_resized_and_hidden() {
        // Contours, highlights and edges for the effects to find.
        let src = Image::from_fn(200, 150, |x, y| {
            let d = ((x as f32 - 100.0).hypot(y as f32 - 75.0) / 12.0) as u32;
            let v = if d.is_multiple_of(2) { 235 } else { 25 };
            Rgba([v, v, v, 255])
        });
        for id in ["ornaments", "light-orbs", "contour-nodes", "pixel-memory"] {
            let caps = object_caps(id).unwrap();
            assert!(!caps.speed && !caps.color, "{id}");
            let mut e = EffectInstance::new(id);
            let plain = apply_effect_instance(&e, &src).unwrap();
            let hits = particle_objects(&e, &src);
            assert!(!hits.is_empty(), "{id}: nothing noted");
            e.objects.on = true;
            assert_eq!(apply_effect_instance(&e, &src).unwrap(), plain, "{id}");
            let first = hits[0];
            e.objects.edits.insert(
                first.i,
                gc_core::ObjEdit {
                    dx: 0.1,
                    scale: 1.5,
                    ..Default::default()
                },
            );
            let moved = particle_objects(&e, &src);
            let m = moved.iter().find(|h| h.i == first.i).expect(id);
            assert!(
                (m.x - first.x - 20.0).abs() < 0.01,
                "{id}: {m:?} vs {first:?}"
            );
            assert!(m.r > first.r * 1.2, "{id}: {m:?} vs {first:?}");
            assert_ne!(apply_effect_instance(&e, &src).unwrap(), plain, "{id}");
            e.objects.edits.get_mut(&first.i).unwrap().hidden = true;
            assert!(
                particle_objects(&e, &src).iter().all(|h| h.i != first.i),
                "{id}"
            );
        }
    }

    #[test]
    fn layout_cells_are_taken_apart_and_edited_one_by_one() {
        assert_eq!(object_caps("editorial-grid").unwrap().fills.len(), 6);
        assert!(object_caps("snowfall").unwrap().speed);
        let src = Image::from_fn(240, 160, |x, y| {
            let v = ((x * 7 + y * 13) % 256) as u8;
            let d = if (x / 20 + y / 20) % 2 == 0 { 255 } else { 0 };
            Rgba([v, d, (x + y) as u8, 255])
        });
        let mut e = EffectInstance::new("editorial-grid");
        e.params.set("style", "photo");
        e.params.set("empty", 0.0);
        let plain = apply_effect_instance(&e, &src).unwrap();
        let hits = particle_objects(&e, &src);
        assert!(
            hits.len() > 3 && hits.iter().all(|h| h.is_rect()),
            "{hits:?}"
        );
        // Taken apart with nothing edited: the very same picture.
        e.objects.on = true;
        assert_eq!(apply_effect_instance(&e, &src).unwrap(), plain);
        let big = *hits
            .iter()
            .max_by(|a, b| (a.hw * a.hh).total_cmp(&(b.hw * b.hh)))
            .unwrap();
        let at = |img: &Image, x: f32, y: f32| img.get_pixel(x as u32, y as u32).0;
        let set = |e: &mut EffectInstance, ed: gc_core::ObjEdit| {
            e.objects.edits.insert(big.i, ed);
        };
        // A flat colour of its own.
        set(
            &mut e,
            gc_core::ObjEdit {
                fill: Some(3),
                color: Some([200, 40, 60]),
                ..Default::default()
            },
        );
        let out = apply_effect_instance(&e, &src).unwrap();
        assert_eq!(at(&out, big.x, big.y), [200, 40, 60, 255]);
        // Moved by a tenth of the width and stretched twice as wide.
        set(
            &mut e,
            gc_core::ObjEdit {
                dx: 0.1,
                sx: 2.0,
                ..Default::default()
            },
        );
        let m = *particle_objects(&e, &src)
            .iter()
            .find(|h| h.i == big.i)
            .unwrap();
        assert!((m.x - big.x - 24.0).abs() < 0.01, "{m:?} vs {big:?}");
        assert!((m.hw - big.hw * 2.0).abs() < 0.01 && (m.hh - big.hh).abs() < 0.01);
        // Edited cells are listed last: they lie on top.
        assert_eq!(particle_objects(&e, &src).last().map(|h| h.i), Some(big.i));
        // Hidden: gone from the list, paper where it was.
        set(
            &mut e,
            gc_core::ObjEdit {
                hidden: true,
                ..Default::default()
            },
        );
        assert!(particle_objects(&e, &src).iter().all(|h| h.i != big.i));
        let out = apply_effect_instance(&e, &src).unwrap();
        assert_eq!(at(&out, big.x, big.y), [240, 237, 228, 255]);
    }

    #[test]
    fn isolation_suits_pictures_and_particles() {
        assert!(!wants_isolation(&[
            fx(1, "floyd-steinberg"),
            adj(2, |_| {})
        ]));
        assert!(wants_isolation(&[red_patch(1), fx(2, "floyd-steinberg")]));
        assert!(wants_isolation(&[fx(1, "snowfall")]));
        assert!(wants_isolation(&[group(3, vec![text(1)], false)]));
        // An older document without the field opens pass-through.
        let l: Layer =
            serde_json::from_str(r#"{"id":1,"name":"g","kind":{"type":"group","children":[]}}"#)
                .unwrap();
        assert!(!is_isolated(&l));
        let json = serde_json::to_string(&group(1, vec![], false)).unwrap();
        assert!(!json.contains("isolated"), "{json}");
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
                frame: None,
                round: 0.0,
            }),
        ));
        let out = r.render(&d).image;
        assert_eq!(out.get_pixel(11, 6).0, [255, 0, 0, 255]);
        assert_eq!(out.get_pixel(0, 0), d.source.get_pixel(0, 0));
        // Rounded corners: the corner pixel shows what is under the picture, the middle does not.
        let LayerKind::Image(im) = &mut d.layers.last_mut().unwrap().kind else {
            unreachable!()
        };
        im.image = Image::from_pixel(20, 20, Rgba([255, 0, 0, 255])).into();
        im.round = 1.0;
        let out = r.render(&d).image;
        assert_eq!(out.get_pixel(10, 5), d.source.get_pixel(10, 5));
        assert_eq!(out.get_pixel(20, 15).0, [255, 0, 0, 255]);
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
    fn cells_follow_pixel_size_blocks_and_symbols() {
        let mut e = EffectInstance::new("floyd-steinberg");
        assert_eq!(effect_cell(&e, 1.0), None);
        e.dpi_scale = 3;
        assert_eq!(effect_cell(&e, 1.0), Some((3, 3)));
        assert_eq!(effect_cell(&e, 2.0), Some((6, 6)));
        let mut m = EffectInstance::new("mosaic");
        m.params.set("blockSize", 4.0);
        m.dpi_scale = 2;
        assert_eq!(effect_cell(&m, 1.0), Some((8, 8)));
        let mut a = EffectInstance::new("ascii");
        a.params.set("cellSize", 12.0);
        let (cw, ch) = effect_cell(&a, 1.0).expect("symbols");
        assert_eq!(ch, 12);
        assert!(cw > 2 && cw < 12);
        // Off: not asked for, or the result is moved off the grid.
        assert_eq!(whole_cells(&m, 1.0), None);
        m.cell_edges = gc_core::CellEdges::Soft;
        assert_eq!(whole_cells(&m, 1.0), Some(((8, 8), false)));
        m.cell_edges = gc_core::CellEdges::Solid;
        assert_eq!(whole_cells(&m, 1.0), Some(((8, 8), true)));
        m.place.x = 0.1;
        assert_eq!(whole_cells(&m, 1.0), None);
    }

    #[test]
    fn whole_cells_end_a_picture_on_the_grid() {
        use gc_core::CellEdges;
        // A picture with a soft, slanted edge, a dozen pixels wide, on transparency.
        let pic = || {
            let im = Image::from_fn(64, 64, |x, y| {
                let a = ((50.0 - x as f32 - y as f32 * 0.4) * 20.0).clamp(0.0, 255.0);
                Rgba([200, 60, 40, a as u8])
            });
            Layer::new(
                1,
                "pic",
                LayerKind::Image(ImageLayer {
                    image: im.into(),
                    x: 0,
                    y: 0,
                    frame: None,
                    round: 0.0,
                }),
            )
        };
        let mosaic = |edges: CellEdges| {
            let mut l = fx(2, "mosaic");
            if let LayerKind::Effect(e) = &mut l.kind {
                e.params.set("blockSize", 8.0);
                e.cell_edges = edges;
            }
            l
        };
        let render = |layers: Vec<Layer>| {
            let mut d = Document::new(Image::from_pixel(64, 64, Rgba([0; 4])));
            d.layers = layers;
            d.next_id = 100;
            Renderer::new(1 << 28).render(&d).image
        };
        // The alphas found in each 8×8 cell.
        let cells = |img: &Image| {
            (0..64u32)
                .map(|c| {
                    let mut a: Vec<u8> = (0..64)
                        .map(|i| img.get_pixel(c % 8 * 8 + i % 8, c / 8 * 8 + i / 8).0[3])
                        .collect();
                    a.sort_unstable();
                    a.dedup();
                    a
                })
                .collect::<Vec<_>>()
        };
        let whole = |img: &Image| cells(img).iter().all(|a| a.len() == 1);
        let opaque = |img: &Image| cells(img).iter().all(|a| a == &[0] || a == &[255]);
        let see_through = |img: &Image| cells(img).iter().any(|a| a[0] > 0 && a[0] < 255);
        let own = |edges| {
            let mut p = pic();
            p.filters.push(mosaic(edges));
            render(vec![p])
        };
        let clipped = |edges| {
            let mut m = mosaic(edges);
            m.clip = true;
            render(vec![pic(), m])
        };
        // Cut: the picture's soft edge runs through the cells.
        assert!(!whole(&own(CellEdges::Cut)));
        // Whole and see-through: each cell covered as much as its most covered spot (the
        // picture's own edge shows through it), never less than when cut.
        let (soft, cut) = (own(CellEdges::Soft), own(CellEdges::Cut));
        assert!(see_through(&soft) && !opaque(&soft));
        assert!(
            soft.pixels()
                .zip(cut.pixels())
                .all(|(s, c)| s.0[3] >= c.0[3])
        );
        assert!(
            soft.pixels()
                .zip(cut.pixels())
                .any(|(s, c)| s.0[3] > c.0[3])
        );
        // Whole and solid: every cell the picture reaches is opaque, also over the picture's
        // own edge when the effect is a layer clipped to it.
        assert!(opaque(&own(CellEdges::Solid)));
        assert!(opaque(&clipped(CellEdges::Solid)));
        assert!(!opaque(&clipped(CellEdges::Soft)));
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
