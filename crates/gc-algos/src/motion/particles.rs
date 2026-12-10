//! Modern particles: embers, fireflies, snow, glints, confetti, bubbles, plexus,
//! meteors and floating shapes.
//!
//! The shared engine is a canvas with two layers: a normal one (opaque particles over the photo)
//! and a light one (added by "screen"). Each particle's motion is a function of the phase with a whole
//! number of cycles, so the loop is seamless.
use super::shapes::{shape_sd, shape_set};
use super::{Src, TAU, luma, mix3, ramp, ramp_colors, render, rgb, rnd, smoothstep};
use crate::effect::{Category, Effect, EffectCtx, EffectMeta, Features};
use gc_core::params::{dial, dropdown, slider, toggle};
use gc_core::{Image, ParamMap};
use gc_palette::Palette;
use std::f32::consts::PI;

const FX: Features = Features {
    palette: true,
    depth: false,
    dpi: false,
    lum: false,
};
const COLORS: &[&str] = &["fire", "palette", "image", "white"];
const BUBBLE_COLORS: &[&str] = &["iridescent", "white", "palette", "image"];
const SETS: &[&str] = &[
    "custom",
    "halloween",
    "love",
    "geometric",
    "cosmic",
    "nature",
    "pixel",
];
/// Shapes for floating particles (without the font symbol).
pub const FLOAT_SHAPES: &[&str] = &[
    "circle", "ring", "square", "rounded", "diamond", "triangle", "hexagon", "star", "sparkle",
    "heart", "plus", "cross", "moon", "drop", "flower", "arrow", "bat", "pumpkin", "ghost",
    "skull", "cat", "smiley",
];

// ---------- Engine ----------

/// Contribution to a pixel: colour, opacity of the normal layer, glow strength.
type Px = Option<([f32; 3], f32, f32)>;

struct Canvas {
    w: usize,
    h: usize,
    glow: Vec<[f32; 3]>,
    over: Vec<[f32; 4]>,
}

impl Canvas {
    fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            glow: vec![[0.0; 3]; w * h],
            over: vec![[0.0; 4]; w * h],
        }
    }

    #[inline]
    fn put(&mut self, i: usize, c: [f32; 3], a: f32, g: f32) {
        if a > 0.0 {
            let a = a.min(1.0);
            let o = &mut self.over[i];
            for k in 0..3 {
                o[k] = c[k] * a + o[k] * (1.0 - a);
            }
            o[3] = a + o[3] * (1.0 - a);
        }
        if g > 0.0 {
            let o = &mut self.glow[i];
            for k in 0..3 {
                o[k] += c[k] * g;
            }
        }
    }

    /// Pixels of a square of radius `r` around (x, y): `f(px, py)`.
    fn disc(&mut self, x: f32, y: f32, r: f32, mut f: impl FnMut(f32, f32) -> Px) {
        let (w, h) = (self.w as f32, self.h as f32);
        if x + r < 0.0 || y + r < 0.0 || x - r > w || y - r > h {
            return;
        }
        let x0 = (x - r).floor().max(0.0) as usize;
        let x1 = (x + r).ceil().min(w) as usize;
        let y0 = (y - r).floor().max(0.0) as usize;
        let y1 = (y + r).ceil().min(h) as usize;
        for py in y0..y1 {
            for px in x0..x1 {
                if let Some((c, a, g)) = f(px as f32 + 0.5, py as f32 + 0.5) {
                    self.put(py * self.w + px, c, a, g);
                }
            }
        }
    }

    /// Pixels within `pad` of segment a→b: `f(distance, t along 0…1)`.
    fn line(&mut self, a: (f32, f32), b: (f32, f32), pad: f32, mut f: impl FnMut(f32, f32) -> Px) {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len2 = (dx * dx + dy * dy).max(1e-6);
        let steep = dy.abs() > dx.abs();
        // Walk along the longer axis; along the shorter one — only a band around the segment.
        let (a1, b1, a2, b2) = if steep {
            (a.1, b.1, a.0, b.0)
        } else {
            (a.0, b.0, a.1, b.1)
        };
        let (lim1, lim2) = if steep {
            (self.h as f32, self.w as f32)
        } else {
            (self.w as f32, self.h as f32)
        };
        let (lo, hi) = (a1.min(b1), a1.max(b1));
        let m0 = (lo - pad).floor().max(0.0) as isize;
        let m1 = (hi + pad).ceil().min(lim1) as isize;
        for m in m0..m1 {
            let mc = (m as f32 + 0.5).clamp(lo, hi);
            let s = if (b1 - a1).abs() < 1e-4 {
                0.0
            } else {
                (mc - a1) / (b1 - a1)
            };
            let nc = a2 + (b2 - a2) * s;
            let n0 = (nc - pad * 1.5).floor().max(0.0) as isize;
            let n1 = (nc + pad * 1.5).ceil().min(lim2) as isize;
            for n in n0..n1 {
                let (px, py) = if steep {
                    (n as f32 + 0.5, m as f32 + 0.5)
                } else {
                    (m as f32 + 0.5, n as f32 + 0.5)
                };
                let t = (((px - a.0) * dx + (py - a.1) * dy) / len2).clamp(0.0, 1.0);
                let (qx, qy) = (a.0 + dx * t - px, a.1 + dy * t - py);
                let d = (qx * qx + qy * qy).sqrt();
                if d > pad {
                    continue;
                }
                if let Some((c, al, g)) = f(d, t) {
                    self.put(py as usize * self.w + px as usize, c, al, g);
                }
            }
        }
    }

    /// Photo + the normal layer + glow by "screen" (overexposure glows to white).
    fn compose(&self, img: &Image, src: &Src) -> Image {
        render(img, |x, y| {
            let i = y as usize * self.w + x as usize;
            let s = rgb(src.at(x as i32, y as i32));
            let (o, g) = (self.over[i], self.glow[i]);
            let spill = ((g[0] + g[1] + g[2]) / 3.0 - 0.9).max(0.0) * 0.6;
            let mut c = [0.0; 3];
            for k in 0..3 {
                let base = s[k] * (1.0 - o[3]) + o[k];
                let gk = 1.0 - (-g[k] * 1.4).exp();
                c[k] = 1.0 - (1.0 - base.min(1.0)) * (1.0 - gk) + spill;
            }
            c
        })
    }
}

