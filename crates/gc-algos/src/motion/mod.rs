//! Motion effects: change with the animation cycle phase (`EffectCtx::phase`, 0…1).
//!
//! Each motion makes a whole number of cycles per animation, so phase 1 matches phase 0 and
//! the cycle is seamless. Sizes are relative to the frame, so the preview and the export match.
mod led;
mod ornaments;
mod overlay;
mod particles;
pub mod shapes;
mod warp;

pub use led::{LedScreen, led_control_shown};
pub use ornaments::{Ornaments, encode_guide_path, ornament_control_shown};
pub use overlay::{DigitalRain, FilmProjector, FloatingDust, GlitchBursts, VhsTracking};
pub use particles::{
    Bubbles, Confetti, Embers, Fireflies, FloatingShapes, Glints, Meteors, Plexus, Snowfall,
    floating_control_shown,
};
pub use warp::{CameraMove, HeatHaze, IridescentSheen, LiquidGlass, RainOnGlass};

use crate::util::hash2;
use gc_core::Image;
use gc_palette::Palette;
use rayon::prelude::*;

pub(crate) const TAU: f32 = std::f32::consts::TAU;

/// Effects that draw over the photo (particles, ornaments): the rest of the frame stays the photo.
/// For them the layer style and blend mode act on what was drawn, not on the whole frame.
pub fn draws_over(id: &str) -> bool {
    matches!(
        id,
        "floating-dust"
            | "embers"
            | "fireflies"
            | "snowfall"
            | "glints"
            | "confetti"
            | "bubbles"
            | "plexus"
            | "meteors"
            | "floating-shapes"
            | "ornaments"
    )
}

/// The shape an effect drew over the photo: how much the output differs from the input
/// (the largest channel difference; a difference ≥ ⅓ — fully opaque).
pub fn drawn_alpha(input: &Image, out: &Image) -> gc_core::Mask {
    let data: Vec<u8> = input
        .as_raw()
        .par_chunks(4)
        .zip(out.as_raw().par_chunks(4))
        .map(|(a, b)| {
            let d = (0..3)
                .map(|k| (a[k] as i32 - b[k] as i32).unsigned_abs())
                .max()
                .unwrap_or(0);
            (d * 3).min(255) as u8
        })
        .collect();
    gc_core::Mask {
        width: input.width(),
        height: input.height(),
        data: data.into(),
    }
}

/// Pixels as f32 RGBA 0…1 for bilinear sampling.
pub(crate) struct Src {
    pub w: usize,
    pub h: usize,
    px: Vec<[f32; 4]>,
}

impl Src {
    pub fn new(img: &Image) -> Self {
        Self {
            w: img.width() as usize,
            h: img.height() as usize,
            px: img
                .pixels()
                .map(|p| {
                    [
                        p[0] as f32 / 255.0,
                        p[1] as f32 / 255.0,
                        p[2] as f32 / 255.0,
                        p[3] as f32 / 255.0,
                    ]
                })
                .collect(),
        }
    }

    pub fn from_rgb(w: usize, h: usize, rgb: Vec<[f32; 3]>) -> Self {
        Self {
            w,
            h,
            px: rgb.into_iter().map(|c| [c[0], c[1], c[2], 1.0]).collect(),
        }
    }

    pub fn rgb_buf(&self) -> Vec<[f32; 3]> {
        self.px.iter().map(|p| [p[0], p[1], p[2]]).collect()
    }

    #[inline]
    pub fn at(&self, x: i32, y: i32) -> [f32; 4] {
        let x = x.clamp(0, self.w as i32 - 1) as usize;
        let y = y.clamp(0, self.h as i32 - 1) as usize;
        self.px[y * self.w + x]
    }

    /// A bilinear sample in pixel coordinates (pixel centre — x + 0.5).
    #[inline]
    pub fn sample(&self, x: f32, y: f32) -> [f32; 4] {
        let (x, y) = (x - 0.5, y - 0.5);
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let (x0, y0) = (x0 as i32, y0 as i32);
        let a = self.at(x0, y0);
        let b = self.at(x0 + 1, y0);
        let c = self.at(x0, y0 + 1);
        let d = self.at(x0 + 1, y0 + 1);
        let mut o = [0.0; 4];
        for i in 0..4 {
            let top = a[i] + (b[i] - a[i]) * fx;
            let bot = c[i] + (d[i] - c[i]) * fx;
            o[i] = top + (bot - top) * fy;
        }
        o
    }
}

/// Compute each pixel `f(x, y) -> rgb` in parallel; alpha comes from `img`.
pub(crate) fn render(img: &Image, f: impl Fn(u32, u32) -> [f32; 3] + Sync) -> Image {
    let w = img.width() as usize;
    let mut out = img.clone();
    if w == 0 {
        return out;
    }
    out.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
        for x in 0..w {
            let c = f(x as u32, y as u32);
            for i in 0..3 {
                row[x * 4 + i] = (c[i].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            }
        }
    });
    out
}

