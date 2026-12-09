//! Хвиля 4 — наука й матеріали: розбитий РК-екран, слід люмінофора, поляризоване
//! світло, кристали вісмуту, анодований титан, електронний мікроскоп, дзеркальний
//! лід, вулканічний попіл, полярне сяйво, радіоактивний розпад, ртуть, сортування
//! пікселів, рекурсія «картина в картині», відблиски лінзи, кріотріщини,
//! бульбашкова плівка, плазмова дуга, феррорідина й поділ клітин.
use super::{
    Src, TAU, blur1, centre, gradient, luma, luma_of, mix3, pct, render, screen, smoothstep,
    thin_film, voronoi,
};
use crate::motion::{frame_seed, pnoise, rnd, speed_of};
use crate::util::{fbm, hash2, value_noise};
use crate::{Category, Effect, EffectCtx, EffectMeta, Features};
use gc_core::params::{dial, dropdown, slider, toggle};
use gc_core::{Image, ParamMap};
use rayon::prelude::*;

fn too_small(img: &Image) -> bool {
    img.width() < 2 || img.height() < 2
}

#[inline]
fn rgb3(c: [f32; 4]) -> [f32; 3] {
    [c[0], c[1], c[2]]
}

/// Простий генератор випадкових чисел (xorshift).
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    fn f(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
    fn r(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.f()
    }
}

/// Інтерференція: частка світла `sin²(πR/λ)` для різниці ходу `r_nm`,
/// усереднена по трьох довжинах хвиль на кожен канал (кольори Мішеля-Леві).
fn spectral(r_nm: f32) -> [f32; 3] {
    const L: [[f32; 3]; 3] = [
        [600.0, 640.0, 680.0],
        [510.0, 540.0, 570.0],
        [430.0, 460.0, 490.0],
    ];
    L.map(|ls| {
        ls.iter()
            .map(|l| (std::f32::consts::PI * r_nm / l).sin().powi(2))
            .sum::<f32>()
            / 3.0
    })
}

/// Найближчий центр шестикутної ґратки з кроком `a`: (cx, cy, рядок, стовпець).
fn hex_center(px: f32, py: f32, a: f32) -> (f32, f32, i64, i64) {
    let rh = a * 0.866;
    let r0 = (py / rh).round() as i64;
    let mut best = (0.0, 0.0, 0, 0);
    let mut bd = f32::MAX;
    for r in r0 - 1..=r0 + 1 {
        let off = if r.rem_euclid(2) == 1 { a * 0.5 } else { 0.0 };
        let c = ((px - off) / a).round() as i64;
        for cc in c - 1..=c + 1 {
            let (cx, cy) = (cc as f32 * a + off, r as f32 * rh);
            let d = (px - cx).powi(2) + (py - cy).powi(2);
            if d < bd {
                bd = d;
                best = (cx, cy, r, cc);
            }
        }
    }
    best
}

// ---------- Розбитий РК-екран ----------

pub struct BrokenLcd;

static LCD_META: EffectMeta = EffectMeta {
    id: "broken-lcd",
    name: "Broken LCD",
    category: Category::Matter,
    description: "A cracked screen: black liquid crystal bleeds from the impact with rainbow fringes, dead pixel lines and glass cracks.",
    features: Features::NONE,
    controls: &[
        slider("centerX", "Center X", -100.0, 100.0, 1.0, 25.0),
        slider("centerY", "Center Y", -100.0, 100.0, 1.0, -20.0),
        slider("damage", "Damage", 0.0, 100.0, 1.0, 45.0),
        slider("bleed", "Ink Bleed", 0.0, 100.0, 1.0, 60.0),
        slider("lines", "Dead Lines", 0.0, 100.0, 1.0, 40.0),
        slider("cracks", "Cracks", 0.0, 100.0, 1.0, 50.0),
        slider("subpixels", "Subpixels", 0.0, 100.0, 1.0, 35.0),
    ],
};

struct DeadLine {
    vertical: bool,
    pos: f32,
    half: f32,
    color: [f32; 3],
    from: f32,
    to: f32,
}

impl Effect for BrokenLcd {
    fn meta(&self) -> &EffectMeta {
        &LCD_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (wf, hf) = (img.width() as f32, img.height() as f32);
        let side = wf.min(hf);
        let (cx, cy) = centre(p, wf, hf);
        let dmg = pct(p, "damage");
        let radius = side * (0.05 + 0.45 * dmg);
        let bleed = pct(p, "bleed");
        let subpix = pct(p, "subpixels");
        let seed = ctx.seed;
        const DEAD: [[f32; 3]; 6] = [
            [1.0, 0.0, 1.0],
            [0.0, 1.0, 0.0],
            [1.0, 1.0, 1.0],
            [0.0, 0.0, 0.0],
            [0.0, 1.0, 1.0],
            [1.0, 0.1, 0.1],
        ];
        let nl = (pct(p, "lines") * 16.0).round() as u32;
        let lines: Vec<DeadLine> = (0..nl)
            .map(|i| {
                let vertical = rnd(i, 0, seed) < 0.7;
                let (along, across) = if vertical { (hf, wf) } else { (wf, hf) };
                // Лінії тяжіють до місця удару.
                let base = if vertical { cx } else { cy };
                let pos = (base + (rnd(i, 1, seed) - 0.5) * across * 0.9).clamp(0.0, across);
                let from = if rnd(i, 4, seed) < 0.5 {
                    0.0
                } else {
                    rnd(i, 5, seed) * along * 0.6
                };
                DeadLine {
                    vertical,
                    pos,
                    half: 0.5 + rnd(i, 2, seed) * side * 0.004,
                    color: DEAD[(rnd(i, 3, seed) * 6.0) as usize % 6],
                    from,
                    to: from + along * (0.4 + 0.6 * rnd(i, 6, seed)),
                }
            })
            .collect();
        let nc = (3.0 + pct(p, "cracks") * 16.0).round() as u32;
        let cracks: Vec<(f32, f32)> = (0..nc)
            .map(|k| {
                (
                    rnd(k, 10, seed) * TAU,
                    radius * (1.2 + rnd(k, 11, seed) * 3.5) * pct(p, "cracks").max(0.15),
                )
            })
            .collect();
        let thick = side * 0.0018 + 0.6;
        let src = Src::new(img);
        render(img, |x, y| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let (dx, dy) = (px - cx, py - cy);
            let d = (dx * dx + dy * dy).sqrt();
            let ang = dy.atan2(dx);
            let n = fbm(px / side * 5.0, py / side * 5.0, seed, 4);
            let blob_r = radius * (0.5 + 1.0 * n) * (0.4 + bleed);
            let t = d / blob_r.max(1.0);
            let mut ink = 1.0 - smoothstep(0.8, 1.0, t);
            // Дрібні плями поруч.
            let spots = smoothstep(
                0.7,
                0.76,
                fbm(px / side * 16.0, py / side * 16.0, seed ^ 9, 3),
            ) * (1.0 - smoothstep(radius, radius * 3.0, d));
            ink = ink.max(spots * bleed);
            let fringe = smoothstep(0.55, 0.9, t) * (1.0 - smoothstep(1.0, 1.4, t)) * bleed;
            let mut c = rgb3(src.at(x as i32, y as i32));
            // Субпікселі стають видимі біля пошкодження.
            let near = 1.0 - smoothstep(radius, radius * 3.0, d);
            let k = subpix * (0.25 + 0.75 * near);
            if k > 0.0 {
                let mut m = [0.2; 3];
                m[x as usize % 3] = 1.0;
                let sub = [c[0] * m[0] * 1.8, c[1] * m[1] * 1.8, c[2] * m[2] * 1.8];
                c = mix3(c, sub, k);
            }
            if fringe > 0.0 {
                let rb = thin_film(t * 2.5 + n * 1.5);
                c = mix3(c, screen(c.map(|v| v * 0.5), rb), fringe * 0.85);
            }
            if ink > 0.0 {
                let sheen =
                    (value_noise(px / side * 30.0, py / side * 30.0, seed ^ 3) - 0.5) * 0.05;
                c = mix3(c, [0.02 + sheen, 0.015 + sheen, 0.03 + sheen], ink);
            }
            // Тріщини скла — промені від удару.
            let mut crack = 0.0f32;
            for (i, &(a0, len)) in cracks.iter().enumerate() {
                if d > len {
                    continue;
                }
                let wob = (value_noise(d / side * 9.0, i as f32 * 3.1, seed ^ 5) - 0.5) * 0.35;
                let mut da = (ang - a0 - wob).rem_euclid(TAU);
                if da > std::f32::consts::PI {
                    da -= TAU;
                }
                if da.abs() > 1.2 {
                    continue;
                }
                let perp = d * da.sin().abs();
                let fade = 1.0 - d / len;
                crack = crack.max((1.0 - smoothstep(0.0, thick, perp)) * fade.sqrt());
            }
            c = mix3(c, [0.92, 0.96, 1.0], crack * 0.8);
            for l in &lines {
                let (across, along) = if l.vertical { (px, py) } else { (py, px) };
                if (across - l.pos).abs() <= l.half && along >= l.from && along <= l.to {
                    c = l.color;
                }
            }
            c
        })
    }
}

// ---------- Слід люмінофора ----------

pub struct PhosphorTrail;

static PHOSPHOR_META: EffectMeta = EffectMeta {
    id: "phosphor-trail",
    name: "Phosphor Trail",
    category: Category::Matter,
    description: "An old oscilloscope tube: bright parts leave fading glowing trails, with phosphor tint and scanlines.",
    features: Features::NONE,
    controls: &[
        slider("length", "Length", 0.0, 100.0, 1.0, 40.0),
        dial("angle", "Angle", 180.0),
        slider("decay", "Decay", 0.0, 100.0, 1.0, 50.0),
        slider("glow", "Glow", 0.0, 100.0, 1.0, 50.0),
        dropdown(
            "tint",
            "Phosphor",
            &["green", "amber", "white", "blue", "photo"],
            "green",
        ),
        slider("scanlines", "Scanlines", 0.0, 100.0, 1.0, 40.0),
    ],
};

fn phosphor_tint(name: &str) -> Option<[f32; 3]> {
    match name {
        "green" => Some([0.3, 1.0, 0.45]),
        "amber" => Some([1.0, 0.68, 0.18]),
        "white" => Some([0.92, 0.95, 1.0]),
        "blue" => Some([0.35, 0.65, 1.0]),
        _ => None,
    }
}

impl Effect for PhosphorTrail {
    fn meta(&self) -> &EffectMeta {
        &PHOSPHOR_META
    }