/// Particle colours: fire by "heat", a palette colour, the photo colour under the particle, white.
struct Tint {
    mode: u8,
    cols: Vec<[f32; 3]>,
}

impl Tint {
    fn new(mode: &str, pal: &Palette) -> Self {
        let all = ramp_colors(pal);
        let mut cols: Vec<_> = all.iter().copied().filter(|c| luma(*c) > 0.12).collect();
        if cols.is_empty() {
            cols.push(*all.last().expect("non-empty"));
        }
        let mode = match mode {
            "fire" => 0,
            "palette" => 1,
            "image" => 2,
            "iridescent" => 4,
            _ => 3,
        };
        Self { mode, cols }
    }

    /// `r` — random 0…1 (picks the palette colour), `heat` — 0…1 for fire.
    fn get(&self, r: f32, heat: f32, src: &Src, x: f32, y: f32) -> [f32; 3] {
        match self.mode {
            0 => fire(heat),
            1 => {
                let n = self.cols.len();
                self.cols[((r * n as f32) as usize).min(n - 1)]
            }
            2 => {
                let c = rgb(src.sample(x, y));
                let m = c[0].max(c[1]).max(c[2]);
                if m < 0.04 {
                    [0.5; 3]
                } else {
                    [c[0] / m, c[1] / m, c[2] / m]
                }
            }
            _ => [1.0; 3],
        }
    }
}

/// From dark red (0) to white (1).
fn fire(t: f32) -> [f32; 3] {
    const F: [[f32; 3]; 5] = [
        [0.55, 0.05, 0.0],
        [1.0, 0.3, 0.02],
        [1.0, 0.62, 0.12],
        [1.0, 0.9, 0.55],
        [1.0, 1.0, 0.95],
    ];
    ramp(&F, t)
}

/// Thin film: the colour of a soap bubble.
fn film(t: f32) -> [f32; 3] {
    [
        0.55 + 0.45 * (TAU * t).cos(),
        0.55 + 0.45 * (TAU * (t + 0.33)).cos(),
        0.55 + 0.45 * (TAU * (t + 0.67)).cos(),
    ]
}

fn cycles(p: &ParamMap) -> f32 {
    crate::motion::speed_of(p)
}

fn pct(p: &ParamMap, id: &str) -> f32 {
    (p.num(id) / 100.0) as f32
}

/// A particle's life: (t 0…1, generation 0…k-1). The generation sets a new spawn place.
fn life(i: u32, phase: f32, k: f32, seed: u64) -> (f32, u32) {
    let u = phase * k + rnd(i, 0, seed);
    let g = u.floor();
    (
        u - g,
        (g as i64).rem_euclid((k.ceil() as i64).max(1)) as u32,
    )
}

/// A random value for particle `i` in generation `g`.
fn rg(i: u32, g: u32, ch: u32, seed: u64) -> f32 {
    rnd(i, 1000 + g * 64 + ch, seed)
}

/// A flow along a direction (angle 0 — down, π — up) with seamless wrapping: particles
/// live in a rotated square that covers the frame.
struct Flow {
    cx: f32,
    cy: f32,
    d: f32,
    dir: (f32, f32),
}

impl Flow {
    fn new(w: f32, h: f32, ang: f32) -> Self {
        Self {
            cx: w * 0.5,
            cy: h * 0.5,
            d: (w * w + h * h).sqrt() * 1.08,
            dir: (ang.sin(), ang.cos()),
        }
    }

    /// The number of particles in the square so that about `amount` are in the frame.
    fn count(&self, amount: f64, w: f32, h: f32) -> u32 {
        (amount as f32 * self.d * self.d / (w * h)).round() as u32
    }

    fn pos(&self, u0: f32, v0: f32, travel: f32, side: f32) -> (f32, f32) {
        let v = ((v0 + travel).rem_euclid(1.0) - 0.5) * self.d;
        let u = (u0 - 0.5) * self.d + side;
        let (sx, sy) = self.dir;
        (self.cx + sx * v + sy * u, self.cy + sy * v - sx * u)
    }
}

/// The shared start of apply: sizes, photo, canvas.
fn setup(img: &Image) -> Option<(f32, f32, f32, Src, Canvas)> {
    let (w, h) = img.dimensions();
    if w < 2 || h < 2 {
        return None;
    }
    let (wf, hf) = (w as f32, h as f32);
    Some((
        wf,
        hf,
        wf.min(hf),
        Src::new(img),
        Canvas::new(w as usize, h as usize),
    ))
}

const fn speed() -> gc_core::ControlDef {
    slider("speed", "Speed", -5.0, 6.0, 1.0, 1.0)
}

// ---------- Embers ----------

pub struct Embers;

