//! «Лабораторія»: фото й плівка, друк, скло, матеріали, ріст і генератори.
//! Алгоритми власні; розміри — відносно кадру, тож прев'ю й експорт однакові.
mod film;
mod generate;
mod generators;
mod glass;
mod growth;
mod matter;
mod print;

pub use film::{
    BwVintage, Cyanotype, Film35, FilmBurn, FilmGrain, GradientMap, LightLeak, Thermal,
    TonerTransfer,
};
pub use generate::TreeBranches;
pub use generators::{
    Chladni, DappledLight, HoloGrid, IsoCubes, LightRibbons, LiquidOnyx, ParticleFlow, Penrose,
    Phyllotaxis, ProceduralPaper, Truchet, Venation,
};
pub use glass::{
    BrokenGlass, Fire, FrostedGlass, GlassBlocks, GlassPanel, Magnifier, OilSlick, PressedGlass,
    ReededGlass, SoapBubble, StainedGlass, Steam, WaterRipples,
};
pub use growth::{
    AnimalCoat, AnisotropicDiffusion, DifferentialGrowth, Mycelium, PredatorPrey, TuringPatterns,
};
pub use matter::{
    AnodizedTitanium, AuroraShimmer, BismuthCrystals, BrokenLcd, BubbleWrap, CellDivision,
    CryoCracks, Droste, Ferrofluid, GoldSputter, LensFlare, LiquidMercury, MirrorIce,
    PhosphorTrail, PixelSort, PlasmaArc, PolarizedLight, RadioactiveDecay, VolcanicAsh,
};
pub use print::{
    CarbonCopy, CopperEngraving, EdgeLines, Emboss, Guilloche, Impressionist, InkBleed, InkWash,
    Lithograph, PaperTexture, Riso, StencilSpray, Woodblock, XeroxMelt,
};

pub(crate) use crate::motion::{Src, TAU, mix3, ramp, ramp_colors, render, smoothstep};
use crate::util::hash2;
use gc_core::ParamMap;
use rayon::prelude::*;

/// Слайдер 0…100 як частка 0…1.
#[inline]
pub(crate) fn pct(p: &ParamMap, k: &str) -> f32 {
    (p.num(k) / 100.0) as f32
}

/// Майже гаусів шум із середнім 0 і σ ≈ 0.5 (сума трьох хешів).
#[inline]
pub(crate) fn gauss(x: u32, y: u32, seed: u64) -> f32 {
    (hash2(x, y, seed) + hash2(x, y, seed ^ 0xA5A5) + hash2(x, y, seed ^ 0x5A5A) - 1.5) * 1.15
}

/// Яскравість (Rec. 709).
#[inline]
pub(crate) fn luma(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// Контраст: `k` 0…1, 0.5 — без змін; більше — S-крива, менше — пласкіше.
#[inline]
pub(crate) fn contrast(x: f32, k: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    let a = (k - 0.5) * 2.0;
    if a >= 0.0 {
        let s = x * x * (3.0 - 2.0 * x);
        let s2 = s * s * (3.0 - 2.0 * s);
        x + (s + (s2 - s) * a - x) * a
    } else {
        0.5 + (x - 0.5) * (1.0 + a * 0.7)
    }
}

/// Віньєтка: 1 у центрі, менше до кутів.
#[inline]
pub(crate) fn vignette(x: f32, y: f32, w: f32, h: f32, amount: f32) -> f32 {
    let (u, v) = (x / w - 0.5, y / h - 0.5);
    let d = (u * u + v * v).sqrt() * 1.41;
    1.0 - amount * smoothstep(0.35, 1.05, d)
}

/// Колір із hex-трійки 0…255.
#[inline]
pub(crate) const fn c3(r: u8, g: u8, b: u8) -> [f32; 3] {
    [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0]
}

/// «Екран»: світле додається, не перепалюючи.
#[inline]
pub(crate) fn screen(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        1.0 - (1.0 - a[0]) * (1.0 - b[0]),
        1.0 - (1.0 - a[1]) * (1.0 - b[1]),
        1.0 - (1.0 - a[2]) * (1.0 - b[2]),
    ]
}

/// Яскравість кожного пікселя (0…1).
pub(crate) fn luma_of(src: &Src) -> Vec<f32> {
    src.rgb_buf().into_iter().map(luma).collect()
}