    fn apply(&self, img: &Image, _ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = (img.width() as usize, img.height() as usize);
        let side = w.min(h) as f32;
        let src = Src::new(img);
        let l = luma_of(&src);
        let len = side * (0.01 + 0.4 * pct(p, "length"));
        let a = (p.num("angle") as f32).to_radians();
        let (ux, uy) = (a.cos(), a.sin());
        let tau = 0.08 + 0.92 * (1.0 - pct(p, "decay"));
        const TAPS: usize = 40;
        let trail: Vec<f32> = (0..w * h)
            .into_par_iter()
            .map(|i| {
                let (x, y) = ((i % w) as f32, (i / w) as f32);
                let mut best = 0.0f32;
                for k in 1..=TAPS {
                    let s = k as f32 / TAPS as f32;
                    let (sx, sy) = (x - ux * s * len, y - uy * s * len);
                    if sx < 0.0 || sy < 0.0 || sx >= w as f32 || sy >= h as f32 {
                        break;
                    }
                    let v = l[sy as usize * w + sx as usize];
                    let v = smoothstep(0.55, 0.95, v) * (-s / tau).exp();
                    best = best.max(v);
                }
                best
            })
            .collect();
        let glow_k = pct(p, "glow");
        let bright: Vec<f32> = l.iter().map(|&v| smoothstep(0.55, 1.0, v)).collect();
        let glow = blur1(&bright, w, h, side * (0.003 + 0.03 * glow_k));
        let tint = phosphor_tint(p.text("tint"));
        let scan = pct(p, "scanlines");
        let period = (side / 220.0).max(2.0);
        render(img, |x, y| {
            let i = y as usize * w + x as usize;
            let c = rgb3(src.at(x as i32, y as i32));
            let (base, t) = match tint {
                Some(t) => (t.map(|k| k * luma(c).powi(2) * 0.9), t),
                None => (c, [1.0, 1.0, 1.0]),
            };
            let add = trail[i] * 0.85 + glow[i] * glow_k * 1.2;
            let mut o = screen(base, t.map(|k| k * add));
            let s = 0.5 + 0.5 * (TAU * y as f32 / period).cos();
            o = o.map(|v| v * (1.0 - scan * 0.45 * s));
            o
        })
    }
}

// ---------- Поляризоване світло ----------

pub struct PolarizedLight;

static POLAR_META: EffectMeta = EffectMeta {
    id: "polarized-light",
    name: "Polarized Light",
    category: Category::Matter,
    description: "Plastic under crossed polarizers: hidden stress shows up as bands of interference colours.",
    features: Features::NONE,
    controls: &[
        slider("fringes", "Fringes", 0.0, 100.0, 1.0, 45.0),
        dropdown(
            "source",
            "Stress From",
            &["both", "edges", "brightness"],
            "both",
        ),
        slider("smooth", "Smoothness", 0.0, 100.0, 1.0, 40.0),
        dial("polarizer", "Polarizer", 0.0),
        toggle("circular", "Circular Polarizer", true),
        dropdown("background", "Background", &["dark", "light"], "dark"),
        slider("photo", "Photo", 0.0, 100.0, 1.0, 15.0),
    ],
};

impl Effect for PolarizedLight {
    fn meta(&self) -> &EffectMeta {
        &POLAR_META
    }

    fn apply(&self, img: &Image, _ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = (img.width() as usize, img.height() as usize);
        let side = w.min(h) as f32;
        let src = Src::new(img);
        let l = luma_of(&src);
        let sigma = side * (0.003 + 0.03 * pct(p, "smooth"));
        let g = gradient(&l, w, h);
        let mag: Vec<f32> = g.iter().map(|&(a, b)| (a * a + b * b).sqrt()).collect();
        let e = blur1(&mag, w, h, sigma * 1.5);
        let emax = e.iter().cloned().fold(1e-4f32, f32::max);
        let b = blur1(&l, w, h, sigma);
        let s: Vec<f32> = match p.text("source") {
            "edges" => e.iter().map(|v| v / emax).collect(),
            "brightness" => b,
            _ => e
                .iter()
                .zip(&b)
                .map(|(v, bb)| (v / emax) * 0.6 + bb * 0.5)
                .collect(),
        };
        let sg = gradient(&s, w, h);
        let range = 250.0 + pct(p, "fringes") * 3200.0;
        let pol = (p.num("polarizer") as f32).to_radians();
        let circular = p.flag("circular");
        let light = p.text("background") == "light";
        let photo = pct(p, "photo");
        render(img, |x, y| {
            let i = y as usize * w + x as usize;
            let r = s[i] * range;
            let mut c = spectral(r);
            if !circular {
                let (gx, gy) = sg[i];
                let th = gy.atan2(gx) - pol;
                let iso = (2.0 * th).sin().powi(2);
                c = c.map(|v| v * iso);
            }
            if light {
                c = c.map(|v| 1.0 - v);
            }
            let ph = rgb3(src.at(x as i32, y as i32));
            screen(c, ph.map(|v| v * photo))
        })
    }
}

// ---------- Кристали вісмуту ----------

pub struct BismuthCrystals;

static BISMUTH_META: EffectMeta = EffectMeta {
    id: "bismuth-crystals",
    name: "Bismuth Crystals",
    category: Category::Matter,
    description: "Stepped square hopper crystals with an iridescent oxide skin, shaded by the photo.",
    features: Features::NONE,
    controls: &[
        slider("size", "Size", 0.0, 100.0, 1.0, 40.0),
        slider("steps", "Steps", 2.0, 20.0, 1.0, 8.0),
        slider("rotation", "Rotation Jitter", 0.0, 100.0, 1.0, 60.0),
        slider("hue", "Hue Shift", 0.0, 100.0, 1.0, 0.0),
        slider("photo", "Photo", 0.0, 100.0, 1.0, 40.0),
        slider("mix", "Mix", 0.0, 100.0, 1.0, 100.0),
    ],
};

impl Effect for BismuthCrystals {
    fn meta(&self) -> &EffectMeta {
        &BISMUTH_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let side = img.width().min(img.height()) as f32;
        let cell = side * (0.05 + 0.4 * pct(p, "size"));
        let steps = p.num("steps").max(2.0) as f32;
        let jitter = pct(p, "rotation");
        let hue = pct(p, "hue");
        let photo = pct(p, "photo");
        let mix = pct(p, "mix");
        let seed = ctx.seed;
        let src = Src::new(img);
        render(img, |x, y| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let ((sx, sy), d1, d2) = voronoi(px, py, cell, seed);
            let id = hash2(sx.to_bits(), sy.to_bits(), seed ^ 0xB1);
            let a = (id - 0.5) * jitter * std::f32::consts::FRAC_PI_2;
            let (ca, sa) = (a.cos(), a.sin());
            let (dx, dy) = (px - sx, py - sy);
            let (lx, ly) = (dx * ca + dy * sa, -dx * sa + dy * ca);
            let cheb = lx.abs().max(ly.abs()) / (cell * 0.75);
            let t = cheb * steps;
            let level = t.floor();
            let fr = t - level;
            let ph = rgb3(src.at(x as i32, y as i32));
            let lm = luma(ph);
            let film = thin_film(level * 0.21 + id * 0.6 + hue + lm * photo * 0.5);
            // Сходинки: світлий край тераси, темніша западина.
            let rim = 1.0 - smoothstep(0.0, 0.14, fr);
            let side_light = if lx.abs() > ly.abs() {
                0.85 + 0.15 * lx.signum()
            } else {
                0.8 - 0.15 * ly.signum()
            };
            let shade = (0.55 + 0.35 * fr) * side_light;
            let fg = (film[0] + film[1] + film[2]) / 3.0;
            let film = film.map(|v| fg + (v - fg) * 0.75);
            let mut c = film.map(|v| (v * 0.85 + 0.1) * shade + rim * 0.35);
            let seam = 1.0 - smoothstep(0.0, side * 0.006, d2 - d1);
            c = c.map(|v| v * (1.0 - seam * 0.7));
            c = c.map(|v| v * (1.0 - photo + photo * (0.35 + lm * 1.1)));
            mix3(ph, c, mix)
        })
    }
}

// ---------- Анодований титан ----------

pub struct AnodizedTitanium;

static TITANIUM_META: EffectMeta = EffectMeta {
    id: "anodized-titanium",
    name: "Anodized Titanium",
    category: Category::Matter,
    description: "Brushed titanium with an oxide layer whose thickness follows brightness: bronze, purple, blue, gold, rose and green.",
    features: Features::NONE,
    controls: &[
        slider("voltage", "Voltage", 0.0, 100.0, 1.0, 55.0),
        slider("offset", "Base Tone", 0.0, 100.0, 1.0, 15.0),
        slider("bands", "Bands", 0.0, 12.0, 1.0, 0.0),
        slider("brushed", "Brushed", 0.0, 100.0, 1.0, 50.0),
        slider("angle", "Angle", 0.0, 180.0, 1.0, 0.0),
        slider("saturation", "Saturation", 0.0, 100.0, 1.0, 85.0),
        slider("mix", "Mix", 0.0, 100.0, 1.0, 100.0),
    ],
};

impl Effect for AnodizedTitanium {
    fn meta(&self) -> &EffectMeta {
        &TITANIUM_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let side = img.width().min(img.height()) as f32;
        let src = Src::new(img);
        let range = 60.0 + pct(p, "voltage") * 520.0;
        let off = 30.0 + pct(p, "offset") * 300.0;
        let bands = p.num("bands") as f32;
        let brushed = pct(p, "brushed");
        let a = (p.num("angle") as f32).to_radians();
        let (ca, sa) = (a.cos(), a.sin());
        let sat = pct(p, "saturation");
        let mix = pct(p, "mix");
        let seed = ctx.seed;
        render(img, |x, y| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let ph = rgb3(src.at(x as i32, y as i32));
            let mut lm = luma(ph);
            if bands >= 1.0 {
                lm = (lm * bands).round() / bands;
            }
            // Різниця ходу в плівці TiO₂ (n ≈ 2.4), туди й назад.
            let opd = 2.0 * 2.4 * (off + lm * range) * 0.5;
            let film = spectral(opd).map(|v| 1.0 - v);
            let (u, v) = (px * ca + py * sa, -px * sa + py * ca);
            let streak = (value_noise(u / side * 3.0, v / side * 400.0, seed) - 0.5) * 0.5
                + (value_noise(u / side * 12.0, v / side * 900.0, seed ^ 2) - 0.5) * 0.3;
            let metal = 0.55 + 0.2 * (lm - 0.5) + streak * brushed * 0.35;
            let grey = (film[0] + film[1] + film[2]) / 3.0;
            let col = film.map(|f| grey + (f - grey) * (0.4 + sat * 1.1));
            let c = col.map(|f| (f * 0.75 + 0.2) * (metal + 0.25) + streak * brushed * 0.08);
            mix3(ph, c, mix)
        })
    }
}

// ---------- Електронний мікроскоп (напилення золота) ----------

pub struct GoldSputter;

static SEM_META: EffectMeta = EffectMeta {
    id: "gold-sputter",
    name: "Gold Sputter",
    category: Category::Matter,
    description: "A scanning electron microscope look: glowing edges, detector shadows, beam noise, charging streaks and an info bar.",
    features: Features::NONE,
    controls: &[
        slider("edges", "Edge Glow", 0.0, 100.0, 1.0, 60.0),
        slider("shadow", "Shadow", 0.0, 100.0, 1.0, 40.0),
        slider("noise", "Noise", 0.0, 100.0, 1.0, 35.0),
        slider("charging", "Charging", 0.0, 100.0, 1.0, 30.0),
        slider("grain", "Gold Coat", 0.0, 100.0, 1.0, 30.0),
        dropdown("tint", "Tint", &["grey", "gold", "false-colour"], "grey"),
        toggle("bar", "Info Bar", true),
    ],
};