static EMBERS_META: EffectMeta = EffectMeta {
    id: "embers",
    name: "Embers",
    category: Category::Motion,
    description: "Hot sparks rise from below, sway and flicker out with glowing trails.",
    features: FX,
    controls: &[
        slider("amount", "Amount", 10.0, 1000.0, 1.0, 220.0),
        slider("size", "Size", 1.0, 100.0, 1.0, 35.0),
        speed(),
        slider("height", "Rise Height", 10.0, 100.0, 1.0, 70.0),
        slider("wind", "Wind", -100.0, 100.0, 1.0, 10.0),
        slider("trail", "Trail", 0.0, 100.0, 1.0, 50.0),
        slider("glow", "Glow", 0.0, 100.0, 1.0, 60.0),
        dropdown("color", "Color", COLORS, "fire"),
        slider("brightness", "Brightness", 0.0, 200.0, 1.0, 100.0),
    ],
};

impl Effect for Embers {
    fn meta(&self) -> &EffectMeta {
        &EMBERS_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let Some((w, h, side, src, mut cv)) = setup(img) else {
            return img.clone();
        };
        let (seed, phase, k) = (ctx.seed, ctx.phase, cycles(p));
        let tint = Tint::new(p.text("color"), ctx.palette);
        let r0 = side * (0.0015 + pct(p, "size") * 0.007);
        let (height, wind) = (pct(p, "height"), pct(p, "wind"));
        let (trail, glow, bright) = (pct(p, "trail"), pct(p, "glow"), pct(p, "brightness"));
        for i in 0..p.num("amount").round().max(0.0) as u32 {
            let Some(om) = ctx.object(i, w, h) else {
                continue;
            };
            let phase = ctx.object_phase(i, phase);
            let kk = k * (1.0 + (rnd(i, 1, seed) < 0.4) as u32 as f32);
            let (t, g) = life(i, phase, kk, seed);
            let r = |c| rg(i, g, c, seed);
            let (x0, y0) = (r(1) * w, h * (1.04 - 0.3 * r(2) * r(2)));
            let rise = h * height * (0.4 + 0.6 * r(3));
            let (wf, ph) = (1.0 + r(4) * 2.0, r(5));
            let pos = |t: f32| {
                let e = t * (1.6 - 0.6 * t);
                let sway = (TAU * (t * wf + ph)).sin() * side * 0.012 * (0.3 + t);
                (x0 + wind * side * 0.35 * t * t + sway, y0 - rise * e)
            };
            let head = om.at(pos(t));
            let tail = om.at(pos((t - 0.005 - 0.035 * trail).max(0.0)));
            let flick = 0.75 + 0.25 * (TAU * (t * (5.0 + 4.0 * r(6)) + r(7))).sin();
            let inten = bright * smoothstep(0.0, 0.06, t) * (1.0 - t).powf(1.2) * flick;
            if inten <= 0.002 {
                continue;
            }
            let rad = r0 * (0.6 + 0.8 * r(8)) * om.scale;
            ctx.mark(i, head.0, head.1, rad * 2.0);
            let col = tint.get(
                r(9),
                0.1 + 0.45 * (1.0 - t) + 0.15 * r(10),
                &src,
                head.0,
                head.1,
            );
            let halo = rad * (2.0 + 10.0 * glow);
            cv.line(tail, head, rad + halo * 1.5, |d, s| {
                let core = smoothstep(rad + 0.8, (rad - 0.8).max(0.0), d);
                let gl = (-(d / halo).powi(2) * 3.0).exp() * 0.9 * glow;
                Some((
                    col,
                    0.0,
                    (core * (0.2 + 0.8 * s) * 0.9 + gl * s * s) * inten,
                ))
            });
        }
        cv.compose(img, &src)
    }
}

// ---------- Fireflies ----------

pub struct Fireflies;

static FIREFLIES_META: EffectMeta = EffectMeta {
    id: "fireflies",
    name: "Fireflies",
    category: Category::Motion,
    description: "Soft glowing lights wander along looping paths and blink on and off.",
    features: FX,
    controls: &[
        slider("amount", "Amount", 5.0, 300.0, 1.0, 50.0),
        slider("size", "Size", 1.0, 100.0, 1.0, 40.0),
        speed(),
        slider("wander", "Wander", 0.0, 100.0, 1.0, 50.0),
        slider("blink", "Blink", 0.0, 100.0, 1.0, 70.0),
        slider("glow", "Glow", 0.0, 100.0, 1.0, 70.0),
        dropdown("color", "Color", COLORS, "palette"),
        slider("brightness", "Brightness", 0.0, 200.0, 1.0, 100.0),
    ],
};

impl Effect for Fireflies {
    fn meta(&self) -> &EffectMeta {
        &FIREFLIES_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let Some((w, h, side, src, mut cv)) = setup(img) else {
            return img.clone();
        };
        let (seed, phase, k) = (ctx.seed, ctx.phase, cycles(p));
        let tint = Tint::new(p.text("color"), ctx.palette);
        let r0 = side * (0.002 + pct(p, "size") * 0.008);
        let amp = side * 0.12 * pct(p, "wander");
        let (blink, glow, bright) = (pct(p, "blink"), pct(p, "glow"), pct(p, "brightness"));
        for i in 0..p.num("amount").round().max(0.0) as u32 {
            let Some(om) = ctx.object(i, w, h) else {
                continue;
            };
            let phase = ctx.object_phase(i, phase);
            let r = |c| rnd(i, c, seed);
            let f = |c: u32| k * (1.0 + (r(c) * 2.0).floor());
            let wave = |c: u32| (TAU * (phase * f(c) + r(c + 1))).sin();
            let x = r(1) * w + amp * (wave(10) + 0.5 * wave(12));
            let y = r(2) * h + amp * (wave(14) + 0.5 * wave(16));
            let (x, y) = om.at((x, y));
            let pulse = (0.5 + 0.5 * wave(18)).powi(4);
            let b = bright * (1.0 - blink + blink * pulse);
            if b <= 0.002 {
                continue;
            }
            let rad = r0 * (0.6 + 0.8 * r(3)) * om.scale;
            let halo = rad * (2.0 + 8.0 * glow);
            ctx.mark(i, x, y, rad * 2.0);
            let col = tint.get(r(4), 0.85, &src, x, y);
            cv.disc(x, y, halo * 1.6, |px, py| {
                let d = ((px - x).powi(2) + (py - y).powi(2)).sqrt();
                let core = smoothstep(rad + 0.8, rad * 0.3, d);
                let gl = (-(d / halo).powi(2) * 2.5).exp() * 0.6 * glow;
                Some((col, 0.0, (core + gl) * b))
            });
        }
        cv.compose(img, &src)
    }
}