/// Білінійна вибірка зі скалярного поля `w×h`.
#[allow(dead_code)]
#[inline]
pub(crate) fn sample1(v: &[f32], w: usize, h: usize, x: f32, y: f32) -> f32 {
    let (x, y) = (
        (x - 0.5).clamp(0.0, (w - 1) as f32),
        (y - 0.5).clamp(0.0, (h - 1) as f32),
    );
    let (x0, y0) = (x.floor() as usize, y.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let a = v[y0 * w + x0] + (v[y0 * w + x1] - v[y0 * w + x0]) * fx;
    let b = v[y1 * w + x0] + (v[y1 * w + x1] - v[y1 * w + x0]) * fx;
    a + (b - a) * fy
}

/// Розмиття скалярного поля з σ у пікселях (швидкий гаусс із `util`).
pub(crate) fn blur1(v: &[f32], w: usize, h: usize, sigma: f32) -> Vec<f32> {
    if sigma < 0.5 {
        return v.to_vec();
    }
    let buf: Vec<[f32; 3]> = v.iter().map(|&x| [x, 0.0, 0.0]).collect();
    crate::util::gaussian_rgb(&buf, w as u32, h as u32, sigma)
        .into_iter()
        .map(|c| c[0])
        .collect()
}

/// Градієнт скалярного поля (Собель): `(gx, gy)` для кожного пікселя.
pub(crate) fn gradient(l: &[f32], w: usize, h: usize) -> Vec<(f32, f32)> {
    (0..w * h)
        .into_par_iter()
        .map(|i| {
            let (x, y) = ((i % w) as i64, (i / w) as i64);
            let at = |dx: i64, dy: i64| {
                let xx = (x + dx).clamp(0, w as i64 - 1) as usize;
                let yy = (y + dy).clamp(0, h as i64 - 1) as usize;
                l[yy * w + xx]
            };
            let gx =
                at(1, -1) + 2.0 * at(1, 0) + at(1, 1) - at(-1, -1) - 2.0 * at(-1, 0) - at(-1, 1);
            let gy =
                at(-1, 1) + 2.0 * at(0, 1) + at(1, 1) - at(-1, -1) - 2.0 * at(0, -1) - at(1, -1);
            (gx * 0.25, gy * 0.25)
        })
        .collect()
}

/// Комірки Вороного на сітці з тремтінням: (найближча точка, d1, d2).
pub(crate) fn voronoi(px: f32, py: f32, cell: f32, seed: u64) -> ((f32, f32), f32, f32) {
    let (gx, gy) = ((px / cell).floor() as i64, (py / cell).floor() as i64);
    let mut best = ((0.0, 0.0), f32::MAX);
    let mut second = f32::MAX;
    for dy in -1..=1 {
        for dx in -1..=1 {
            let (cx, cy) = (gx + dx, gy + dy);
            let (hx, hy) = (cx as u32, cy as u32);
            let sx = (cx as f32 + 0.1 + 0.8 * hash2(hx, hy, seed)) * cell;
            let sy = (cy as f32 + 0.1 + 0.8 * hash2(hx, hy, seed ^ 0x77)) * cell;
            let d = ((px - sx).powi(2) + (py - sy).powi(2)).sqrt();
            if d < best.1 {
                second = best.1;
                best = ((sx, sy), d);
            } else if d < second {
                second = d;
            }
        }
    }
    (best.0, best.1, second)
}

/// Колір тонкої плівки (інтерференція) для товщини `t`.
#[inline]
pub(crate) fn thin_film(t: f32) -> [f32; 3] {
    [
        0.5 + 0.5 * (TAU * (t * 1.0)).cos(),
        0.5 + 0.5 * (TAU * (t * 1.18 + 0.15)).cos(),
        0.5 + 0.5 * (TAU * (t * 1.42 + 0.3)).cos(),
    ]
}

/// Центр за повзунками −100…100 (0 — центр кадру).
pub(crate) fn centre(p: &ParamMap, w: f32, h: f32) -> (f32, f32) {
    (
        w * (0.5 + pct(p, "centerX") * 0.5),
        h * (0.5 + pct(p, "centerY") * 0.5),
    )
}

/// Відрізок `a`–`b` із радіусом `r` у буфер покриття `w×h` (максимум, м'який край).
pub(crate) fn stamp_segment(
    buf: &mut [f32],
    w: usize,
    h: usize,
    a: (f32, f32),
    b: (f32, f32),
    r: f32,
    val: f32,
) {
    let x0 = (a.0.min(b.0) - r - 1.0).max(0.0) as usize;
    let x1 = ((a.0.max(b.0) + r + 1.0).max(0.0) as usize).min(w - 1);
    let y0 = (a.1.min(b.1) - r - 1.0).max(0.0) as usize;
    let y1 = ((a.1.max(b.1) + r + 1.0).max(0.0) as usize).min(h - 1);
    let (vx, vy) = (b.0 - a.0, b.1 - a.1);
    let ll = (vx * vx + vy * vy).max(1e-6);
    for y in y0..=y1 {
        for x in x0..=x1 {
            let (qx, qy) = (x as f32 + 0.5 - a.0, y as f32 + 0.5 - a.1);
            let t = ((qx * vx + qy * vy) / ll).clamp(0.0, 1.0);
            let d = (qx - vx * t).hypot(qy - vy * t);
            let v = (1.0 - smoothstep(r * 0.4, r, d)) * val;
            let o = &mut buf[y * w + x];
            *o = o.max(v);
        }
    }
}

/// Простий генератор випадкових чисел (xorshift).
pub(crate) struct Rng(u64);

impl Rng {
    pub(crate) fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    pub(crate) fn f(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
    pub(crate) fn r(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.f()
    }
}

/// Найближчий центр шестикутної ґратки з кроком `a` (комірки — шестикутники
/// «вершиною вгору»): (cx, cy, рядок, стовпець, d2 − d1 — подвоєна відстань до межі).
pub(crate) fn hex_center(px: f32, py: f32, a: f32) -> (f32, f32, i64, i64, f32) {
    let rh = a * 0.866;
    let r0 = (py / rh).round() as i64;
    let mut best = (0.0, 0.0, 0, 0);
    let (mut bd, mut sd) = (f32::MAX, f32::MAX);
    for r in r0 - 1..=r0 + 1 {
        let off = if r.rem_euclid(2) == 1 { a * 0.5 } else { 0.0 };
        let c = ((px - off) / a).round() as i64;
        for cc in c - 1..=c + 1 {
            let (cx, cy) = (cc as f32 * a + off, r as f32 * rh);
            let d = (px - cx).powi(2) + (py - cy).powi(2);
            if d < bd {
                sd = bd;
                bd = d;
                best = (cx, cy, r, cc);
            } else if d < sd {
                sd = d;
            }
        }
    }
    (best.0, best.1, best.2, best.3, sd.sqrt() - bd.sqrt())
}