fn sem_tint(name: &str, v: f32) -> [f32; 3] {
    let v = v.clamp(0.0, 1.0);
    match name {
        "gold" => [(v * 1.15).min(1.0), v * 0.9, (v * v * 0.75).min(1.0)],
        "false-colour" => {
            const S: [[f32; 3]; 5] = [
                [0.02, 0.02, 0.15],
                [0.35, 0.05, 0.55],
                [0.9, 0.2, 0.35],
                [1.0, 0.7, 0.15],
                [1.0, 1.0, 0.8],
            ];
            let t = v * 4.0;
            let i = (t.floor() as usize).min(3);
            mix3(S[i], S[i + 1], t - i as f32)
        }
        _ => [v, v, v],
    }
}

impl Effect for GoldSputter {
    fn meta(&self) -> &EffectMeta {
        &SEM_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = (img.width() as usize, img.height() as usize);
        let side = w.min(h) as f32;
        let src = Src::new(img);
        let l0 = luma_of(&src);
        let l = blur1(&l0, w, h, side * 0.0015);
        let g = gradient(&l, w, h);
        let edges = pct(p, "edges");
        let shadow = pct(p, "shadow");
        let noise = pct(p, "noise");
        let grain = pct(p, "grain");
        let seed = ctx.seed;
        // Заряджання: світлі ділянки «тягнуть» смуги праворуч.
        let charging = pct(p, "charging");
        let mut streak = vec![0.0f32; w * h];
        streak.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            let mut acc = 0.0f32;
            let decay = 1.0 - 1.0 / (side * 0.05 * (0.2 + charging)).max(2.0);
            for (x, s) in row.iter_mut().enumerate() {
                let v = l[y * w + x];
                acc = (acc * decay).max(smoothstep(0.8, 0.97, v));
                *s = acc;
            }
        });
        let bar_h = if p.flag("bar") {
            (h as f32 * 0.075).max(4.0)
        } else {
            0.0
        };
        let bar_top = h as f32 - bar_h;
        let tint = p.text("tint");
        render(img, |x, y| {
            let (xf, yf) = (x as f32 + 0.5, y as f32 + 0.5);
            if yf > bar_top {
                // Інформаційна смуга з масштабною лінійкою.
                let (bx0, bx1) = (w as f32 * 0.72, w as f32 * 0.95);
                let by = bar_top + bar_h * 0.5;
                let th = (bar_h * 0.08).max(1.0);
                let on_bar = xf >= bx0 && xf <= bx1 && (yf - by).abs() <= th;
                let tick = ((xf - bx0).abs() <= th || (xf - bx1).abs() <= th)
                    && (yf - by).abs() <= bar_h * 0.25;
                let blocks = xf > w as f32 * 0.04
                    && xf < w as f32 * 0.45
                    && (yf - by).abs() <= bar_h * 0.12
                    && hash2((xf / (bar_h * 0.35)) as u32, 0, seed ^ 0xBA) < 0.75;
                let v = if on_bar || tick {
                    0.95
                } else if blocks {
                    0.55
                } else {
                    0.03
                };
                return [v, v, v];
            }
            let i = y as usize * w + x as usize;
            let (gx, gy) = g[i];
            let mag = (gx * gx + gy * gy).sqrt();
            let mut v = l[i] * 0.55 + 0.18;
            v += smoothstep(0.0, 0.25, mag) * edges * 0.6;
            v += (-gx * 0.7 - gy * 0.7) * shadow * 1.5;
            v += (value_noise(xf / side * 260.0, yf / side * 260.0, seed ^ 7) - 0.5) * grain * 0.22;
            v += streak[i] * charging * 0.45;
            let gn = (hash2(x, y, seed) + hash2(x, y, seed ^ 0x55) - 1.0) * 0.3;
            let line = (hash2(0, y, seed ^ 0x99) - 0.5) * 0.08;
            v += (gn + line) * noise;
            sem_tint(tint, v)
        })
    }
}

// ---------- Дзеркальний лід ----------

pub struct MirrorIce;

static ICE_META: EffectMeta = EffectMeta {
    id: "mirror-ice",
    name: "Mirror Ice",
    category: Category::Matter,
    description: "The picture frozen under a glossy sheet of ice: reflections, cracks, trapped bubbles, skate scratches and frost.",
    features: Features::NONE,
    controls: &[
        slider("reflection", "Reflection", 0.0, 100.0, 1.0, 35.0),
        slider("cracks", "Cracks", 0.0, 100.0, 1.0, 45.0),
        slider("bubbles", "Bubbles", 0.0, 100.0, 1.0, 35.0),
        slider("scratches", "Scratches", 0.0, 100.0, 1.0, 40.0),
        slider("frost", "Frost", 0.0, 100.0, 1.0, 30.0),
        slider("tint", "Cold Tint", 0.0, 100.0, 1.0, 50.0),
    ],
};

/// Холодний відтінок: трохи знебарвити й зсунути в синє.
#[inline]
fn chill(c: [f32; 3], k: f32) -> [f32; 3] {
    let l = luma(c);
    let cold = [
        (l * 0.25 + c[0] * 0.55) * 0.92 + 0.02,
        (l * 0.25 + c[1] * 0.6) * 1.0 + 0.06,
        (l * 0.25 + c[2] * 0.7) * 1.05 + 0.12,
    ];
    mix3(c, cold, k)
}

impl Effect for MirrorIce {
    fn meta(&self) -> &EffectMeta {
        &ICE_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (wf, hf) = (img.width() as f32, img.height() as f32);
        let side = wf.min(hf);
        let src = Src::new(img);
        let seed = ctx.seed;
        let refl = pct(p, "reflection");
        let cracks = pct(p, "cracks");
        let bubbles = pct(p, "bubbles");
        let frost = pct(p, "frost");
        let tint = pct(p, "tint");
        let ns = (pct(p, "scratches") * 22.0).round() as u32;
        // Подряпини: (точка, напрям, довжина, кривина).
        let scratches: Vec<[f32; 6]> = (0..ns)
            .map(|k| {
                let a = rnd(k, 1, seed) * TAU;
                [
                    rnd(k, 2, seed) * wf,
                    rnd(k, 3, seed) * hf,
                    a.cos(),
                    a.sin(),
                    side * (0.15 + 0.6 * rnd(k, 4, seed)),
                    (rnd(k, 5, seed) - 0.5) * 2.0 / side,
                ]
            })
            .collect();
        let cell = side * 0.22;
        let bcell = side * 0.05;
        render(img, |x, y| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            // Тріщини: дві шкали Вороного, плити трохи зсунуті.
            let ((sx, sy), d1, d2) = voronoi(px, py, cell, seed ^ 0x1CE);
            let (_, e1, e2) = voronoi(px, py, cell * 0.38, seed ^ 0x2CE);
            let edge = (d2 - d1).min((e2 - e1) * 1.6);
            let line = (1.0 - smoothstep(0.0, side * 0.0035, edge)) * cracks;
            let sh = side * 0.006 * cracks;
            let ox = (hash2(sx.to_bits(), sy.to_bits(), seed) - 0.5) * sh;
            let oy = (hash2(sy.to_bits(), sx.to_bits(), seed) - 0.5) * sh;
            let mut c = rgb3(src.sample(px + ox, py + oy));
            c = chill(c, tint);
            // Відбиття: перевернутий кадр, сильніше донизу.
            if refl > 0.0 {
                let r = rgb3(src.sample(px + ox * 3.0, hf - py));
                let f = refl * (0.15 + 0.6 * (py / hf).powf(1.5));
                c = screen(
                    c.map(|v| v * (1.0 - f * 0.3)),
                    chill(r, 0.5).map(|v| v * f * 0.8),
                );
            }
            // Глянцевий відблиск по діагоналі.
            let sheen = smoothstep(0.35, 0.0, ((px / wf - py / hf) - 0.15).abs()) * 0.06;
            c = c.map(|v| v + sheen);
            c = mix3(c, [0.88, 0.95, 1.0], line * 0.75);
            // Бульбашки повітря.
            if bubbles > 0.0 {
                let (gx, gy) = ((px / bcell).floor(), (py / bcell).floor());
                let (hx, hy) = (gx as i32 as u32, gy as i32 as u32);
                if hash2(hx, hy, seed ^ 0xB0) < bubbles * 0.6 {
                    let bx = (gx + 0.2 + 0.6 * hash2(hx, hy, seed ^ 1)) * bcell;
                    let by = (gy + 0.2 + 0.6 * hash2(hx, hy, seed ^ 2)) * bcell;
                    let br = bcell * (0.04 + 0.16 * hash2(hx, hy, seed ^ 3).powi(2));
                    let d = ((px - bx).powi(2) + (py - by).powi(2)).sqrt();
                    let ring = 1.0 - smoothstep(0.0, br * 0.3 + 0.6, (d - br).abs());
                    let fill = 1.0 - smoothstep(br * 0.8, br, d);
                    c = c.map(|v| v + fill * 0.06 + ring * 0.45);
                }
            }
            for s in &scratches {
                let (dx, dy) = (px - s[0], py - s[1]);
                let t = dx * s[2] + dy * s[3];
                if t.abs() > s[4] {
                    continue;
                }
                let perp = (-dx * s[3] + dy * s[2]) - s[5] * t * t;
                let k = 1.0 - smoothstep(0.0, side * 0.0012 + 0.5, perp.abs());
                c = c.map(|v| v + k * 0.28 * (1.0 - (t / s[4]).abs()));
            }
            if frost > 0.0 {
                let u = (px / wf - 0.5).abs().max((py / hf - 0.5).abs()) * 2.0;
                let n = fbm(px / side * 9.0, py / side * 9.0, seed ^ 0xF0, 5);
                let f = smoothstep(0.55, 1.0, u + (n - 0.5) * 0.7) * frost
                    + smoothstep(0.0, side * 0.02, side * 0.02 - edge) * frost * 0.3;
                c = mix3(c, [0.9, 0.95, 1.0], f.min(1.0) * 0.85);
            }
            c
        })
    }
}

// ---------- Вулканічний попіл ----------

pub struct VolcanicAsh;

static ASH_META: EffectMeta = EffectMeta {
    id: "volcanic-ash",
    name: "Volcanic Ash",
    category: Category::Matter,
    description: "A dim, ash-filled sky: grey flakes and a few embers drift down over a lava glow from below.",
    features: Features::NONE,
    controls: &[
        slider("amount", "Amount", 0.0, 100.0, 1.0, 55.0),
        slider("size", "Flake Size", 0.0, 100.0, 1.0, 40.0),
        slider("wind", "Wind", -100.0, 100.0, 1.0, 20.0),
        slider("glow", "Lava Glow", 0.0, 100.0, 1.0, 40.0),
        slider("embers", "Embers", 0.0, 100.0, 1.0, 20.0),
        slider("haze", "Haze", 0.0, 100.0, 1.0, 35.0),
        slider("speed", "Speed", -5.0, 6.0, 1.0, 1.0),
    ],
};