// ---------- Snow ----------

pub struct Snowfall;

static SNOW_META: EffectMeta = EffectMeta {
    id: "snowfall",
    name: "Snowfall",
    category: Category::Motion,
    description: "Flakes fall in layers of depth with wind and sway; near ones blur into bokeh.",
    features: FX,
    controls: &[
        slider("amount", "Amount", 10.0, 2000.0, 1.0, 500.0),
        slider("size", "Size", 1.0, 100.0, 1.0, 35.0),
        speed(),
        slider("wind", "Wind", -100.0, 100.0, 1.0, 15.0),
        slider("depth", "Depth", 0.0, 100.0, 1.0, 60.0),
        slider("sway", "Sway", 0.0, 100.0, 1.0, 40.0),
        slider("softness", "Softness", 0.0, 100.0, 1.0, 40.0),
        dropdown("color", "Color", COLORS, "white"),
        slider("opacity", "Opacity", 0.0, 100.0, 1.0, 85.0),
    ],
};

impl Effect for Snowfall {
    fn meta(&self) -> &EffectMeta {
        &SNOW_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let Some((w, h, side, src, mut cv)) = setup(img) else {
            return img.clone();
        };
        let (seed, phase, k) = (ctx.seed, ctx.phase, cycles(p));
        let tint = Tint::new(p.text("color"), ctx.palette);
        let flow = Flow::new(w, h, pct(p, "wind") * 0.7);
        let r0 = side * (0.0015 + pct(p, "size") * 0.013);
        let (depth, sway) = (pct(p, "depth"), pct(p, "sway"));
        let (soft, opacity) = (pct(p, "softness"), pct(p, "opacity"));
        for i in 0..flow.count(p.num("amount"), w, h) {
            let Some(om) = ctx.object(i, w, h) else {
                continue;
            };
            let phase = ctx.object_phase(i, phase);
            let r = |c| rnd(i, c, seed);
            let near = 1.0 - depth * r(1) * 0.85;
            let rad = (r0 * (0.3 + 0.7 * near) * (0.7 + 0.6 * r(2))).max(0.8);
            let layers = 1.0 + (near > 0.6) as u32 as f32 + (near > 0.85) as u32 as f32;
            let sq = k * (1.0 + (r(3) * 2.0).floor());
            let sw = (TAU * (phase * sq + r(4))).sin() * side * 0.015 * sway * near;
            let (x, y) = om.at(flow.pos(r(5), r(6), phase * k * layers, sw));
            let rad = rad * om.scale;
            ctx.mark(i, x, y, rad);
            let sf = 0.1 + 0.8 * soft * (0.5 + 0.5 * near);
            let a = opacity * (0.35 + 0.65 * near);
            let col = tint.get(r(7), near, &src, x, y);
            cv.disc(x, y, rad + 1.0, |px, py| {
                let d = ((px - x).powi(2) + (py - y).powi(2)).sqrt() / rad;
                (d < 1.0).then(|| (col, smoothstep(1.0, 1.0 - sf, d) * a, 0.0))
            });
        }
        cv.compose(img, &src)
    }
}

// ---------- Glints ----------

pub struct Glints;

static GLINTS_META: EffectMeta = EffectMeta {
    id: "glints",
    name: "Glints",
    category: Category::Motion,
    description: "Star-shaped glints flare up on the brightest spots of the photo and fade away.",
    features: FX,
    controls: &[
        slider("amount", "Amount", 5.0, 400.0, 1.0, 60.0),
        slider("size", "Size", 1.0, 100.0, 1.0, 45.0),
        slider("threshold", "Threshold", 0.0, 100.0, 1.0, 55.0),
        slider("rays", "Rays", 4.0, 8.0, 2.0, 4.0),
        speed(),
        slider("spin", "Spin", 0.0, 100.0, 1.0, 30.0),
        dropdown("color", "Color", COLORS, "white"),
        slider("brightness", "Brightness", 0.0, 200.0, 1.0, 100.0),
    ],
};

