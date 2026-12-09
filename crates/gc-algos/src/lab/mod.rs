//! «Лабораторія»: фото й плівка, друк, скло, матеріали, ріст і генератори.
//! Алгоритми власні; розміри — відносно кадру, тож прев'ю й експорт однакові.
mod film;
mod generate;
mod glass;
mod print;

pub use film::{
    BwVintage, Cyanotype, Film35, FilmBurn, FilmGrain, GradientMap, LightLeak, Thermal,
    TonerTransfer,
};
pub use generate::TreeBranches;
pub use glass::{
    BrokenGlass, Fire, FrostedGlass, GlassBlocks, GlassPanel, Magnifier, OilSlick, PressedGlass,
    ReededGlass, SoapBubble, StainedGlass, Steam, WaterRipples,
};
pub use print::{
    CarbonCopy, CopperEngraving, EdgeLines, Emboss, Guilloche, Impressionist, InkBleed, InkWash,
    Lithograph, PaperTexture, Riso, StencilSpray, Woodblock, XeroxMelt,
};

pub(crate) use crate::motion::{Src, TAU, mix3, ramp, ramp_colors, render, smoothstep};
use crate::util::hash2;
use gc_core::ParamMap;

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