impl Effect for VolcanicAsh {
    fn meta(&self) -> &EffectMeta {
        &ASH_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (wf, hf) = (img.width() as f32, img.height() as f32);
        let side = wf.min(hf);
        let src = Src::new(img);
        let amount = pct(p, "amount");
        let size = pct(p, "size");
        let wind = (p.num("wind") / 100.0) as f32;
        let glow = pct(p, "glow");
        let embers = pct(p, "embers");
        let haze = pct(p, "haze");
        let t = ctx.phase * speed_of(p);
        let seed = ctx.seed;
        const LAYERS: [f32; 3] = [0.018, 0.03, 0.05];
        let layers: Vec<(f32, u32)> = LAYERS
            .iter()
            .map(|s| {
                let c = side * s * (0.5 + size);
                (c, (hf / c).ceil() as u32 + 1)
            })
            .collect();
        render(img, |x, y| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let ph = rgb3(src.at(x as i32, y as i32));
            // Попелясте небо: знебарвлення, затемнення вгорі, жар унизу.
            let l = luma(ph);
            let grey = [l * 0.95 + 0.02, l * 0.92 + 0.02, l * 0.9 + 0.02];
            let mut c = mix3(ph, grey, 0.4 + amount * 0.45);
            c = c.map(|v| v * (0.55 + 0.45 * (py / hf)));
            let flick = pnoise(px / side * 3.0, t * 4.0, 4, seed ^ 0x6A);
            let g = smoothstep(0.45, 1.0, py / hf) * glow * (0.75 + 0.5 * flick);
            c = screen(c, [g * 0.9, g * 0.32, g * 0.06]);
            if haze > 0.0 {
                // Серпанок пливе вниз; зсув за цикл — рівно період шуму.
                let n = pnoise(
                    px / side * 2.5 - py / side * wind,
                    py / side * 2.5 - t * 6.0,
                    6,
                    seed ^ 0x4A,
                );
                c = mix3(c, [0.42, 0.4, 0.39], (n * haze * 0.55).min(0.8));
            }
            for (li, &(cell, period)) in layers.iter().enumerate() {
                let lift = t * period as f32 * (1 + li as u32) as f32;
                let v = py / cell - lift;
                let u = px / cell - wind * (py / cell) * 0.6;
                let (gx, gy) = (u.floor(), v.floor());
                let hx = gx as i32 as u32;
                let hy = (gy as i64).rem_euclid(period as i64) as u32;
                let s2 = seed ^ (li as u64 * 0x1F1F);
                if hash2(hx, hy, s2) > amount * 0.7 {
                    continue;
                }
                let fx = gx + 0.15 + 0.7 * hash2(hx, hy, s2 ^ 1);
                let fy = gy + 0.15 + 0.7 * hash2(hx, hy, s2 ^ 2);
                let r = 0.06 + 0.14 * hash2(hx, hy, s2 ^ 3);
                let d = ((u - fx).powi(2) * 1.6 + (v - fy).powi(2)).sqrt();
                let a = 1.0 - smoothstep(r * 0.6, r, d);
                if a <= 0.0 {
                    continue;
                }
                let col = if hash2(hx, hy, s2 ^ 4) < embers * 0.4 {
                    [1.0, 0.45 + 0.3 * hash2(hx, hy, s2 ^ 5), 0.1]
                } else {
                    let k = 0.3 + 0.35 * hash2(hx, hy, s2 ^ 6);
                    [k, k * 0.97, k * 0.95]
                };
                c = mix3(c, col, a * (0.6 + 0.15 * li as f32));
            }
            c
        })
    }
}

// ---------- Полярне сяйво ----------

pub struct AuroraShimmer;

static AURORA_META: EffectMeta = EffectMeta {
    id: "aurora-shimmer",
    name: "Aurora Shimmer",
    category: Category::Matter,
    description: "Waving curtains of northern lights with fine vertical rays, glowing over the darker parts of the sky.",
    features: Features::NONE,
    controls: &[
        slider("intensity", "Intensity", 0.0, 100.0, 1.0, 75.0),
        slider("night", "Night", 0.0, 100.0, 1.0, 65.0),
        slider("height", "Height", 0.0, 100.0, 1.0, 55.0),
        slider("curtains", "Curtains", 1.0, 4.0, 1.0, 2.0),
        slider("waviness", "Waviness", 0.0, 100.0, 1.0, 50.0),
        slider("rays", "Rays", 0.0, 100.0, 1.0, 50.0),
        dropdown(
            "colors",
            "Colours",
            &["green", "mixed", "pink", "blue"],
            "mixed",
        ),
        slider("speed", "Speed", -5.0, 6.0, 1.0, 1.0),
    ],
};

impl Effect for AuroraShimmer {
    fn meta(&self) -> &EffectMeta {
        &AURORA_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = (img.width() as usize, img.height() as usize);
        let (wf, hf) = (w as f32, h as f32);
        let side = wf.min(hf);
        let src = Src::new(img);
        let inten = pct(p, "intensity");
        let night = pct(p, "night");
        let height = pct(p, "height");
        let nb = p.num("curtains").clamp(1.0, 4.0) as usize;
        let wav = pct(p, "waviness");
        let rays = pct(p, "rays");
        const P: u32 = 6;
        let t = ctx.phase * speed_of(p) * P as f32;
        let seed = ctx.seed;
        let (low, high) = match p.text("colors") {
            "green" => ([0.25, 1.0, 0.45], [0.15, 0.7, 0.4]),
            "pink" => ([1.0, 0.35, 0.65], [0.6, 0.25, 0.9]),
            "blue" => ([0.3, 0.75, 1.0], [0.4, 0.3, 1.0]),
            _ => ([0.25, 1.0, 0.5], [0.75, 0.25, 0.85]),
        };
        // Нижній край кожної завіси та яскравість променів — по стовпцях.
        let cols: Vec<Vec<(f32, f32)>> = (0..nb)
            .map(|b| {
                let bs = seed ^ (b as u64 * 0xA11);
                let base = hf * (0.18 + 0.5 * height) * (0.75 + 0.25 * b as f32 / nb as f32);
                (0..w)
                    .map(|x| {
                        let xs = x as f32 / side;
                        let wv = (pnoise(xs * 1.6 + b as f32 * 5.0, t, P, bs) - 0.5) * 2.0
                            + (pnoise(xs * 4.0, t * 2.0, P * 2, bs ^ 1) - 0.5) * 0.5;
                        let y0 = base + wv * hf * 0.18 * (0.3 + wav);
                        let r = pnoise(xs * 45.0, t * 3.0, P * 3, bs ^ 2);
                        let ray = 1.0 - rays * 0.8 * (1.0 - r * r);
                        (y0, ray)
                    })
                    .collect()
            })
            .collect();
        render(img, |x, y| {
            let py = y as f32 + 0.5;
            let ph = rgb3(src.at(x as i32, y as i32));
            // Ніч: темніше й синіше, особливо вгорі.
            let nk = night * (0.75 - 0.35 * py / hf);
            let ph = mix3(ph, [ph[0] * 0.15, ph[1] * 0.2, ph[2] * 0.35 + 0.02], nk);
            let mut add = [0.0f32; 3];
            for (b, col) in cols.iter().enumerate() {
                let (y0, ray) = col[x as usize];
                let len = hf * (0.12 + 0.25 * height) * (1.0 - 0.15 * b as f32);
                let dy = y0 - py;
                let i = if dy >= 0.0 {
                    (-dy / len).exp()
                } else {
                    (dy / (len * 0.05)).exp()
                };
                let k = (dy / len).clamp(0.0, 1.0);
                let c = mix3(low, high, k.sqrt());
                let a = i * ray * (1.0 - 0.2 * b as f32);
                for j in 0..3 {
                    add[j] += c[j] * a;
                }
            }
            // Сяйво помітніше на темному.
            let dark = 1.0 - luma(ph) * 0.6;
            screen(ph, add.map(|v| (v * inten * dark).min(1.0)))
        })
    }
}

// ---------- Радіоактивний розпад ----------

pub struct RadioactiveDecay;

static DECAY_META: EffectMeta = EffectMeta {
    id: "radioactive-decay",
    name: "Radioactive Decay",
    category: Category::Matter,
    description: "The picture decays cell by cell into glowing static, with Geiger sparks and a radioactive glow on bright areas.",
    features: Features::NONE,
    controls: &[
        slider("amount", "Amount", 0.0, 100.0, 1.0, 35.0),
        slider("size", "Cell Size", 0.0, 100.0, 1.0, 25.0),
        slider("glow", "Glow", 0.0, 100.0, 1.0, 50.0),
        slider("sparks", "Sparks", 0.0, 100.0, 1.0, 40.0),
        dropdown("tint", "Tint", &["green", "blue", "amber"], "green"),
        slider("speed", "Speed", -5.0, 6.0, 1.0, 1.0),
    ],
};

impl Effect for RadioactiveDecay {
    fn meta(&self) -> &EffectMeta {
        &DECAY_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = (img.width() as usize, img.height() as usize);
        let side = w.min(h) as f32;
        let src = Src::new(img);
        let amount = pct(p, "amount");
        let cell = (side * (0.004 + 0.05 * pct(p, "size"))).max(1.0);
        let glow_k = pct(p, "glow");
        let sparks = pct(p, "sparks");
        let tint = match p.text("tint") {
            "blue" => [0.3, 0.6, 1.0],
            "amber" => [1.0, 0.65, 0.15],
            _ => [0.45, 1.0, 0.25],
        };
        let cyc = ctx.phase * speed_of(p);
        let fseed = frame_seed(ctx.seed, ctx.phase.rem_euclid(1.0));
        let seed = ctx.seed;
        let l = luma_of(&src);
        let bright: Vec<f32> = l.iter().map(|&v| smoothstep(0.6, 1.0, v)).collect();
        let glow = blur1(&bright, w, h, side * 0.02);
        let spark_cell = (side * 0.006).max(2.0);
        render(img, |x, y| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let i = y as usize * w + x as usize;
            let ph = rgb3(src.at(x as i32, y as i32));
            let mut c = screen(ph, tint.map(|t| t * glow[i] * glow_k * 0.8));
            let (gx, gy) = ((px / cell) as u32, (py / cell) as u32);
            let tau = hash2(gx, gy, seed);
            let state = (cyc - tau).rem_euclid(1.0);
            if state < amount {
                let n = hash2(
                    x / 2,
                    y / 2,
                    fseed ^ hash2(gx, gy, seed ^ 3).to_bits() as u64,
                );
                let fade = state / amount.max(1e-3);
                let stat = tint.map(|t| t * n * (0.25 + 0.45 * (1.0 - fade)));
                let k = 0.55 + 0.45 * smoothstep(0.0, 0.25, fade);
                c = mix3(c, stat, k);
                // Спалах у мить розпаду.
                let flash = 1.0 - smoothstep(0.0, 0.06, fade);
                c = screen(c, tint.map(|t| t * flash));
            }
            if sparks > 0.0 {
                let (sx, sy) = ((px / spark_cell) as u32, (py / spark_cell) as u32);
                if hash2(sx, sy, fseed) < sparks * 0.004 {
                    c = screen(c, [0.9, 1.0, 0.9]);
                }
            }
            c
        })
    }
}