impl Effect for Glints {
    fn meta(&self) -> &EffectMeta {
        &GLINTS_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let Some((w, h, side, src, mut cv)) = setup(img) else {
            return img.clone();
        };
        let (seed, phase, k) = (ctx.seed, ctx.phase, cycles(p));
        let tint = Tint::new(p.text("color"), ctx.palette);
        let thr = pct(p, "threshold");
        let half_rays = (p.num("rays").round().clamp(4.0, 8.0) / 2.0) as f32;
        let (spin, bright) = (pct(p, "spin"), pct(p, "brightness"));
        let s0 = side * (0.01 + pct(p, "size") * 0.06);
        for i in 0..p.num("amount").round().max(0.0) as u32 {
            let Some(om) = ctx.object(i, w, h) else {
                continue;
            };
            let phase = ctx.object_phase(i, phase);
            let (t, g) = life(i, phase, k, seed);
            let r = |c| rg(i, g, c, seed);
            // Look for a bright spot: a few tries, otherwise no glint in this generation.
            let Some((x, y)) = (0..16)
                .map(|n| (r(10 + 2 * n) * w, r(11 + 2 * n) * h))
                .find(|&(x, y)| luma(rgb(src.sample(x, y))) >= thr)
            else {
                continue;
            };
            let scale = (PI * t).sin().powi(2);
            let big = s0 * (0.5 + 0.7 * r(1)) * scale * om.scale;
            if big < 0.6 {
                continue;
            }
            let (x, y) = om.at((x, y));
            ctx.mark(i, x, y, big * 0.5);
            let ang = r(2) * TAU + spin * t * PI * 0.5;
            let col = tint.get(r(3), 1.0, &src, x, y);
            cv.disc(x, y, big, |px, py| {
                let (dx, dy) = ((px - x) / big, (py - y) / big);
                let d = (dx * dx + dy * dy).sqrt();
                if d >= 1.0 {
                    return None;
                }
                let th = dy.atan2(dx) - ang;
                let ray = (half_rays * th).cos().abs().powf(40.0) * (1.0 - d).powf(2.5);
                let core = (-(d * 10.0).powi(2)).exp();
                let halo = (-(d * 3.5).powi(2)).exp() * 0.3;
                Some((col, 0.0, (ray * 0.9 + core + halo) * bright))
            });
        }
        cv.compose(img, &src)
    }
}

// ---------- Confetti ----------

pub struct Confetti;

static CONFETTI_META: EffectMeta = EffectMeta {
    id: "confetti",
    name: "Confetti",
    category: Category::Motion,
    description: "Paper confetti tumbles down in palette colors, flipping and swaying as it falls.",
    features: FX,
    controls: &[
        slider("amount", "Amount", 10.0, 800.0, 1.0, 200.0),
        slider("size", "Size", 1.0, 100.0, 1.0, 40.0),
        speed(),
        slider("wind", "Wind", -100.0, 100.0, 1.0, 0.0),
        slider("spin", "Spin", 0.0, 100.0, 1.0, 60.0),
        slider("sway", "Sway", 0.0, 100.0, 1.0, 50.0),
        dropdown(
            "shape",
            "Shape",
            &["mixed", "square", "circle", "ribbon"],
            "mixed",
        ),
        dropdown("color", "Color", COLORS, "palette"),
    ],
};

impl Effect for Confetti {
    fn meta(&self) -> &EffectMeta {
        &CONFETTI_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let Some((w, h, side, src, mut cv)) = setup(img) else {
            return img.clone();
        };
        let (seed, phase, k) = (ctx.seed, ctx.phase, cycles(p));
        let tint = Tint::new(p.text("color"), ctx.palette);
        let flow = Flow::new(w, h, pct(p, "wind") * 0.7);
        let s0 = side * (0.004 + pct(p, "size") * 0.016);
        let (spin, sway) = (pct(p, "spin"), pct(p, "sway"));
        let turns = (spin * 2.0).round();
        let fixed = match p.text("shape") {
            "square" => Some(0),
            "circle" => Some(1),
            "ribbon" => Some(2),
            _ => None,
        };
        for i in 0..flow.count(p.num("amount"), w, h) {
            let Some(om) = ctx.object(i, w, h) else {
                continue;
            };
            let phase = ctx.object_phase(i, phase);
            let r = |c| rnd(i, c, seed);
            let kind = fixed.unwrap_or((r(1) * 3.0) as u32 % 3);
            let s = s0 * (0.7 + 0.6 * r(2));
            let kk = k * (1.0 + (r(3) * 2.0).floor());
            let sw = (TAU * (phase * k + r(4))).sin() * side * 0.03 * sway;
            let (x, y) = om.at(flow.pos(r(5), r(6), phase * kk, sw));
            let s = s * om.scale;
            ctx.mark(i, x, y, s * 1.5);
            let fq = k * (1.0 + (r(7) * 3.0).floor());
            let fc = (TAU * (phase * fq + r(8))).cos();
            let flip = (1.0 - spin + spin * fc).abs().max(0.06);
            let dirn = if r(9) < 0.5 { -1.0 } else { 1.0 };
            let rot = r(10) * TAU + TAU * phase * k * turns * dirn;
            let (sn, cs) = rot.sin_cos();
            let base = tint.get(r(11), 0.5, &src, x, y);
            let shade = 0.55 + 0.45 * (1.0 - spin + spin * fc.abs());
            let col = [base[0] * shade, base[1] * shade, base[2] * shade];
            let aa = (1.0 / (s * flip)).min(0.5);
            cv.disc(x, y, s * 1.8, |px, py| {
                let (dx, dy) = (px - x, py - y);
                let u = (dx * cs + dy * sn) / (s * flip);
                let v = (-dx * sn + dy * cs) / s;
                let sd = match kind {
                    0 => (u.abs() - 1.0).max(v.abs() - 1.0),
                    1 => (u * u + v * v).sqrt() - 1.0,
                    _ => (u.abs() - 1.6).max((v + 0.25 * (u * 3.0).sin()).abs() - 0.35),
                };
                (sd < aa).then(|| (col, smoothstep(aa, -aa, sd), 0.0))
            });
        }
        cv.compose(img, &src)
    }
}

// ---------- Bubbles ----------

pub struct Bubbles;