/// A smooth field `f(x, y)` computed on a grid with a `step` px step and bilinearly
/// interpolated — for smooth displacement fields (many times faster than per pixel).
pub(crate) struct Field<const N: usize> {
    gw: usize,
    gh: usize,
    step: f32,
    v: Vec<[f32; N]>,
}

impl<const N: usize> Field<N> {
    pub fn new(w: u32, h: u32, step: f32, f: impl Fn(f32, f32) -> [f32; N] + Sync) -> Self {
        let step = step.max(1.0);
        let gw = (w as f32 / step).ceil() as usize + 2;
        let gh = (h as f32 / step).ceil() as usize + 2;
        let v = (0..gw * gh)
            .into_par_iter()
            .map(|i| f((i % gw) as f32 * step, (i / gw) as f32 * step))
            .collect();
        Self { gw, gh, step, v }
    }

    #[inline]
    pub fn at(&self, x: f32, y: f32) -> [f32; N] {
        let (gx, gy) = (x / self.step, y / self.step);
        let (x0, y0) = (gx.floor().max(0.0), gy.floor().max(0.0));
        let (fx, fy) = (gx - x0, gy - y0);
        let x0 = (x0 as usize).min(self.gw - 2);
        let y0 = (y0 as usize).min(self.gh - 2);
        let g = |dx: usize, dy: usize| self.v[(y0 + dy) * self.gw + x0 + dx];
        let (a, b, c, d) = (g(0, 0), g(1, 0), g(0, 1), g(1, 1));
        let mut o = [0.0; N];
        for i in 0..N {
            let top = a[i] + (b[i] - a[i]) * fx;
            let bot = c[i] + (d[i] - c[i]) * fx;
            o[i] = top + (bot - top) * fy;
        }
        o
    }
}

/// Speed: 1…N — that many motion cycles per animation loop; 0 and below — slower
/// (0 → ½, −1 → ⅓ … −5 → ⅐ of a cycle). A fractional speed does not close the loop seamlessly.
pub fn speed_of(p: &gc_core::ParamMap) -> f32 {
    let v = p.num("speed").round() as f32;
    if v >= 1.0 { v } else { 1.0 / (2.0 - v) }
}