// ---------- Рідка ртуть ----------

pub struct LiquidMercury;

static MERCURY_META: EffectMeta = EffectMeta {
    id: "liquid-mercury",
    name: "Liquid Mercury",
    category: Category::Matter,
    description: "The picture turned into a mirror-like liquid metal relief that reflects a bright studio.",
    features: Features::NONE,
    controls: &[
        slider("smooth", "Smoothness", 0.0, 100.0, 1.0, 45.0),
        slider("depth", "Depth", 0.0, 100.0, 1.0, 60.0),
        slider("ripples", "Ripples", 0.0, 100.0, 1.0, 20.0),
        dropdown(
            "metal",
            "Metal",
            &["mercury", "gold", "copper", "black-chrome"],
            "mercury",
        ),
        slider("mix", "Mix", 0.0, 100.0, 1.0, 100.0),
    ],
};

/// Студійне оточення для відбиття: світле небо, темна лінія горизонту, сірий низ.
fn studio(rx: f32, ry: f32) -> f32 {
    let t = 0.3 - ry;
    let mut v = if t > 0.0 {
        0.45 + 0.55 * t.min(1.0).sqrt()
    } else {
        0.2 - 0.15 * (-t).min(1.0).sqrt()
    };
    v *= 1.0 - 0.6 * (1.0 - smoothstep(0.0, 0.08, t.abs()));
    // Софтбокс.
    if rx > 0.15 && rx < 0.55 && ry > -0.75 && ry < -0.3 {
        v += 0.6;
    }
    v
}

impl Effect for LiquidMercury {
    fn meta(&self) -> &EffectMeta {
        &MERCURY_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = (img.width() as usize, img.height() as usize);
        let side = w.min(h) as f32;
        let src = Src::new(img);
        let l = luma_of(&src);
        let ripples = pct(p, "ripples");
        let seed = ctx.seed;
        let mut hgt = blur1(&l, w, h, side * (0.004 + 0.04 * pct(p, "smooth")));
        if ripples > 0.0 {
            hgt.par_iter_mut().enumerate().for_each(|(i, v)| {
                let (x, y) = ((i % w) as f32 / side, (i / w) as f32 / side);
                *v += (fbm(x * 14.0, y * 14.0, seed, 3) - 0.5) * ripples * 0.15;
            });
        }
        let g = gradient(&hgt, w, h);
        // Нахил нормуємо на «типовий» градієнт (95-й перцентиль), тож рельєф
        // виразний і на м'яких фото.
        let mut mags: Vec<f32> = g.iter().map(|&(a, b)| a.hypot(b)).collect();
        let k95 = mags.len() * 95 / 100;
        let g95 = *mags.select_nth_unstable_by(k95, f32::total_cmp).1;
        let depth = (0.2 + pct(p, "depth") * 2.0) / g95.max(1e-4);
        let (wf, hf) = (w as f32, h as f32);
        let tint = match p.text("metal") {
            "gold" => [1.0, 0.8, 0.42],
            "copper" => [0.98, 0.6, 0.45],
            "black-chrome" => [0.45, 0.47, 0.52],
            _ => [0.93, 0.95, 0.98],
        };
        let mix = pct(p, "mix");
        render(img, |x, y| {
            let i = y as usize * w + x as usize;
            let (gx, gy) = g[i];
            // Легка опуклість усієї поверхні, щоб пласкі місця теж віддзеркалювали.
            let (u, v) = (x as f32 / wf - 0.5, y as f32 / hf - 0.5);
            let (nx, ny, nz) = (-gx * depth + u * 0.9, -gy * depth + v * 0.9, 1.0f32);
            let nl = (nx * nx + ny * ny + nz * nz).sqrt();
            let (nx, ny, nz) = (nx / nl, ny / nl, nz / nl);
            let (rx, ry) = (2.0 * nz * nx, 2.0 * nz * ny);
            let mut v = studio(rx, ry);
            // Різкий блік.
            let spec = (1.0 - ((nx + 0.35).powi(2) + (ny + 0.45).powi(2)).sqrt() * 5.0).max(0.0);
            v += spec.powi(3) * 0.8;
            let c = tint.map(|t| (v * t).min(1.0));
            mix3(rgb3(src.at(x as i32, y as i32)), c, mix)
        })
    }
}

// ---------- Сортування пікселів ----------

pub struct PixelSort;

static SORT_META: EffectMeta = EffectMeta {
    id: "pixel-sort",
    name: "Pixel Sort",
    category: Category::Matter,
    description: "Runs of pixels within a brightness band are sorted along rows or columns into smeared streaks.",
    features: Features::NONE,
    controls: &[
        dropdown(
            "direction",
            "Direction",
            &["horizontal", "vertical"],
            "vertical",
        ),
        dropdown(
            "sortBy",
            "Sort By",
            &["brightness", "hue", "saturation"],
            "brightness",
        ),
        dropdown("spans", "Spans", &["threshold", "random"], "threshold"),
        slider("low", "Threshold Low", 0.0, 100.0, 1.0, 25.0),
        slider("high", "Threshold High", 0.0, 100.0, 1.0, 80.0),
        slider("maxLength", "Max Length", 0.0, 100.0, 1.0, 100.0),
        toggle("reverse", "Reverse", false),
    ],
};

fn hue_sat(c: [u8; 4]) -> (f32, f32) {
    let [r, g, b] = [c[0] as f32, c[1] as f32, c[2] as f32].map(|v| v / 255.0);
    let mx = r.max(g).max(b);
    let mn = r.min(g).min(b);
    let d = mx - mn;
    if d < 1e-5 {
        return (0.0, 0.0);
    }
    let hue = if mx == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if mx == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    } / 6.0;
    (hue, d / mx)
}

impl Effect for PixelSort {
    fn meta(&self) -> &EffectMeta {
        &SORT_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = (img.width() as usize, img.height() as usize);
        let vertical = p.text("direction") == "vertical";
        let (n_lines, n_len) = if vertical { (w, h) } else { (h, w) };
        let raw = img.as_raw();
        let px_at = |line: usize, k: usize| -> [u8; 4] {
            let (x, y) = if vertical { (line, k) } else { (k, line) };
            let i = (y * w + x) * 4;
            [raw[i], raw[i + 1], raw[i + 2], raw[i + 3]]
        };
        let (lo, hi) = (pct(p, "low"), pct(p, "high"));
        let (lo, hi) = (lo.min(hi), lo.max(hi));
        let max_len = ((pct(p, "maxLength") * n_len as f32) as usize).max(2);
        let by = p.text("sortBy");
        let random = p.text("spans") == "random";
        let reverse = p.flag("reverse");
        let seed = ctx.seed;
        let key = |c: [u8; 4]| -> f32 {
            match by {
                "hue" => hue_sat(c).0,
                "saturation" => hue_sat(c).1,
                _ => luma([c[0], c[1], c[2]].map(|v| v as f32 / 255.0)),
            }
        };
        let lines: Vec<Vec<[u8; 4]>> = (0..n_lines)
            .into_par_iter()
            .map(|line| {
                let mut v: Vec<[u8; 4]> = (0..n_len).map(|k| px_at(line, k)).collect();
                let inside = |k: usize, c: [u8; 4]| -> bool {
                    if random {
                        hash2(line as u32, k as u32 / 7, seed) > 0.08
                    } else {
                        let l = luma([c[0], c[1], c[2]].map(|v| v as f32 / 255.0));
                        l >= lo && l <= hi
                    }
                };
                let mut k = 0;
                while k < n_len {
                    if !inside(k, v[k]) {
                        k += 1;
                        continue;
                    }
                    let limit = if random {
                        let r = hash2(line as u32, k as u32, seed ^ 0x51);
                        ((r * max_len as f32) as usize).max(2)
                    } else {
                        max_len
                    };
                    let mut e = k;
                    while e < n_len && e - k < limit && inside(e, v[e]) {
                        e += 1;
                    }
                    let span = &mut v[k..e];
                    span.sort_by(|a, b| key(*a).total_cmp(&key(*b)));
                    if reverse {
                        span.reverse();
                    }
                    k = e.max(k + 1);
                }
                v
            })
            .collect();
        let mut out = img.clone();
        out.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
            for x in 0..w {
                let c = if vertical { lines[x][y] } else { lines[y][x] };
                // Альфа лишається на місці — сортуються тільки кольори.
                row[x * 4..x * 4 + 3].copy_from_slice(&c[..3]);
            }
        });
        out
    }
}

// ---------- Картина в картині ----------

pub struct Droste;

static DROSTE_META: EffectMeta = EffectMeta {
    id: "droste",
    name: "Droste Recursion",
    category: Category::Matter,
    description: "The picture contains a smaller copy of itself, again and again, with an endless zoom into the frames.",
    features: Features::NONE,
    controls: &[
        slider("inner", "Inner Size", 10.0, 90.0, 1.0, 45.0),
        slider("centerX", "Center X", -100.0, 100.0, 1.0, 0.0),
        slider("centerY", "Center Y", -100.0, 100.0, 1.0, 0.0),
        slider("twist", "Twist", -180.0, 180.0, 1.0, 0.0),
        slider("frame", "Frame", 0.0, 100.0, 1.0, 30.0),
        dropdown("zoom", "Zoom", &["in", "out", "none"], "in"),
        slider("speed", "Speed", -5.0, 4.0, 1.0, 1.0),
    ],
};

impl Effect for Droste {
    fn meta(&self) -> &EffectMeta {
        &DROSTE_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (wf, hf) = (img.width() as f32, img.height() as f32);
        let side = wf.min(hf);
        let (cx, cy) = centre(p, wf, hf);
        let (cx, cy) = (cx.clamp(1.0, wf - 1.0), cy.clamp(1.0, hf - 1.0));
        let s = pct(p, "inner").clamp(0.1, 0.9);
        let ls = s.ln();
        let z = match p.text("zoom") {
            "in" => ctx.phase * speed_of(p),
            "out" => -ctx.phase * speed_of(p),
            _ => 0.0,
        };
        let zs = s.powf(z);
        let tw = (p.num("twist") as f32).to_radians();
        let frame = pct(p, "frame");
        let fw = side * 0.006 * frame;
        let src = Src::new(img);
        render(img, |x, y| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let (dx, dy) = ((px - cx) * zs, (py - cy) * zs);
            let rx = dx / if dx > 0.0 { wf - cx } else { cx };
            let ry = dy / if dy > 0.0 { hf - cy } else { cy };
            let rho = rx.abs().max(ry.abs()).max(1e-6);
            // Запас 1e-4: точки рівно на межі рівня не «перескакують» на шві петлі.
            let k = (rho.ln() / ls + 1e-4).floor();
            let sc = s.powf(-k);
            let (mut ux, mut uy) = (dx * sc, dy * sc);
            if tw != 0.0 {
                let a = tw * k;
                let (ca, sa) = (a.cos(), a.sin());
                (ux, uy) = (ux * ca - uy * sa, ux * sa + uy * ca);
            }
            if tw != 0.0 && z != 0.0 {
                // Загальний поворот, щоб петля із закрученням замикалась.
                let a = -tw * z;
                let (ca, sa) = (a.cos(), a.sin());
                (ux, uy) = (ux * ca - uy * sa, ux * sa + uy * ca);
            }
            let mut c = rgb3(src.sample(cx + ux, cy + uy));
            if fw > 0.0 {
                // Рамка на межі кожного рівня: відстань до неї у пікселях кадру.
                let ext = if rx.abs() >= ry.abs() {
                    if dx > 0.0 { wf - cx } else { cx }
                } else if dy > 0.0 {
                    hf - cy
                } else {
                    cy
                };
                let d = ext * (s.powf(k) - rho) / zs;
                let edge = 1.0 - smoothstep(fw * 0.6, fw, d);
                let shade = 1.0 - smoothstep(fw, fw * 3.0, d);
                c = c.map(|v| v * (1.0 - shade * 0.35));
                c = mix3(c, [0.96, 0.95, 0.92], edge);
            }
            c
        })
    }
}