static BUBBLES_META: EffectMeta = EffectMeta {
    id: "bubbles",
    name: "Bubbles",
    category: Category::Motion,
    description: "Soap bubbles rise and sway; each one magnifies the photo behind it with a rainbow rim.",
    features: FX,
    controls: &[
        slider("amount", "Amount", 1.0, 200.0, 1.0, 30.0),
        slider("size", "Size", 1.0, 100.0, 1.0, 50.0),
        speed(),
        slider("sway", "Sway", 0.0, 100.0, 1.0, 40.0),
        slider("refraction", "Refraction", 0.0, 100.0, 1.0, 60.0),
        slider("glow", "Glow", 0.0, 100.0, 1.0, 50.0),
        dropdown("color", "Color", BUBBLE_COLORS, "iridescent"),
    ],
};

impl Effect for Bubbles {
    fn meta(&self) -> &EffectMeta {
        &BUBBLES_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let Some((w, h, side, src, mut cv)) = setup(img) else {
            return img.clone();
        };
        let (seed, phase, k) = (ctx.seed, ctx.phase, cycles(p));
        let tint = Tint::new(p.text("color"), ctx.palette);
        let flow = Flow::new(w, h, PI);
        let s0 = side * (0.01 + pct(p, "size") * 0.06);
        let (sway, refr, glow) = (pct(p, "sway"), pct(p, "refraction"), pct(p, "glow"));
        for i in 0..flow.count(p.num("amount"), w, h) {
            let Some(om) = ctx.object(i, w, h) else {
                continue;
            };
            let phase = ctx.object_phase(i, phase);
            let r = |c| rnd(i, c, seed);
            let rad = s0 * (0.4 + 0.6 * r(1)) * om.scale;
            let kk = k * (1.0 + (r(2) * 2.0).floor());
            let sw = (TAU * (phase * k + r(3))).sin() * side * 0.03 * sway;
            let (x, y) = om.at(flow.pos(r(4), r(5), phase * kk, sw));
            ctx.mark(i, x, y, rad);
            let rim_col = tint.get(r(6), 0.9, &src, x, y);
            let hue = r(7) + phase * k;
            let edge_aa = 1.2 / rad;
            cv.disc(x, y, rad + 2.0, |px, py| {
                let (dx, dy) = ((px - x) / rad, (py - y) / rad);
                let d2 = dx * dx + dy * dy;
                let d = d2.sqrt();
                if d > 1.0 + edge_aa {
                    return None;
                }
                // Lens: inside, the photo is magnified and slightly flipped at the edges.
                let m = 1.0 - refr * 0.55 * (1.0 - d2).max(0.0).sqrt();
                let s = rgb(src.sample(x + dx * rad * m, y + dy * rad * m));
                let rim = smoothstep(0.72, 1.0, d).powi(3);
                let rc = if tint.mode == 4 {
                    film(hue + d * 1.5 + dy.atan2(dx) / TAU)
                } else {
                    rim_col
                };
                let hl = (-((dx + 0.38).powi(2) + (dy + 0.4).powi(2)) * 45.0).exp();
                let mut c = [0.0; 3];
                for i in 0..3 {
                    c[i] = s[i] * 0.94 + rc[i] * rim * (0.35 + 0.65 * glow) + hl * 0.9;
                }
                let edge = smoothstep(1.0 + edge_aa, 1.0 - edge_aa, d);
                Some((c, edge, rim * glow * 0.25))
            });
        }
        cv.compose(img, &src)
    }
}

// ---------- Plexus ----------

pub struct Plexus;

static PLEXUS_META: EffectMeta = EffectMeta {
    id: "plexus",
    name: "Plexus",
    category: Category::Motion,
    description: "Drifting points link up with glowing lines when they come close: a living network.",
    features: FX,
    controls: &[
        slider("amount", "Amount", 5.0, 300.0, 1.0, 70.0),
        slider("distance", "Link Distance", 5.0, 60.0, 1.0, 22.0),
        slider("width", "Line Width", 1.0, 100.0, 1.0, 25.0),
        slider("dot", "Dot Size", 0.0, 100.0, 1.0, 35.0),
        speed(),
        slider("wander", "Wander", 0.0, 100.0, 1.0, 50.0),
        slider("glow", "Glow", 0.0, 100.0, 1.0, 40.0),
        dropdown("color", "Color", COLORS, "palette"),
        slider("brightness", "Brightness", 0.0, 200.0, 1.0, 100.0),
    ],
};

impl Effect for Plexus {
    fn meta(&self) -> &EffectMeta {
        &PLEXUS_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let Some((w, h, side, src, mut cv)) = setup(img) else {
            return img.clone();
        };
        let (seed, phase, k) = (ctx.seed, ctx.phase, cycles(p));
        let tint = Tint::new(p.text("color"), ctx.palette);
        let amp = side * 0.15 * pct(p, "wander");
        let (glow, bright) = (pct(p, "glow"), pct(p, "brightness"));
        let link = side * pct(p, "distance");
        let lw = (side * 0.0012 * (0.3 + pct(p, "width") * 2.7)).max(0.35);
        let dot = side * 0.0015 * (0.3 + pct(p, "dot") * 3.0);
        let pts: Vec<((f32, f32), [f32; 3], f32)> = (0..p.num("amount").round().max(0.0) as u32)
            .filter_map(|i| {
                let om = ctx.object(i, w, h)?;
                let phase = ctx.object_phase(i, phase);
                let r = |c| rnd(i, c, seed);
                let wave = |c: u32| {
                    let f = k * (1.0 + (r(c) * 2.0).floor());
                    (TAU * (phase * f + r(c + 1))).sin()
                };
                let x = (r(1) * 1.1 - 0.05) * w + amp * wave(10);
                let y = (r(2) * 1.1 - 0.05) * h + amp * wave(12);
                let (x, y) = om.at((x, y));
                ctx.mark(i, x, y, (dot * om.scale * 3.0).max(4.0));
                Some(((x, y), tint.get(r(3), 0.8, &src, x, y), om.scale))
            })
            .collect();
        for (i, &(a, ca, _)) in pts.iter().enumerate() {
            for &(b, cb, _) in &pts[i + 1..] {
                let d = ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt();
                if d >= link {
                    continue;
                }
                let al = (1.0 - d / link).powf(1.6) * bright * 0.85;
                cv.line(a, b, lw + 1.5, |dd, t| {
                    let c = mix3(ca, cb, t);
                    Some((c, 0.0, smoothstep(lw + 0.75, lw - 0.75, dd) * al))
                });
            }
        }
        for &((x, y), c, sc) in &pts {
            let dot = dot * sc;
            let halo = dot * (1.5 + 6.0 * glow);
            cv.disc(x, y, halo * 1.6, |px, py| {
                let d = ((px - x).powi(2) + (py - y).powi(2)).sqrt();
                let core = smoothstep(dot + 0.8, (dot - 0.8).max(0.0), d);
                let gl = (-(d / halo).powi(2) * 2.5).exp() * 0.5 * glow;
                Some((c, 0.0, (core + gl) * bright))
            });
        }
        cv.compose(img, &src)
    }
}