/// The seed of a particular frame: each frame has its own phase.
pub(crate) fn frame_seed(seed: u64, phase: f32) -> u64 {
    seed ^ (phase.to_bits() as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

/// A hash in [0, 1) for index `i` and channel `k`.
#[inline]
pub(crate) fn rnd(i: u32, k: u32, seed: u64) -> f32 {
    hash2(i, k, seed)
}

#[inline]
pub(crate) fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
pub(crate) fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

#[inline]
pub(crate) fn luma(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

#[inline]
pub(crate) fn rgb(c: [f32; 4]) -> [f32; 3] {
    [c[0], c[1], c[2]]
}

/// Value noise, periodic in y with a period of `py` cells (no period in x).
pub(crate) fn pnoise(x: f32, y: f32, py: u32, seed: u64) -> f32 {
    let (xi, yi) = (x.floor(), y.floor());
    let s = |t: f32| t * t * (3.0 - 2.0 * t);
    let (sx, sy) = (s(x - xi), s(y - yi));
    let py = py.max(1) as i64;
    let g = |dx: i64, dy: i64| {
        let yy = (yi as i64 + dy).rem_euclid(py);
        hash2((xi as i64 + dx) as u32, yy as u32, seed)
    };
    let a = g(0, 0) + (g(1, 0) - g(0, 0)) * sx;
    let b = g(0, 1) + (g(1, 1) - g(0, 1)) * sx;
    a + (b - a) * sy
}

/// Fractal noise with period `py` in y (each octave — period ×2).
pub(crate) fn pfbm(x: f32, y: f32, py: u32, seed: u64, octaves: u32) -> f32 {
    let (mut sum, mut amp, mut f, mut norm) = (0.0, 0.5, 1.0, 0.0);
    for o in 0..octaves {
        let p = py << o;
        sum += amp * pnoise(x * f, y * f, p, seed.wrapping_add(o as u64 * 7919));
        norm += amp;
        amp *= 0.5;
        f *= 2.0;
    }
    sum / norm
}

/// Palette colours from dark to light.
pub(crate) fn ramp_colors(pal: &Palette) -> Vec<[f32; 3]> {
    let mut c: Vec<_> = pal
        .colors
        .iter()
        .map(|c| [c.0 as f32 / 255.0, c.1 as f32 / 255.0, c.2 as f32 / 255.0])
        .collect();
    c.sort_by(|a, b| luma(*a).total_cmp(&luma(*b)));
    if c.is_empty() {
        c = vec![[0.0; 3], [1.0; 3]];
    }
    c
}

/// The palette gradient colour at `t` (0 — the darkest, 1 — the lightest).
pub(crate) fn ramp(c: &[[f32; 3]], t: f32) -> [f32; 3] {
    if c.len() == 1 {
        let k = t.clamp(0.0, 1.0);
        return [c[0][0] * k, c[0][1] * k, c[0][2] * k];
    }
    let x = t.clamp(0.0, 1.0) * (c.len() - 1) as f32;
    let i = (x.floor() as usize).min(c.len() - 2);
    mix3(c[i], c[i + 1], x - i as f32)
}

/// The lightest palette colour.
pub(crate) fn brightest(pal: &Palette) -> [f32; 3] {
    *ramp_colors(pal).last().expect("non-empty")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Category, EffectCtx, registry};
    use gc_core::params::defaults;

    fn photo(w: u32, h: u32) -> Image {
        Image::from_fn(w, h, |x, y| {
            let fx = x as f32 / w as f32;
            let fy = y as f32 / h as f32;
            let d = ((fx - 0.5).powi(2) + (fy - 0.45).powi(2)).sqrt();
            let face = (1.0 - d * 2.5).clamp(0.0, 1.0);
            image::Rgba([
                (40.0 + 200.0 * face) as u8,
                (60.0 + 150.0 * fx) as u8,
                (90.0 + 120.0 * fy) as u8,
                255,
            ])
        })
    }

    fn run(id: &str, img: &Image, phase: f32) -> Image {
        let e = registry::get(id).unwrap();
        let pal = gc_palette::find_builtin("Green Phosphor").unwrap().clone();
        let ctx = EffectCtx {
            palette: &pal,
            seed: 5,
            phase,
            accel: None,
            scale: 1.0,
            objects: None,
            probe: None,
        };
        e.apply(img, &ctx, &defaults(e.meta().controls))
    }

    fn diff(a: &Image, b: &Image) -> f64 {
        a.as_raw()
            .iter()
            .zip(b.as_raw())
            .map(|(x, y)| (*x as f64 - *y as f64).abs())
            .sum::<f64>()
            / a.as_raw().len() as f64
    }

    fn motion_ids() -> Vec<&'static str> {
        registry::all()
            .iter()
            .filter(|e| e.meta().category == Category::Motion)
            .map(|e| e.meta().id)
            .collect()
    }

    #[test]
    fn slow_speeds_run_and_move_less() {
        let mut p = gc_core::ParamMap::new();
        for (v, want) in [
            (3.0, 3.0),
            (1.0, 1.0),
            (0.0, 0.5),
            (-1.0, 1.0 / 3.0),
            (-5.0, 1.0 / 7.0),
        ] {
            p.set("speed", v);
            assert!((speed_of(&p) - want).abs() < 1e-6, "{v}");
        }
        // Every effect with Speed works at the slowest too.
        let img = photo(64, 40);
        let pal = gc_palette::find_builtin("Green Phosphor").unwrap().clone();
        for e in registry::all() {
            let m = e.meta();
            if !m.controls.iter().any(|c| c.id == "speed") {
                continue;
            }
            let mut q = defaults(m.controls);
            q.set("speed", -5.0);
            let ctx = EffectCtx {
                palette: &pal,
                seed: 5,
                phase: 0.37,
                accel: None,
                scale: 1.0,
                objects: None,
                probe: None,
            };
            let out = e.apply(&img, &ctx, &q);
            assert_eq!(out.dimensions(), img.dimensions(), "{}", m.id);
        }
    }

    #[test]
    fn every_motion_effect_moves_loops_and_keeps_size() {
        let img = photo(160, 100);
        let ids = motion_ids();
        assert_eq!(ids.len(), 21);
        for id in ids {
            let a = run(id, &img, 0.0);
            let b = run(id, &img, 0.37);
            let again = run(id, &img, 0.0);
            assert_eq!(a.dimensions(), img.dimensions(), "{id}");
            assert_eq!(a, again, "{id}: deterministic");
            assert!(
                diff(&a, &b) > 0.05,
                "{id}: does not move ({})",
                diff(&a, &b)
            );
            // A seamless cycle: phase ~1 is almost like phase 0 (effects with per-frame noise —
            // film, bursts — only the smooth parts, so the difference is small rather than zero).
            let end = run(id, &img, 0.9999);
            let tol = if matches!(id, "film-projector" | "glitch-bursts" | "vhs-tracking") {
                40.0
            } else {
                3.0
            };
            assert!(diff(&a, &end) < tol, "{id}: loop seam {}", diff(&a, &end));
        }
    }

    #[test]
    fn helpers_ramp_field_and_periodic_noise() {
        let pal = gc_palette::find_builtin("1-Bit").unwrap().clone();
        let c = ramp_colors(&pal);
        assert_eq!(ramp(&c, 0.0), [0.0; 3]);
        assert_eq!(ramp(&c, 1.0), [1.0; 3]);
        let f = Field::<1>::new(64, 32, 8.0, |x, y| [x + y]);
        assert!((f.at(12.0, 4.0)[0] - 16.0).abs() < 1e-3);
        for x in 0..10 {
            let x = x as f32 * 0.7;
            assert!((pnoise(x, 1.3, 6, 9) - pnoise(x, 7.3, 6, 9)).abs() < 1e-6);
            assert!((pfbm(x, 0.4, 5, 2, 3) - pfbm(x, 5.4, 5, 2, 3)).abs() < 1e-6);
        }
    }
}