// ---------- Відблиски лінзи ----------

pub struct LensFlare;

static FLARE_META: EffectMeta = EffectMeta {
    id: "lens-flare",
    name: "Lens Flares",
    category: Category::Matter,
    description: "A bright light hits the lens: glow, starburst rays, a halo ring, an anamorphic streak and a row of ghosts.",
    features: Features::NONE,
    controls: &[
        dropdown(
            "source",
            "Light Source",
            &["brightest", "manual"],
            "brightest",
        ),
        slider("centerX", "Center X", -100.0, 100.0, 1.0, -45.0),
        slider("centerY", "Center Y", -100.0, 100.0, 1.0, -55.0),
        slider("intensity", "Intensity", 0.0, 100.0, 1.0, 60.0),
        slider("ghosts", "Ghosts", 0.0, 100.0, 1.0, 50.0),
        slider("rays", "Rays", 0.0, 100.0, 1.0, 40.0),
        slider("streak", "Streak", 0.0, 100.0, 1.0, 40.0),
        slider("halo", "Halo", 0.0, 100.0, 1.0, 40.0),
        dropdown("tint", "Tint", &["warm", "cool", "rainbow"], "warm"),
    ],
};

impl Effect for LensFlare {
    fn meta(&self) -> &EffectMeta {
        &FLARE_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = (img.width() as usize, img.height() as usize);
        let (wf, hf) = (w as f32, h as f32);
        let side = wf.min(hf);
        let src = Src::new(img);
        let (lx, ly) = if p.text("source") == "manual" {
            centre(p, wf, hf)
        } else {
            let l = blur1(&luma_of(&src), w, h, side * 0.015);
            let (i, _) = l
                .iter()
                .enumerate()
                .fold((0, f32::MIN), |b, (i, &v)| if v > b.1 { (i, v) } else { b });
            ((i % w) as f32 + 0.5, (i / w) as f32 + 0.5)
        };
        let inten = pct(p, "intensity") * 2.2;
        let rays = pct(p, "rays");
        let streak = pct(p, "streak");
        let halo = pct(p, "halo");
        let tint = p.text("tint");
        let seed = ctx.seed;
        let warm = match tint {
            "cool" => [0.6, 0.8, 1.0],
            _ => [1.0, 0.85, 0.6],
        };
        let ng = (pct(p, "ghosts") * 9.0).round() as u32;
        let (ax, ay) = (wf * 0.5 - lx, hf * 0.5 - ly);
        // Привиди: (x, y, радіус, колір, шестикутник?).
        let ghosts: Vec<(f32, f32, f32, [f32; 3], bool)> = (0..ng)
            .map(|i| {
                let t = 0.35 + 1.75 * rnd(i, 0, seed);
                let col = match tint {
                    "rainbow" => thin_film(rnd(i, 1, seed) * 2.0),
                    "cool" => [0.3 + 0.3 * rnd(i, 1, seed), 0.6, 1.0],
                    _ => [
                        1.0,
                        0.5 + 0.4 * rnd(i, 1, seed),
                        0.25 + 0.3 * rnd(i, 2, seed),
                    ],
                };
                (
                    lx + ax * 2.0 * t,
                    ly + ay * 2.0 * t,
                    side * (0.015 + 0.08 * rnd(i, 3, seed)),
                    col,
                    rnd(i, 4, seed) < 0.5,
                )
            })
            .collect();
        let hr = side * 0.32;
        render(img, |x, y| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let (dx, dy) = (px - lx, py - ly);
            let d = (dx * dx + dy * dy).sqrt();
            let mut add = [0.0f32; 3];
            let core = (-(d / (side * 0.035)).powi(2)).exp() + 0.35 * (-d / (side * 0.14)).exp();
            for j in 0..3 {
                add[j] += core * (0.6 + 0.4 * warm[j]);
            }
            if rays > 0.0 {
                let a = dy.atan2(dx);
                let n = value_noise((a / TAU + 0.5) * 90.0, 0.5, seed ^ 0x7A).powi(4);
                let star = (0.5 + 0.5 * (a * 6.0).cos()).powi(30) * 0.6;
                let r = (n + star) * (-d / (side * 0.4 * rays.max(0.05))).exp() * rays;
                for j in 0..3 {
                    add[j] += r * warm[j];
                }
            }
            if streak > 0.0 {
                let s = (-dy.abs() / (side * 0.004)).exp()
                    * (-dx.abs() / (side * 0.7 * streak.max(0.05))).exp()
                    * streak;
                add[0] += s * 0.45;
                add[1] += s * 0.65;
                add[2] += s;
            }
            if halo > 0.0 {
                let k = (-((d - hr) / (side * 0.018)).powi(2)).exp() * halo * 0.35;
                let rb = thin_film((d - hr) / (side * 0.04) + 0.3);
                for j in 0..3 {
                    add[j] += k * rb[j];
                }
            }
            for &(gx, gy, r, col, hex) in &ghosts {
                let (ex, ey) = (px - gx, py - gy);
                let dist = if hex {
                    let (ux, uy) = (ex.abs(), ey.abs());
                    (ux * 0.866 + uy * 0.5).max(uy)
                } else {
                    (ex * ex + ey * ey).sqrt()
                };
                if dist > r * 1.2 {
                    continue;
                }
                let fill = 1.0 - smoothstep(r * 0.85, r, dist);
                let rim = (1.0 - smoothstep(0.0, r * 0.12, (dist - r * 0.92).abs())) * 0.6;
                let a = fill * 0.16 + rim * 0.18;
                for j in 0..3 {
                    add[j] += col[j] * a;
                }
            }
            let ph = rgb3(src.at(x as i32, y as i32));
            screen(ph, add.map(|v| (v * inten).min(1.0)))
        })
    }
}

// ---------- Кріотріщини ----------

pub struct CryoCracks;

static CRYO_META: EffectMeta = EffectMeta {
    id: "cryo-cracks",
    name: "Cryo Cracks",
    category: Category::Matter,
    description: "Deep-frozen and shattered: a jagged multi-scale crack network with shifted plates, frost and a cold tint.",
    features: Features::NONE,
    controls: &[
        slider("cracks", "Cracks", 0.0, 100.0, 1.0, 50.0),
        slider("width", "Width", 0.0, 100.0, 1.0, 35.0),
        slider("detail", "Detail", 0.0, 100.0, 1.0, 50.0),
        slider("depth", "Depth", 0.0, 100.0, 1.0, 40.0),
        slider("frost", "Frost", 0.0, 100.0, 1.0, 45.0),
        slider("tint", "Cold Tint", 0.0, 100.0, 1.0, 55.0),
    ],
};

impl Effect for CryoCracks {
    fn meta(&self) -> &EffectMeta {
        &CRYO_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let side = img.width().min(img.height()) as f32;
        let src = Src::new(img);
        let dens = pct(p, "cracks");
        let base = side * (0.12 + 0.35 * (1.0 - dens));
        let wid = side * (0.0008 + 0.004 * pct(p, "width"));
        let detail = pct(p, "detail");
        let depth = pct(p, "depth");
        let frost = pct(p, "frost");
        let tint = pct(p, "tint");
        let seed = ctx.seed;
        render(img, |x, y| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            // Нерівний край: зсув координат шумом.
            let jx = (fbm(px / side * 18.0, py / side * 18.0, seed ^ 1, 3) - 0.5) * side * 0.02;
            let jy = (fbm(px / side * 18.0, py / side * 18.0, seed ^ 2, 3) - 0.5) * side * 0.02;
            let (qx, qy) = (px + jx, py + jy);
            let mut line = 0.0f32;
            let mut halo = 0.0f32;
            let mut plate = (0.0, 0.0);
            for lvl in 0..3 {
                let cell = base * 0.4f32.powi(lvl);
                let ((sx, sy), d1, d2) = voronoi(qx, qy, cell, seed ^ (lvl as u64 * 0x3C3));
                if lvl == 0 {
                    plate = (sx, sy);
                }
                let wgt = match lvl {
                    0 => 1.0,
                    1 => 0.75,
                    _ => detail * 0.8,
                };
                let e = d2 - d1;
                let lw = wid * (1.0 - 0.3 * lvl as f32);
                line = line.max((1.0 - smoothstep(0.0, lw, e)) * wgt);
                halo = halo.max((1.0 - smoothstep(lw, lw * 6.0, e)) * wgt);
            }
            let sh = side * 0.01 * depth;
            let ox = (hash2(plate.0.to_bits(), plate.1.to_bits(), seed) - 0.5) * sh;
            let oy = (hash2(plate.1.to_bits(), plate.0.to_bits(), seed ^ 9) - 0.5) * sh;
            let mut c = rgb3(src.sample(px + ox, py + oy));
            c = chill(c, tint);
            c = c.map(|v| v * (1.0 - halo * 0.25 * depth));
            c = mix3(c, [0.82, 0.93, 1.0], line);
            if frost > 0.0 {
                let n = fbm(px / side * 25.0, py / side * 25.0, seed ^ 0xF1, 4);
                let ridge = 1.0 - (n - 0.5).abs() * 2.0;
                let f = (smoothstep(0.75, 0.95, ridge) * 0.5 + halo * 0.6) * frost;
                c = mix3(c, [0.92, 0.97, 1.0], f.min(0.9));
            }
            c
        })
    }
}

// ---------- Бульбашкова плівка ----------

pub struct BubbleWrap;

static WRAP_META: EffectMeta = EffectMeta {
    id: "bubble-wrap",
    name: "Bubble Wrap",
    category: Category::Matter,
    description: "The picture under a sheet of bubble wrap: each air cell magnifies and shines; some are popped and wrinkled.",
    features: Features::NONE,
    controls: &[
        slider("size", "Bubble Size", 0.0, 100.0, 1.0, 40.0),
        slider("popped", "Popped", 0.0, 100.0, 1.0, 15.0),
        slider("magnify", "Magnify", 0.0, 100.0, 1.0, 40.0),
        slider("gloss", "Gloss", 0.0, 100.0, 1.0, 60.0),
        slider("film", "Film Tint", 0.0, 100.0, 1.0, 20.0),
    ],
};