// ---------- Meteors ----------

pub struct Meteors;

static METEORS_META: EffectMeta = EffectMeta {
    id: "meteors",
    name: "Meteors",
    category: Category::Motion,
    description: "Shooting stars streak across a twinkling star field, leaving fading tails.",
    features: FX,
    controls: &[
        slider("amount", "Amount", 1.0, 60.0, 1.0, 8.0),
        slider("length", "Tail Length", 5.0, 100.0, 1.0, 45.0),
        dial("angle", "Angle", 35.0),
        speed(),
        slider("thickness", "Thickness", 1.0, 100.0, 1.0, 35.0),
        slider("stars", "Star Field", 0.0, 100.0, 1.0, 35.0),
        slider("glow", "Glow", 0.0, 100.0, 1.0, 60.0),
        dropdown("color", "Color", COLORS, "white"),
    ],
};

impl Effect for Meteors {
    fn meta(&self) -> &EffectMeta {
        &METEORS_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let Some((w, h, side, src, mut cv)) = setup(img) else {
            return img.clone();
        };
        let (seed, phase, k) = (ctx.seed, ctx.phase, cycles(p));
        let tint = Tint::new(p.text("color"), ctx.palette);
        let glow = pct(p, "glow");
        // Star field: still twinkling dots.
        let stars = (pct(p, "stars") * 700.0 * w * h / 1.0e6).min(4000.0) as u32;
        for i in 0..stars {
            let r = |c: u32| rnd(i, 500 + c, seed);
            let (x, y) = (r(1) * w, r(2) * h);
            let q = k * (1.0 + (r(3) * 3.0).floor());
            let tw = 0.45 + 0.55 * (0.5 + 0.5 * (TAU * (phase * q + r(4))).sin());
            let rad = side * 0.0007 * (0.5 + r(5) * 1.2);
            let halo = rad * 3.0;
            let col = tint.get(r(6), 0.95, &src, x, y);
            let b = tw * (0.3 + 0.7 * r(7));
            cv.disc(x, y, halo * 2.0, |px, py| {
                let d = ((px - x).powi(2) + (py - y).powi(2)).sqrt();
                let v = smoothstep(rad + 0.7, 0.0, d) + (-(d / halo).powi(2)).exp() * 0.3;
                Some((col, 0.0, v * b))
            });
        }
        let ang = (p.num("angle") as f32).to_radians();
        let dir = (ang.cos(), ang.sin());
        let tail_len = side * pct(p, "length") * 0.9;
        let th = side * 0.001 * (0.4 + pct(p, "thickness") * 3.0);
        let halo = th * (2.0 + 8.0 * glow);
        for i in 0..p.num("amount").round().max(0.0) as u32 {
            let Some(om) = ctx.object(i, w, h) else {
                continue;
            };
            let phase = ctx.object_phase(i, phase);
            let (th, halo) = (th * om.scale, halo * om.scale);
            let s = rnd(i, 0, seed);
            let dur = 0.1 + 0.15 * rnd(i, 1, seed);
            let u = phase * k - s;
            let gf = u.floor();
            let pr = u - gf;
            if pr >= dur {
                continue;
            }
            let g = (gf as i64).rem_euclid((k.ceil() as i64).max(1)) as u32;
            let r = |c| rg(i, g, c, seed);
            let pg = pr / dur;
            let (mx, my) = (r(1) * w, r(2) * h * 0.8);
            let travel = side * (0.5 + 0.5 * r(3));
            let head = om.at((
                mx + dir.0 * travel * (pg - 0.5),
                my + dir.1 * travel * (pg - 0.5),
            ));
            ctx.mark(i, head.0, head.1, th * 3.0 + halo);
            let tl = tail_len * (0.6 + 0.4 * r(4)) * smoothstep(0.0, 0.35, pg);
            let tail = (head.0 - dir.0 * tl, head.1 - dir.1 * tl);
            let inten = (PI * pg).sin().sqrt();
            let col = tint.get(r(5), 1.0, &src, head.0, head.1);
            cv.line(tail, head, th + halo * 1.5, |d, t| {
                let wd = th * (0.25 + 0.75 * t);
                let core = smoothstep(wd + 0.7, (wd - 0.7).max(0.0), d);
                let gl = (-(d / halo).powi(2) * 3.0).exp() * glow * 0.4;
                Some((col, 0.0, (core * t.powf(1.5) + gl * t * t) * inten))
            });
            let hr = th * 3.0 + halo;
            cv.disc(head.0, head.1, hr * 1.5, |px, py| {
                let d = ((px - head.0).powi(2) + (py - head.1).powi(2)).sqrt();
                Some((col, 0.0, (-(d / hr).powi(2) * 3.0).exp() * inten * 0.8))
            });
        }
        cv.compose(img, &src)
    }
}