impl Effect for BubbleWrap {
    fn meta(&self) -> &EffectMeta {
        &WRAP_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let side = img.width().min(img.height()) as f32;
        let src = Src::new(img);
        let a = side * (0.03 + 0.12 * pct(p, "size"));
        let popped = pct(p, "popped");
        let mag = pct(p, "magnify");
        let gloss = pct(p, "gloss");
        let film = pct(p, "film");
        let seed = ctx.seed;
        let r = a * 0.42;
        render(img, |x, y| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let (cx, cy, row, col) = hex_center(px, py, a);
            let (dx, dy) = (px - cx, py - cy);
            let d = (dx * dx + dy * dy).sqrt();
            let id = hash2(col as i32 as u32, row as i32 as u32, seed);
            let mut c;
            if d < r {
                let u = d / r;
                if id < popped {
                    // Лопнута: пласка, зі зморшками.
                    c = rgb3(src.at(x as i32, y as i32));
                    let n = value_noise(px / a * 4.0, py / a * 4.0, seed ^ id.to_bits() as u64);
                    let wr = 1.0 - smoothstep(0.0, 0.06, (n - 0.5).abs());
                    c = c.map(|v| v * 0.92 + wr * 0.3 * gloss);
                } else {
                    let z = (1.0 - u * u).max(0.0).sqrt();
                    let k = 1.0 - mag * 0.4 * z;
                    c = rgb3(src.sample(cx + dx * k, cy + dy * k));
                    let (hx, hy) = (dx + r * 0.35, dy + r * 0.4);
                    let spec = (-(hx * hx + hy * hy) / (r * 0.18).powi(2)).exp();
                    let rim = smoothstep(0.75, 1.0, u);
                    let lower = ((dx + dy) / (r * 1.414)).max(0.0);
                    c = c
                        .map(|v| v * (1.0 - rim * 0.3 * lower) + rim * 0.2 * (1.0 - lower) * gloss);
                    c = c.map(|v| v + spec * gloss * 0.9);
                }
            } else {
                c = rgb3(src.at(x as i32, y as i32));
                c = c.map(|v| v * 0.95 + 0.03);
            }
            mix3(c, c.map(|v| v * 0.92 + 0.06), film).map(|v| v + film * 0.02 * (1.0 - v))
        })
    }
}

// ---------- Плазмова дуга ----------

pub struct PlasmaArc;

static PLASMA_META: EffectMeta = EffectMeta {
    id: "plasma-arc",
    name: "Plasma Arc",
    category: Category::Matter,
    description: "Crackling electric arcs jump between bright spots of the picture, with branches and a coloured glow.",
    features: Features::NONE,
    controls: &[
        slider("arcs", "Arcs", 1.0, 12.0, 1.0, 4.0),
        dropdown("anchor", "Anchor", &["bright", "random"], "bright"),
        slider("branches", "Branches", 0.0, 100.0, 1.0, 40.0),
        slider("jitter", "Jitter", 0.0, 100.0, 1.0, 50.0),
        slider("thickness", "Thickness", 0.0, 100.0, 1.0, 30.0),
        slider("glow", "Glow", 0.0, 100.0, 1.0, 60.0),
        dropdown(
            "color",
            "Colour",
            &["violet", "blue", "white", "green"],
            "violet",
        ),
        slider("speed", "Speed", -5.0, 6.0, 1.0, 1.0),
    ],
};

/// Зламана лінія між точками: рекурсивне зміщення середин.
fn bolt(a: (f32, f32), b: (f32, f32), jit: f32, rng: &mut Rng, levels: u32) -> Vec<(f32, f32)> {
    let mut pts = vec![a, b];
    let mut amp = ((b.0 - a.0).hypot(b.1 - a.1)) * 0.22 * jit;
    for _ in 0..levels {
        let mut next = Vec::with_capacity(pts.len() * 2);
        for win in pts.windows(2) {
            let (p, q) = (win[0], win[1]);
            let (mx, my) = ((p.0 + q.0) * 0.5, (p.1 + q.1) * 0.5);
            let (dx, dy) = (q.0 - p.0, q.1 - p.1);
            let l = dx.hypot(dy).max(1e-3);
            let o = rng.r(-1.0, 1.0) * amp;
            next.push(p);
            next.push((mx - dy / l * o, my + dx / l * o));
        }
        next.push(*pts.last().expect("non-empty"));
        pts = next;
        amp *= 0.5;
    }
    pts
}

impl Effect for PlasmaArc {
    fn meta(&self) -> &EffectMeta {
        &PLASMA_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = (img.width() as usize, img.height() as usize);
        let (wf, hf) = (w as f32, h as f32);
        let side = wf.min(hf);
        let src = Src::new(img);
        let seed = ctx.seed;
        let n_arcs = p.num("arcs").clamp(1.0, 12.0) as usize;
        // Кандидати-кінці: найсвітліші точки грубої сітки (або випадкові).
        let step = (side * 0.04).max(2.0) as usize;
        let mut cands: Vec<(f32, f32, f32)> = Vec::new();
        for gy in (step / 2..h).step_by(step) {
            for gx in (step / 2..w).step_by(step) {
                let c = src.at(gx as i32, gy as i32);
                let v = luma(rgb3(c)) + hash2(gx as u32, gy as u32, seed) * 0.05;
                cands.push((gx as f32, gy as f32, v));
            }
        }
        if p.text("anchor") == "random" {
            for (i, c) in cands.iter_mut().enumerate() {
                c.2 = hash2(i as u32, 0, seed ^ 0xA2);
            }
        }
        cands.sort_by(|a, b| b.2.total_cmp(&a.2));
        cands.truncate((n_arcs * 3).max(4).min(cands.len()));
        // Кадр анімації: 24 різні візерунки на цикл, петля замикається.
        let tick = ((ctx.phase * speed_of(p)).rem_euclid(1.0) * 24.0).floor() as u64;
        let mut rng = Rng::new(seed ^ (tick + 1).wrapping_mul(0xD1B5));
        let jit = 0.2 + 0.8 * pct(p, "jitter");
        let branches = pct(p, "branches");
        let mut paths: Vec<(Vec<(f32, f32)>, f32)> = Vec::new();
        let nc = cands.len();
        for i in 0..n_arcs {
            if nc < 2 {
                break;
            }
            let a = cands[i % nc];
            let mut j = (i + 1 + (rng.f() * (nc - 1) as f32) as usize) % nc;
            if j == i % nc {
                j = (j + 1) % nc;
            }
            let b = cands[j];
            let pts = bolt((a.0, a.1), (b.0, b.1), jit, &mut rng, 7);
            // Відгалуження.
            let nb = (branches * 4.0 * rng.f()).round() as usize;
            for _ in 0..nb {
                let k = (rng.f() * (pts.len() - 1) as f32) as usize;
                let s = pts[k];
                let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                let ang = dy.atan2(dx) + rng.r(-1.1, 1.1);
                let len = dx.hypot(dy) * rng.r(0.15, 0.4);
                let e = (s.0 + ang.cos() * len, s.1 + ang.sin() * len);
                paths.push((bolt(s, e, jit, &mut rng, 5), 0.55));
            }
            paths.push((pts, 1.0));
        }
        let rad = side * 0.0012 * (0.4 + 2.5 * pct(p, "thickness")) + 0.5;
        let mut core = vec![0.0f32; w * h];
        for (pts, wgt) in &paths {
            let r = rad * wgt;
            for win in pts.windows(2) {
                let (a, b) = (win[0], win[1]);
                let x0 = (a.0.min(b.0) - r - 1.0).max(0.0) as usize;
                let x1 = ((a.0.max(b.0) + r + 1.0) as usize).min(w - 1);
                let y0 = (a.1.min(b.1) - r - 1.0).max(0.0) as usize;
                let y1 = ((a.1.max(b.1) + r + 1.0) as usize).min(h - 1);
                let (vx, vy) = (b.0 - a.0, b.1 - a.1);
                let ll = (vx * vx + vy * vy).max(1e-6);
                for y in y0..=y1 {
                    for x in x0..=x1 {
                        let (qx, qy) = (x as f32 + 0.5 - a.0, y as f32 + 0.5 - a.1);
                        let t = ((qx * vx + qy * vy) / ll).clamp(0.0, 1.0);
                        let d = (qx - vx * t).hypot(qy - vy * t);
                        let v = (1.0 - smoothstep(r * 0.4, r, d)) * wgt;
                        let o = &mut core[y * w + x];
                        *o = o.max(v);
                    }
                }
            }
        }
        let gk = pct(p, "glow");
        let near = blur1(&core, w, h, side * 0.004);
        let far = blur1(&core, w, h, side * (0.008 + 0.03 * gk));
        let col = match p.text("color") {
            "blue" => [0.3, 0.6, 1.0],
            "white" => [0.85, 0.9, 1.0],
            "green" => [0.35, 1.0, 0.5],
            _ => [0.7, 0.35, 1.0],
        };
        render(img, |x, y| {
            let i = y as usize * w + x as usize;
            let ph = rgb3(src.at(x as i32, y as i32));
            let g = (near[i] * 1.5 + far[i] * (2.0 + 6.0 * gk)).min(1.5);
            let base = ph.map(|v| v * (1.0 - 0.25 * gk));
            let lit = screen(base, col.map(|c| (c * g).min(1.0)));
            mix3(lit, [1.0, 1.0, 1.0], core[i].min(1.0))
        })
    }
}

// ---------- Феррорідина ----------

pub struct Ferrofluid;

static FERRO_META: EffectMeta = EffectMeta {
    id: "ferrofluid",
    name: "Ferrofluid",
    category: Category::Matter,
    description: "Dark areas turn into glossy black magnetic liquid that rises into a field of sharp spikes.",
    features: Features::NONE,
    controls: &[
        slider("threshold", "Threshold", 0.0, 100.0, 1.0, 45.0),
        slider("size", "Spike Size", 0.0, 100.0, 1.0, 35.0),
        slider("height", "Height", 0.0, 100.0, 1.0, 60.0),
        slider("gloss", "Gloss", 0.0, 100.0, 1.0, 60.0),
        dropdown(
            "background",
            "Background",
            &["photo", "paper", "dark"],
            "photo",
        ),
    ],
};

impl Effect for Ferrofluid {
    fn meta(&self) -> &EffectMeta {
        &FERRO_META
    }