// ---------- Floating shapes ----------

pub struct FloatingShapes;

static SHAPES_META: EffectMeta = EffectMeta {
    id: "floating-shapes",
    name: "Floating Shapes",
    category: Category::Motion,
    description: "Hearts, stars, bats and other shapes float across the frame, spinning and glowing.",
    features: FX,
    controls: &[
        dropdown("shapeSet", "Shape Set", SETS, "custom"),
        dropdown("shape", "Shape", FLOAT_SHAPES, "heart"),
        slider("amount", "Amount", 1.0, 400.0, 1.0, 45.0),
        slider("size", "Size", 1.0, 100.0, 1.0, 45.0),
        speed(),
        dropdown(
            "direction",
            "Direction",
            &["up", "down", "left", "right", "float"],
            "up",
        ),
        slider("spin", "Spin", 0.0, 100.0, 1.0, 30.0),
        slider("sway", "Sway", 0.0, 100.0, 1.0, 40.0),
        slider("glow", "Glow", 0.0, 100.0, 1.0, 50.0),
        toggle("outline", "Outline", false),
        dropdown("color", "Color", COLORS, "palette"),
        slider("opacity", "Opacity", 0.0, 100.0, 1.0, 90.0),
    ],
};

/// The symbol is shown only for the custom set.
pub fn floating_control_shown(control: &str, p: &ParamMap) -> bool {
    control != "shape" || p.text("shapeSet") == "custom"
}

impl Effect for FloatingShapes {
    fn meta(&self) -> &EffectMeta {
        &SHAPES_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let Some((w, h, side, src, mut cv)) = setup(img) else {
            return img.clone();
        };
        let (seed, phase, k) = (ctx.seed, ctx.phase, cycles(p));
        let tint = Tint::new(p.text("color"), ctx.palette);
        let own = [p.text("shape")];
        let list: &[&str] = match shape_set(p.text("shapeSet")) {
            Some(l) => l,
            None => &own,
        };
        let dir = p.text("direction");
        let flow = Flow::new(
            w,
            h,
            match dir {
                "down" => 0.0,
                "left" => -PI * 0.5,
                "right" => PI * 0.5,
                _ => PI,
            },
        );
        let float = dir == "float";
        let n = if float {
            p.num("amount").round().max(0.0) as u32
        } else {
            flow.count(p.num("amount"), w, h)
        };
        let s0 = side * (0.012 + pct(p, "size") * 0.05);
        let (spin, sway, glow) = (pct(p, "spin"), pct(p, "sway"), pct(p, "glow"));
        let (outline, opacity) = (p.flag("outline"), pct(p, "opacity"));
        for i in 0..n {
            let Some(om) = ctx.object(i, w, h) else {
                continue;
            };
            let phase = ctx.object_phase(i, phase);
            let r = |c| rnd(i, c, seed);
            let name = list[((r(1) * list.len() as f32) as usize).min(list.len() - 1)];
            let s = s0 * (0.6 + 0.7 * r(2));
            let wob = (TAU * (phase * k + r(3))).sin();
            let (x, y) = if float {
                let a = TAU * (phase * k + r(4));
                let amp = side * (0.02 + 0.08 * sway);
                (r(5) * w + a.cos() * amp, r(6) * h + a.sin() * amp)
            } else {
                let kk = k * (1.0 + (r(7) * 2.0).floor());
                flow.pos(r(5), r(6), phase * kk, wob * side * 0.03 * sway)
            };
            let (x, y) = om.at((x, y));
            let s = s * om.scale;
            ctx.mark(i, x, y, s);
            let rot = (r(8) - 0.5) * spin * PI + wob * spin * 0.6;
            let (sn, cs) = rot.sin_cos();
            let col = tint.get(r(9), 0.8, &src, x, y);
            let halo = s * (0.15 + 0.8 * glow);
            let aa = 1.5 / s;
            cv.disc(x, y, s * 1.1 + halo * 2.0, |px, py| {
                let (dx, dy) = (px - x, py - y);
                let u = (dx * cs + dy * sn) / s;
                let v = -(-dx * sn + dy * cs) / s;
                let sd = shape_sd(name, u, v);
                let body = if outline {
                    smoothstep(aa, -aa, sd.abs() - 0.07)
                } else {
                    smoothstep(aa, -aa, sd)
                };
                let gl = (-(sd.max(0.0) * s / halo) * 2.5).exp() * 0.5 * glow;
                (body > 0.0 || gl > 0.003).then_some((col, body * opacity, gl))
            });
        }
        cv.compose(img, &src)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motion::shapes::SHAPES;

    #[test]
    fn float_shapes_are_vector_shapes() {
        assert!(FLOAT_SHAPES.iter().all(|s| SHAPES.contains(s)));
        assert_eq!(FLOAT_SHAPES.len(), SHAPES.len() - 1);
    }

    #[test]
    fn shape_control_hides_for_themed_sets() {
        let p = gc_core::params::defaults(SHAPES_META.controls);
        assert!(floating_control_shown("shape", &p));
        let p = p.with("shapeSet", "love");
        assert!(!floating_control_shown("shape", &p));
        assert!(floating_control_shown("amount", &p));
    }
}