    fn apply(&self, img: &Image, _ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = (img.width() as usize, img.height() as usize);
        let side = w.min(h) as f32;
        let src = Src::new(img);
        let l = blur1(&luma_of(&src), w, h, side * 0.006);
        let th = pct(p, "threshold");
        let mask: Vec<f32> = l
            .iter()
            .map(|&v| smoothstep(th - 0.08, th + 0.08, 1.0 - v))
            .collect();
        let soft = blur1(&mask, w, h, side * 0.006);
        let pool = blur1(&mask, w, h, side * 0.03);
        let a = side * (0.015 + 0.07 * pct(p, "size"));
        let hk = pct(p, "height");
        let hgt: Vec<f32> = (0..w * h)
            .into_par_iter()
            .map(|i| {
                let (px, py) = ((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
                let (cx, cy, _, _) = hex_center(px, py, a);
                let d = (px - cx).hypot(py - cy);
                let ci = (cy.clamp(0.0, h as f32 - 1.0) as usize) * w
                    + cx.clamp(0.0, w as f32 - 1.0) as usize;
                let f = smoothstep(0.35, 0.85, pool[ci]);
                let cone = (1.0 - d / (a * 0.58)).max(0.0).powf(1.4);
                soft[i] * 0.3 + cone * f * hk * 1.2
            })
            .collect();
        let g = gradient(&hgt, w, h);
        let gloss = pct(p, "gloss");
        let bg = p.text("background");
        let sc = a * 0.6;
        render(img, |x, y| {
            let i = y as usize * w + x as usize;
            let ph = rgb3(src.at(x as i32, y as i32));
            let back = match bg {
                "paper" => [0.94, 0.92, 0.88],
                "dark" => [0.12, 0.12, 0.14],
                _ => ph,
            };
            let alpha = smoothstep(0.35, 0.55, soft[i]);
            if alpha <= 0.0 {
                return back;
            }
            let (gx, gy) = g[i];
            let (nx, ny, nz) = (-gx * sc, -gy * sc, 1.0f32);
            let nl = (nx * nx + ny * ny + nz * nz).sqrt();
            let (nx, ny, nz) = (nx / nl, ny / nl, nz / nl);
            // Світло зліва згори; півкутовий вектор до глядача.
            let (lx, ly, lz) = (-0.45f32, -0.6f32, 0.66f32);
            let diff = (nx * lx + ny * ly + nz * lz).max(0.0);
            let (hx, hy, hz) = (lx, ly, lz + 1.0);
            let hl = (hx * hx + hy * hy + hz * hz).sqrt();
            let spec = ((nx * hx + ny * hy + nz * hz) / hl).max(0.0).powf(40.0) * gloss * 1.4;
            let rim = (1.0 - nz).powi(2) * 0.25;
            let v = 0.02 + diff * 0.06 + rim * gloss + spec;
            let fluid = [v * 0.95, v * 0.97, v + 0.01];
            mix3(back, fluid.map(|c| c.min(1.0)), alpha)
        })
    }
}

// ---------- Поділ клітин ----------

pub struct CellDivision;

static CELL_META: EffectMeta = EffectMeta {
    id: "cell-division",
    name: "Cell Division",
    category: Category::Matter,
    description: "A stained tissue slide: wobbling cells with membranes and nuclei, some of them splitting in two.",
    features: Features::NONE,
    controls: &[
        slider("size", "Cell Size", 0.0, 100.0, 1.0, 40.0),
        slider("membrane", "Membrane", 0.0, 100.0, 1.0, 50.0),
        slider("nuclei", "Nuclei", 0.0, 100.0, 1.0, 55.0),
        slider("dividing", "Dividing", 0.0, 100.0, 1.0, 30.0),
        dropdown(
            "stain",
            "Stain",
            &["tissue", "fluorescent", "phase"],
            "tissue",
        ),
        slider("photo", "Photo", 0.0, 100.0, 1.0, 40.0),
        slider("speed", "Speed", -5.0, 6.0, 1.0, 1.0),
    ],
};

/// Найближча й друга клітини з рухомими центрами: (центр, id, d1, d2).
fn cells(px: f32, py: f32, cell: f32, seed: u64, ph: f32) -> ((f32, f32), (u32, u32), f32, f32) {
    let (gx, gy) = ((px / cell).floor() as i64, (py / cell).floor() as i64);
    let mut best = ((0.0, 0.0), (0, 0), f32::MAX);
    let mut second = f32::MAX;
    for dy in -1..=1 {
        for dx in -1..=1 {
            let (cx, cy) = (gx + dx, gy + dy);
            let (hx, hy) = (cx as u32, cy as u32);
            let wob = TAU * (ph + hash2(hx, hy, seed ^ 0x33));
            let sx =
                (cx as f32 + 0.5 + 0.75 * (hash2(hx, hy, seed) - 0.5) + 0.06 * wob.cos()) * cell;
            let sy =
                (cy as f32 + 0.5 + 0.75 * (hash2(hx, hy, seed ^ 0x77) - 0.5) + 0.06 * wob.sin())
                    * cell;
            let d = (px - sx).hypot(py - sy);
            if d < best.2 {
                second = best.2;
                best = ((sx, sy), (hx, hy), d);
            } else if d < second {
                second = d;
            }
        }
    }
    (best.0, best.1, best.2, second)
}

impl Effect for CellDivision {
    fn meta(&self) -> &EffectMeta {
        &CELL_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let side = img.width().min(img.height()) as f32;
        let src = Src::new(img);
        let cell = side * (0.04 + 0.16 * pct(p, "size"));
        let mem = pct(p, "membrane");
        let nuc = pct(p, "nuclei");
        let dividing = pct(p, "dividing");
        let photo = pct(p, "photo");
        let stain = p.text("stain");
        let ph = ctx.phase * speed_of(p);
        let seed = ctx.seed;
        let (bg, cyto, nucl, memc) = match stain {
            "fluorescent" => (
                [0.0, 0.0, 0.01],
                [0.05, 0.35, 0.1],
                [0.25, 0.45, 1.0],
                [0.35, 1.0, 0.45],
            ),
            "phase" => (
                [0.55, 0.55, 0.55],
                [0.5, 0.5, 0.52],
                [0.2, 0.2, 0.22],
                [0.95, 0.95, 0.95],
            ),
            _ => (
                [0.97, 0.88, 0.92],
                [0.93, 0.62, 0.76],
                [0.33, 0.18, 0.52],
                [0.72, 0.36, 0.55],
            ),
        };
        render(img, |x, y| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let ((sx, sy), (hx, hy), d1, d2) = cells(px, py, cell, seed, ph);
            let photo_c = rgb3(src.at(x as i32, y as i32));
            let pl = luma(photo_c);
            let edge = d2 - d1;
            let id = hash2(hx, hy, seed ^ 0xCE);
            let mut c = mix3(cyto, cyto.map(|v| v * (0.4 + pl * 1.2)), photo);
            if photo > 0.0 && stain != "phase" {
                c = mix3(c, mix3(c, photo_c, 0.5), photo * 0.4);
            }
            // Між клітинами — фон.
            let gap = 1.0 - smoothstep(0.0, cell * 0.04, edge);
            c = mix3(c, bg, gap * 0.6);
            let mw = cell * (0.01 + 0.04 * mem);
            let mline =
                (1.0 - smoothstep(mw * 0.5, mw * 1.5, edge - cell * 0.03)).min(1.0) * (1.0 - gap);
            c = mix3(c, memc, mline * (0.3 + 0.6 * mem));
            // Ядро або два ядра під час поділу.
            let (dx, dy) = (px - sx, py - sy);
            let rn = cell * (0.08 + 0.14 * nuc);
            let wob =
                1.0 + 0.18 * (value_noise(dx / rn * 1.5 + id * 9.0, dy / rn * 1.5, seed) - 0.5);
            let mut nd = (dx * dx + dy * dy).sqrt() / (rn * wob);
            if id < dividing {
                let ax = TAU * hash2(hx, hy, seed ^ 0xA1);
                let (ux, uy) = (ax.cos(), ax.sin());
                let prog = 0.5 + 0.5 * (TAU * (ph + id * 3.0)).sin();
                let sep = rn * (0.2 + 1.3 * prog);
                let along = dx * ux + dy * uy;
                let n1 = ((dx - ux * sep).powi(2) + (dy - uy * sep).powi(2)).sqrt();
                let n2 = ((dx + ux * sep).powi(2) + (dy + uy * sep).powi(2)).sqrt();
                nd = n1.min(n2) / (rn * 0.8 * wob);
                // Борозна поділу.
                let furrow = (1.0 - smoothstep(0.0, mw * 1.5 + 0.5, along.abs()))
                    * smoothstep(0.4, 1.0, prog);
                c = mix3(c, memc, furrow * 0.8);
            }
            let inside = 1.0 - smoothstep(0.85, 1.0, nd);
            if inside > 0.0 {
                let chrom = 0.8 + 0.4 * value_noise(px / rn * 3.0, py / rn * 3.0, seed ^ 0xC4);
                let ncol = nucl.map(|v| (v * chrom).min(1.0));
                c = mix3(c, ncol, inside * (0.5 + 0.5 * nuc));
            }
            if stain == "phase" {
                // Світлий ореол навколо клітин.
                let halo = (1.0 - smoothstep(0.0, cell * 0.08, edge)) * 0.3;
                c = c.map(|v| v + halo);
            }
            c
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::{Category, EffectCtx, registry};
    use gc_core::Image;
    use gc_core::params::defaults;

    #[test]
    fn matter_effects_change_the_picture_and_moving_ones_loop() {
        let img = Image::from_fn(80, 60, |x, y| {
            image::Rgba([(x * 3) as u8, (y * 4) as u8, ((x * y) % 255) as u8, 255])
        });
        let pal = gc_palette::find_builtin("Green Phosphor").unwrap().clone();
        let ctx = |phase| EffectCtx {
            palette: &pal,
            seed: 6,
            phase,
            accel: None,
        };
        let all: Vec<_> = registry::all()
            .iter()
            .filter(|e| e.meta().category == Category::Matter)
            .collect();
        assert_eq!(all.len(), 19);
        for e in all {
            let m = e.meta();
            let p = defaults(m.controls);
            let a = e.apply(&img, &ctx(0.0), &p);
            assert_eq!(a.dimensions(), img.dimensions(), "{}", m.id);
            assert_ne!(a.as_raw(), img.as_raw(), "{} changes the picture", m.id);
            if m.animated() {
                let b = e.apply(&img, &ctx(0.3), &p);
                assert_ne!(a.as_raw(), b.as_raw(), "{} moves", m.id);
                let c = e.apply(&img, &ctx(1.0), &p);
                let off = a
                    .as_raw()
                    .iter()
                    .zip(c.as_raw())
                    .filter(|(x, y)| x.abs_diff(**y) > 8)
                    .count();
                assert!(off * 100 < a.as_raw().len(), "{} loops ({off} off)", m.id);
            }
        }
    }

    #[test]
    fn pixel_sort_keeps_the_same_pixels() {
        let img = Image::from_fn(40, 30, |x, y| {
            image::Rgba([(x * 6) as u8, (y * 8) as u8, ((x + y) * 3) as u8, 255])
        });
        let pal = gc_palette::find_builtin("Green Phosphor").unwrap().clone();
        let ctx = EffectCtx {
            palette: &pal,
            seed: 1,
            phase: 0.0,
            accel: None,
        };
        let e = registry::get("pixel-sort").unwrap();
        let out = e.apply(&img, &ctx, &defaults(e.meta().controls));
        let key = |i: &Image| {
            let mut v: Vec<[u8; 4]> = i.pixels().map(|p| p.0).collect();
            v.sort();
            v
        };
        assert_eq!(key(&out), key(&img));
    }
}
