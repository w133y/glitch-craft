//! Орнаменти y2k / готика: генератор закарлючок за напрямною формою.
//!
//! Напрямна (крила, німб, корона, роги, рамка, кути, форма з бібліотеки, текст,
//! яскравість фото або власний ескіз із файлу) стає маскою. Штрихи ростуть усередині
//! неї або вздовж контуру, кермуючись градієнтом розмитої маски; стиль задає профіль
//! штриха (трайбл, шипи, колючий дріт, сигіл, готичний розчерк, блискітки).
//! Рух — лише відблиск/пульс/мерехтіння: сама форма від фази не залежить.
use super::led::blur_grid;
use super::shapes::shape_sd;
use super::{Src, TAU, luma, mix3, ramp, ramp_colors, render, rgb, smoothstep};
use crate::effect::{Category, Effect, EffectCtx, EffectMeta, Features};
use crate::text::{builtin_mono, glyph_cell};
use gc_core::params::{dropdown, file, slider, text, toggle};
use gc_core::{FileKind, Image, ParamMap};
use std::f32::consts::PI;
use std::sync::{Mutex, OnceLock};

const GUIDES: &[&str] = &[
    "wings", "sides", "frame", "corners", "center", "halo", "crown", "horns", "shape", "text",
    "image", "file",
];
const GUIDE_SHAPES: &[&str] = &[
    "circle", "ring", "square", "rounded", "diamond", "triangle", "hexagon", "star", "sparkle",
    "heart", "plus", "cross", "moon", "drop", "flower", "arrow", "bat", "pumpkin", "ghost",
    "skull", "cat", "smiley",
];
const STYLES: &[&str] = &[
    "tribal", "thorns", "barbed", "sigil", "flourish", "sparkles", "mixed",
];

pub struct Ornaments;

static META: EffectMeta = EffectMeta {
    id: "ornaments",
    name: "Ornaments",
    category: Category::Motion,
    description: "Y2K and gothic ornaments grown along a guide shape: tribal spikes, thorns, barbed wire, sigils, flourishes and sparkles in chrome, neon or ink.",
    features: Features {
        palette: true,
        depth: false,
        dpi: false,
        lum: false,
    },
    controls: &[
        dropdown("guide", "Guide Shape", GUIDES, "wings"),
        dropdown("guideShape", "Shape", GUIDE_SHAPES, "heart"),
        text("guideText", "Text", "Y2K", 16, false),
        file("guideFile", "Sketch", FileKind::Image),
        slider("threshold", "Threshold", 0.0, 100.0, 1.0, 50.0),
        toggle("invert", "Invert", false),
        slider("guideSize", "Guide Size", 20.0, 200.0, 1.0, 100.0),
        slider("guideX", "Guide X", -100.0, 100.0, 1.0, 0.0),
        slider("guideY", "Guide Y", -100.0, 100.0, 1.0, 0.0),
        dropdown("follow", "Follow", &["both", "fill", "outline"], "both"),
        dropdown("style", "Style", STYLES, "tribal"),
        dropdown(
            "symmetry",
            "Symmetry",
            &["mirror", "none", "quad", "radial"],
            "mirror",
        ),
        slider("amount", "Amount", 1.0, 100.0, 1.0, 40.0),
        slider("length", "Stroke Length", 5.0, 100.0, 1.0, 45.0),
        slider("thickness", "Thickness", 1.0, 100.0, 1.0, 35.0),
        slider("curl", "Curl", 0.0, 100.0, 1.0, 50.0),
        slider("spikes", "Spikes", 0.0, 100.0, 1.0, 50.0),
        slider("variant", "Variant", 0.0, 99.0, 1.0, 0.0),
        dropdown(
            "finish",
            "Finish",
            &["chrome", "solid", "neon", "outline"],
            "chrome",
        ),
        dropdown(
            "color",
            "Color",
            &["white", "palette", "image", "black"],
            "white",
        ),
        slider("glow", "Glow", 0.0, 100.0, 1.0, 40.0),
        dropdown(
            "animation",
            "Animation",
            &["shine", "pulse", "twinkle", "none"],
            "shine",
        ),
        slider("speed", "Speed", 1.0, 6.0, 1.0, 1.0),
        dropdown(
            "background",
            "Background",
            &["photo", "dimmed", "black", "white"],
            "photo",
        ),
    ],
};

/// Які налаштування показувати для обраної напрямної.
pub fn ornament_control_shown(control: &str, p: &ParamMap) -> bool {
    let g = p.text("guide");
    match control {
        "guideShape" => g == "shape",
        "guideText" => g == "text",
        "guideFile" => g == "file",
        "threshold" | "invert" => g == "image" || g == "file",
        "guideX" | "guideY" => !matches!(g, "sides" | "frame" | "corners" | "image" | "file"),
        "speed" => p.text("animation") != "none",
        _ => true,
    }
}

// ---------- Випадковість ----------

struct Rng(u64);

impl Rng {
    fn f(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
    fn r(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.f()
    }
    fn sign(&mut self) -> f32 {
        if self.f() < 0.5 { -1.0 } else { 1.0 }
    }
}

// ---------- Напрямна ----------

/// Маска напрямної на сітці зі зменшеною роздільністю і її розмита версія.
struct Guide {
    gw: usize,
    gh: usize,
    g: f32,
    m: Vec<f32>,
    s: Vec<f32>,
}

impl Guide {
    #[inline]
    fn at(v: &[f32], gw: usize, gh: usize, x: f32, y: f32) -> f32 {
        let (x, y) = (x - 0.5, y - 0.5);
        if x < -1.0 || y < -1.0 || x > gw as f32 || y > gh as f32 {
            return 0.0;
        }
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let px = |xx: i64, yy: i64| {
            if xx < 0 || yy < 0 || xx >= gw as i64 || yy >= gh as i64 {
                0.0
            } else {
                v[yy as usize * gw + xx as usize]
            }
        };
        let (x0, y0) = (x0 as i64, y0 as i64);
        let a = px(x0, y0) + (px(x0 + 1, y0) - px(x0, y0)) * fx;
        let b = px(x0, y0 + 1) + (px(x0 + 1, y0 + 1) - px(x0, y0 + 1)) * fx;
        a + (b - a) * fy
    }
    /// Маска в пікселях кадру.
    fn m(&self, x: f32, y: f32) -> f32 {
        Self::at(&self.m, self.gw, self.gh, x * self.g, y * self.g)
    }
    fn s(&self, x: f32, y: f32) -> f32 {
        Self::at(&self.s, self.gw, self.gh, x * self.g, y * self.g)
    }
    /// Нормалізований градієнт розмитої маски (вказує всередину форми).
    fn grad(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        let e = 1.0 / self.g;
        let gx = self.s(x + e, y) - self.s(x - e, y);
        let gy = self.s(x, y + e) - self.s(x, y - e);
        let l = (gx * gx + gy * gy).sqrt();
        (l > 1e-4).then(|| (gx / l, gy / l))
    }
}

/// Відстань-функції напрямних у координатах (u праворуч, v вгору), одиниця — радіус.
fn guide_sd(kind: &str, shape: &str, u: f32, v: f32) -> f32 {
    match kind {
        "center" => (u * u + v * v).sqrt() - 0.85,
        "halo" => {
            let e = ((u / 0.85).powi(2) + (v / 0.32).powi(2)).sqrt();
            (e - 1.0).abs() * 0.32 - 0.07
        }
        "crown" => {
            let tri = ((u * 1.8 + 0.5).fract() - 0.5).abs() * 2.0;
            let top = -0.05 + 0.5 * (1.0 - tri);
            (u.abs() - 0.9).max((-0.35 - v).max(v - top))
        }
        "horns" => {
            let a = u.abs();
            let mut d = f32::MAX;
            for i in 0..=40 {
                let t = i as f32 / 40.0;
                let (px, py) = (
                    0.18 + 0.75 * t + 0.1 * t * t,
                    -0.2 + 0.55 * t + 0.45 * t * t,
                );
                let r = 0.17 * (1.0 - t).powf(0.8);
                d = d.min(((a - px).powi(2) + (v - py).powi(2)).sqrt() - r);
            }
            d
        }
        "wings" => {
            let (dx, dy) = (u.abs() - 0.1, v - 0.05);
            let r = (dx * dx + dy * dy).sqrt();
            let th = dy.atan2(dx);
            let (lo, hi) = (-0.7, 1.35);
            let reach =
                0.55 + 0.42 * smoothstep(lo, 1.1, th) - 0.14 * ((th - lo) * 6.0).sin().abs();
            if th < lo || th > hi {
                let off = (lo - th).max(th - hi).min(1.5);
                r * off.sin()
            } else {
                r - reach
            }
        }
        _ => shape_sd(shape, u, v),
    }
}

/// Кеш ескізів напрямної з файлу.
type SketchCache = Vec<((String, usize, usize), Option<Vec<f32>>)>;

fn load_sketch(path: &str, gw: usize, gh: usize) -> Option<Vec<f32>> {
    if path.is_empty() {
        return None;
    }
    static CACHE: OnceLock<Mutex<SketchCache>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    let mut c = cache.lock().unwrap_or_else(|e| e.into_inner());
    let key = (path.to_string(), gw, gh);
    if let Some((_, v)) = c.iter().find(|(k, _)| *k == key) {
        return v.clone();
    }
    let v = image::open(path).ok().map(|img| {
        let img = image::imageops::resize(
            &img.to_rgba8(),
            gw as u32,
            gh as u32,
            image::imageops::FilterType::Triangle,
        );
        let has_alpha = img.pixels().any(|p| p[3] < 250);
        let l: Vec<f32> = img
            .pixels()
            .map(|p| luma([p[0] as f32, p[1] as f32, p[2] as f32]) / 255.0)
            .collect();
        if has_alpha {
            img.pixels().map(|p| p[3] as f32 / 255.0).collect()
        } else {
            // Світлий папір — форма темна; темне тло — форма світла.
            let mean = l.iter().sum::<f32>() / l.len().max(1) as f32;
            if mean > 0.5 {
                l.iter().map(|v| 1.0 - v).collect()
            } else {
                l
            }
        }
    });
    if c.len() > 8 {
        c.remove(0);
    }
    c.push((key, v.clone()));
    v
}

/// Текст напрямної: моноширинні гліфи, вписані в ширину кадру.
fn text_mask(t: &str, gw: usize, gh: usize, cx: f32, cy: f32, size: f32) -> Vec<f32> {
    let chars: Vec<char> = t.chars().filter(|c| !c.is_control()).collect();
    let mut out = vec![0.0; gw * gh];
    if chars.is_empty() {
        return out;
    }
    let cell = 96u32;
    let glyphs: Vec<_> = chars
        .iter()
        .map(|&c| glyph_cell(builtin_mono(), c, cell * 6 / 10, cell))
        .collect();
    let (tw, th) = ((cell * 6 / 10) as f32 * chars.len() as f32, cell as f32);
    let k = (gw as f32 * 0.9 * size / tw).min(gh as f32 * 0.8 * size / th);
    let (ox, oy) = (cx - tw * k / 2.0, cy - th * k / 2.0);
    for (y, row) in out.chunks_mut(gw).enumerate() {
        for (x, o) in row.iter_mut().enumerate() {
            let (lx, ly) = ((x as f32 + 0.5 - ox) / k, (y as f32 + 0.5 - oy) / k);
            if lx < 0.0 || ly < 0.0 || lx >= tw || ly >= th {
                continue;
            }
            let i = (lx / (cell * 6 / 10) as f32) as usize;
            let bm = &glyphs[i.min(glyphs.len() - 1)];
            *o = bm.sample(lx - i as f32 * (cell * 6 / 10) as f32, ly);
        }
    }
    out
}

/// Центр симетрії й маска напрямної.
fn build_guide(p: &ParamMap, src: &Src, w: f32, h: f32) -> (Guide, (f32, f32)) {
    let g = (360.0 / w.max(h)).min(1.0);
    let (gw, gh) = (
        ((w * g).round() as usize).max(2),
        ((h * g).round() as usize).max(2),
    );
    let kind = p.text("guide");
    let size = (p.num("guideSize") / 100.0) as f32;
    let free = !matches!(kind, "sides" | "frame" | "corners" | "image" | "file");
    let (cx, cy) = if free {
        (
            w * 0.5 * (1.0 + (p.num("guideX") / 100.0) as f32),
            h * 0.5 * (1.0 - (p.num("guideY") / 100.0) as f32),
        )
    } else {
        (w * 0.5, h * 0.5)
    };
    let side = w.min(h);
    let rad = side * 0.5 * size;
    let thr = (p.num("threshold") / 100.0) as f32;
    let inv = p.flag("invert");
    let m: Vec<f32> = match kind {
        "text" => text_mask(p.text("guideText"), gw, gh, cx * g, cy * g, size),
        "image" => (0..gw * gh)
            .map(|i| {
                let (x, y) = ((i % gw) as f32 + 0.5, (i / gw) as f32 + 0.5);
                let l = luma(rgb(src.sample(x / g, y / g)));
                let l = if inv { 1.0 - l } else { l };
                smoothstep(thr - 0.04, thr + 0.04, l)
            })
            .collect(),
        "file" => load_sketch(p.text("guideFile"), gw, gh)
            .map(|v| {
                v.into_iter()
                    .map(|l| {
                        let l = if inv { 1.0 - l } else { l };
                        smoothstep(thr - 0.04, thr + 0.04, l)
                    })
                    .collect()
            })
            .unwrap_or_else(|| vec![0.0; gw * gh]),
        _ => {
            let shape = p.text("guideShape");
            (0..gw * gh)
                .map(|i| {
                    let (x, y) = (((i % gw) as f32 + 0.5) / g, ((i / gw) as f32 + 0.5) / g);
                    let sd = match kind {
                        "sides" => (x.min(w - x) / side - 0.22 * size) / 0.5,
                        "frame" => (x.min(w - x).min(y).min(h - y) / side - 0.1 * size) / 0.5,
                        "corners" => {
                            let d = (x.min(w - x).powi(2) + y.min(h - y).powi(2)).sqrt();
                            (d / side - 0.33 * size) / 0.5
                        }
                        _ => guide_sd(kind, shape, (x - cx) / rad, (cy - y) / rad),
                    };
                    smoothstep(0.012, -0.012, sd)
                })
                .collect()
        }
    };
    let r = (gw.max(gh) / 70).max(2) as u32;
    let s = crate::util::box_blur(
        &crate::util::box_blur(&m, gw as u32, gh as u32, r),
        gw as u32,
        gh as u32,
        r,
    );
    (Guide { gw, gh, g, m, s }, (cx, cy))
}

// ---------- Генерація ----------

/// Точка штриха: координати й півтовщина.
#[derive(Clone, Copy)]
struct Pt {
    x: f32,
    y: f32,
    r: f32,
}

enum El {
    Stroke(Vec<Pt>),
    Star {
        x: f32,
        y: f32,
        r: f32,
        rot: f32,
        tw: f32,
    },
    Ring {
        x: f32,
        y: f32,
        rx: f32,
        ry: f32,
        rot: f32,
        w: f32,
    },
    Dot {
        x: f32,
        y: f32,
        r: f32,
    },
}

struct Gen<'a> {
    guide: &'a Guide,
    rng: Rng,
    w: f32,
    h: f32,
    len: f32,
    thick: f32,
    curl: f32,
    spikes: f32,
    outline: bool,
    els: Vec<El>,
}

impl Gen<'_> {
    /// Шлях: точки й напрям. `steer` — триматися форми (усередині або вздовж контуру).
    fn walk(
        &mut self,
        x: f32,
        y: f32,
        heading: f32,
        len: f32,
        steer: bool,
    ) -> Vec<(f32, f32, f32)> {
        let step = (self.thick * 0.5).max(1.5).min((len / 4.0).max(0.5));
        let n = (len / step).ceil() as usize;
        let kmax = (0.4 + 5.5 * self.curl) / len.max(1.0);
        let (mut x, mut y, mut hd, mut k) = (x, y, heading, self.rng.r(-kmax, kmax));
        let mut side = 0.0;
        let mut out = Vec::with_capacity(n + 1);
        out.push((x, y, hd));
        for i in 0..n {
            k = (k + self.rng.r(-1.0, 1.0) * kmax * 0.35).clamp(-kmax, kmax);
            hd += k * step;
            if steer && let Some((gx, gy)) = self.guide.grad(x, y) {
                let s = self.guide.s(x, y);
                let target = if self.outline {
                    if side == 0.0 {
                        side = if hd.cos() * -gy + hd.sin() * gx >= 0.0 {
                            1.0
                        } else {
                            -1.0
                        };
                    }
                    let (tx, ty) = (-gy * side, gx * side);
                    let e = (0.5 - s) * 3.0;
                    Some((tx + gx * e, ty + gy * e))
                } else if s < 0.65 {
                    let e = (0.65 - s) * 5.0;
                    Some((hd.cos() + gx * e, hd.sin() + gy * e))
                } else {
                    None
                };
                if let Some((tx, ty)) = target {
                    let ta = ty.atan2(tx);
                    let mut d = ta - hd;
                    d = (d + PI).rem_euclid(TAU) - PI;
                    hd += d * 0.3;
                }
            }
            x += hd.cos() * step;
            y += hd.sin() * step;
            out.push((x, y, hd));
            let margin = len * 0.3;
            if x < -margin || y < -margin || x > self.w + margin || y > self.h + margin {
                break;
            }
            if steer && !self.outline && i > 3 && self.guide.m(x, y) < 0.1 {
                break;
            }
        }
        out
    }

    /// Звужений штрих: профіль товщини `prof(t)` (0…1).
    fn taper(path: &[(f32, f32, f32)], w: f32, prof: impl Fn(f32, f32) -> f32) -> Vec<Pt> {
        let n = (path.len().max(2) - 1) as f32;
        path.iter()
            .enumerate()
            .map(|(i, &(x, y, hd))| Pt {
                x,
                y,
                r: w * prof(i as f32 / n, hd),
            })
            .collect()
    }

    /// Шип/гілка від точки шляху, напрям — `hd`.
    fn spike(&mut self, x: f32, y: f32, hd: f32, len: f32, w: f32) {
        let curl = self.curl;
        self.curl = (curl * 1.6).min(1.0);
        let path = self.walk(x, y, hd, len, false);
        self.curl = curl;
        self.els.push(El::Stroke(Self::taper(&path, w, |t, _| {
            (1.0 - t).powf(1.1)
        })));
    }

    fn outward(&self, x: f32, y: f32, hd: f32, side: f32) -> f32 {
        match (self.outline, self.guide.grad(x, y)) {
            (true, Some((gx, gy))) => (-gy).atan2(-gx),
            _ => hd + side * 0.75,
        }
    }

    fn stroke(&mut self, style: &str, x: f32, y: f32, hd: f32) {
        let len = self.len * self.rng.r(0.6, 1.3);
        let w = self.thick * self.rng.r(0.7, 1.25);
        match style {
            "tribal" => {
                let path = self.walk(x, y, hd, len, true);
                let pts = Self::taper(&path, w, |t, _| {
                    (PI * t).sin().powf(0.55) * (1.0 - t).powf(0.35) + 0.04
                });
                let n = pts.len();
                self.els.push(El::Stroke(pts));
                let branches = (self.spikes * 4.0).round() as usize;
                for _ in 0..branches {
                    if n < 6 {
                        break;
                    }
                    let i = (self.rng.r(0.2, 0.75) * n as f32) as usize;
                    let (bx, by, bh) = path[i.min(path.len() - 1)];
                    let side = self.rng.sign();
                    let dir = self.outward(bx, by, bh, side);
                    let t = i as f32 / n as f32;
                    let bw = w * (PI * t).sin().powf(0.55) * 0.8;
                    let sl = len * self.rng.r(0.25, 0.5);
                    self.spike(bx, by, dir, sl, bw);
                }
            }
            "thorns" => {
                let path = self.walk(x, y, hd, len, true);
                let pts = Self::taper(&path, w * 0.32, |t, _| 0.35 + 0.65 * (1.0 - t));
                self.els.push(El::Stroke(pts));
                let every = ((w * 2.5) / (self.thick * 0.5).max(1.5)).max(2.0) as usize;
                let mut side = 1.0;
                for i in (every..path.len().saturating_sub(2)).step_by(every) {
                    if self.rng.f() > 0.35 + 0.65 * self.spikes {
                        continue;
                    }
                    let (tx, ty, th) = path[i];
                    let t = i as f32 / path.len() as f32;
                    let a = th + side * self.rng.r(0.7, 1.2) + PI * 0.15 * -side;
                    let tl = w * self.rng.r(1.6, 3.0) * (1.0 - t * 0.6);
                    let base = w * 0.42 * (1.0 - t * 0.6);
                    self.els.push(El::Stroke(vec![
                        Pt {
                            x: tx,
                            y: ty,
                            r: base,
                        },
                        Pt {
                            x: tx + a.cos() * tl * 0.5,
                            y: ty + a.sin() * tl * 0.5,
                            r: base * 0.45,
                        },
                        Pt {
                            x: tx + a.cos() * tl,
                            y: ty + a.sin() * tl,
                            r: 0.3,
                        },
                    ]));
                    side = -side;
                }
                if self.rng.f() < self.curl {
                    let &(ex, ey, eh) = path.last().expect("path");
                    let curl = self.curl;
                    self.curl = 1.0;
                    let tip = self.walk(ex, ey, eh, len * 0.35, false);
                    self.curl = curl;
                    self.els
                        .push(El::Stroke(Self::taper(&tip, w * 0.32, |t, _| {
                            0.35 * (1.0 - t) + 0.05
                        })));
                }
            }
            "barbed" => {
                let path = self.walk(x, y, hd, len * 1.3, true);
                let period = w * 1.6;
                let mut acc = 0.0;
                let mut strands = [Vec::new(), Vec::new()];
                let mut last = (path[0].0, path[0].1);
                let mut next_barb = period * 2.0;
                for &(px, py, ph) in &path {
                    acc += ((px - last.0).powi(2) + (py - last.1).powi(2)).sqrt();
                    last = (px, py);
                    let (nx, ny) = (-ph.sin(), ph.cos());
                    for (k, s) in strands.iter_mut().enumerate() {
                        let o = (acc / period * TAU + k as f32 * PI).sin() * w * 0.32;
                        s.push(Pt {
                            x: px + nx * o,
                            y: py + ny * o,
                            r: w * 0.16,
                        });
                    }
                    if acc > next_barb {
                        next_barb += period * self.rng.r(2.5, 4.0);
                        for a in [ph + 0.8, ph - 0.8] {
                            let l = w * 1.1;
                            self.els.push(El::Stroke(vec![
                                Pt {
                                    x: px - a.cos() * l,
                                    y: py - a.sin() * l,
                                    r: 0.4,
                                },
                                Pt {
                                    x: px,
                                    y: py,
                                    r: w * 0.17,
                                },
                                Pt {
                                    x: px + a.cos() * l,
                                    y: py + a.sin() * l,
                                    r: 0.4,
                                },
                            ]));
                        }
                    }
                }
                for s in strands {
                    self.els.push(El::Stroke(s));
                }
            }
            "sigil" => {
                let path = self.walk(x, y, hd, len, true);
                let pts = Self::taper(&path, w * 0.32, |t, _| (PI * t).sin().powf(0.45) + 0.05);
                self.els.push(El::Stroke(pts));
                let n = path.len();
                for _ in 0..(self.spikes * 3.0).round() as usize {
                    let i = (self.rng.r(0.15, 0.85) * n as f32) as usize;
                    let (bx, by, bh) = path[i.min(n - 1)];
                    let a = bh + self.rng.sign() * self.rng.r(0.5, 1.4);
                    let l = len * self.rng.r(0.12, 0.3);
                    self.els.push(El::Stroke(vec![
                        Pt {
                            x: bx,
                            y: by,
                            r: w * 0.22,
                        },
                        Pt {
                            x: bx + a.cos() * l,
                            y: by + a.sin() * l,
                            r: 0.3,
                        },
                    ]));
                }
                let &(ex, ey, _) = path.last().expect("path");
                match (self.rng.f() * 3.0) as u32 {
                    0 => self.els.push(El::Dot {
                        x: ex,
                        y: ey,
                        r: w * 0.55,
                    }),
                    1 => self.els.push(El::Ring {
                        x: ex,
                        y: ey,
                        rx: w * 1.3,
                        ry: w * 1.3,
                        rot: 0.0,
                        w: w * 0.12,
                    }),
                    _ => self.els.push(El::Star {
                        x: ex,
                        y: ey,
                        r: w * 2.2,
                        rot: 0.0,
                        tw: self.rng.f(),
                    }),
                }
            }
            "flourish" => {
                let curl = self.curl;
                self.curl = (curl * 1.3).min(1.0);
                let mut path = self.walk(x, y, hd, len, true);
                self.curl = curl;
                // Завиток на кінці: кривизна наростає.
                let &(mut ex, mut ey, mut eh) = path.last().expect("path");
                let turn = self.rng.sign();
                let step = (self.thick * 0.5).max(1.5);
                let mut k = 1.0 / (len * 0.18).max(4.0);
                for _ in 0..((len * 0.6) / step) as usize {
                    eh += turn * k * step;
                    k *= 1.025;
                    ex += eh.cos() * step;
                    ey += eh.sin() * step;
                    path.push((ex, ey, eh));
                }
                // Широке перо під 45°: товщина залежить від напряму.
                let pts = Self::taper(&path, w, |t, hd| {
                    let nib = 0.22 + 0.78 * (hd - PI / 4.0).sin().abs();
                    nib * ((PI * t.min(0.97)).sin().powf(0.35) * (1.0 - t * 0.7))
                });
                self.els.push(El::Stroke(pts));
            }
            _ => {
                // Блискітки: зірки, орбіти, крапки.
                let r = w * self.rng.r(1.5, 5.0);
                self.els.push(El::Star {
                    x,
                    y,
                    r,
                    rot: if self.rng.f() < 0.7 { 0.0 } else { PI / 4.0 },
                    tw: self.rng.f(),
                });
                if self.rng.f() < 0.3 {
                    let rx = r * self.rng.r(1.2, 1.8);
                    self.els.push(El::Ring {
                        x,
                        y,
                        rx,
                        ry: rx * 0.35,
                        rot: self.rng.r(-0.6, 0.6),
                        w: w * 0.1,
                    });
                }
                for _ in 0..(self.rng.f() * 3.0) as usize {
                    let a = self.rng.r(0.0, TAU);
                    let d = r * self.rng.r(1.3, 2.5);
                    self.els.push(El::Dot {
                        x: x + a.cos() * d,
                        y: y + a.sin() * d,
                        r: w * self.rng.r(0.15, 0.4),
                    });
                }
            }
        }
    }
}

/// Дзеркальні/обертальні копії.
fn symmetrize(els: Vec<El>, mode: &str, cx: f32, cy: f32) -> Vec<El> {
    let tf = |e: &El, f: &dyn Fn(f32, f32) -> (f32, f32), flip: bool, da: f32| -> El {
        let ra = |r: f32| if flip { -r } else { r } + da;
        match e {
            El::Stroke(p) => El::Stroke(
                p.iter()
                    .map(|q| {
                        let (x, y) = f(q.x, q.y);
                        Pt { x, y, r: q.r }
                    })
                    .collect(),
            ),
            &El::Star { x, y, r, rot, tw } => {
                let (x, y) = f(x, y);
                El::Star {
                    x,
                    y,
                    r,
                    rot: ra(rot),
                    tw,
                }
            }
            &El::Ring {
                x,
                y,
                rx,
                ry,
                rot,
                w,
            } => {
                let (x, y) = f(x, y);
                El::Ring {
                    x,
                    y,
                    rx,
                    ry,
                    rot: ra(rot),
                    w,
                }
            }
            &El::Dot { x, y, r } => {
                let (x, y) = f(x, y);
                El::Dot { x, y, r }
            }
        }
    };
    let mut out = Vec::new();
    match mode {
        "mirror" => {
            for e in &els {
                out.push(tf(e, &|x, y| (2.0 * cx - x, y), true, 0.0));
            }
        }
        "quad" => {
            for e in &els {
                out.push(tf(e, &|x, y| (2.0 * cx - x, y), true, 0.0));
                out.push(tf(e, &|x, y| (x, 2.0 * cy - y), true, 0.0));
                out.push(tf(e, &|x, y| (2.0 * cx - x, 2.0 * cy - y), false, PI));
            }
        }
        "radial" => {
            for k in 1..6 {
                let a = k as f32 * TAU / 6.0;
                let (s, c) = a.sin_cos();
                for e in &els {
                    out.push(tf(
                        e,
                        &|x, y| {
                            let (dx, dy) = (x - cx, y - cy);
                            (cx + dx * c - dy * s, cy + dx * s + dy * c)
                        },
                        false,
                        a,
                    ));
                }
            }
        }
        _ => {}
    }
    let mut all = els;
    all.extend(out);
    all
}

// ---------- Растеризація ----------

/// Покриття, освітленість і «край» (0 — середина штриха, 1 — обідок).
struct Raster {
    w: usize,
    h: usize,
    cov: Vec<f32>,
    shade: Vec<f32>,
    edge: Vec<f32>,
}

const LIGHT: [f32; 3] = [-0.48, -0.66, 0.58];

impl Raster {
    fn put(&mut self, x: usize, y: usize, cov: f32, n: [f32; 3]) {
        let i = y * self.w + x;
        let (old, z_old) = (self.cov[i], 1.0 - self.edge[i]);
        // Об'єднання трубок: перемагає вища точка поверхні (z-буфер), інакше шви на стиках.
        if !(cov > old + 0.02 || (cov >= old - 0.02 && n[2] > z_old)) {
            return;
        }
        self.cov[i] = cov;
        let d = n[0] * LIGHT[0] + n[1] * LIGHT[1] + n[2] * LIGHT[2];
        self.shade[i] = d.max(0.0);
        self.edge[i] = 1.0 - n[2];
    }

    fn bbox(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> Option<(usize, usize, usize, usize)> {
        let (w, h) = (self.w as f32, self.h as f32);
        if x1 < 0.0 || y1 < 0.0 || x0 >= w || y0 >= h {
            return None;
        }
        Some((
            x0.floor().max(0.0) as usize,
            y0.floor().max(0.0) as usize,
            x1.ceil().min(w) as usize,
            y1.ceil().min(h) as usize,
        ))
    }

    fn capsule(&mut self, a: Pt, b: Pt) {
        let rm = a.r.max(b.r) + 1.0;
        let Some((x0, y0, x1, y1)) = self.bbox(
            a.x.min(b.x) - rm,
            a.y.min(b.y) - rm,
            a.x.max(b.x) + rm,
            a.y.max(b.y) + rm,
        ) else {
            return;
        };
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let l2 = (dx * dx + dy * dy).max(1e-6);
        let l = l2.sqrt();
        let (px, py) = (-dy / l, dx / l);
        for y in y0..y1 {
            for x in x0..x1 {
                let (qx, qy) = (x as f32 + 0.5 - a.x, y as f32 + 0.5 - a.y);
                let t = ((qx * dx + qy * dy) / l2).clamp(0.0, 1.0);
                let r = a.r + (b.r - a.r) * t;
                let (ex, ey) = (qx - dx * t, qy - dy * t);
                let d = (ex * ex + ey * ey).sqrt();
                let cov = (r - d + 0.5).clamp(0.0, 1.0);
                if cov <= 0.0 {
                    continue;
                }
                let nn =
                    (d / r.max(0.3)).min(1.0) * if ex * px + ey * py >= 0.0 { 1.0 } else { -1.0 };
                let z = (1.0 - nn * nn).max(0.0).sqrt();
                // Нормаль: впоперек штриха (на кінцях — від осі).
                let (nx, ny) = if d > 1e-3 { (ex / d, ey / d) } else { (px, py) };
                let k = nn.abs();
                self.put(x, y, cov, [nx * k, ny * k, z]);
            }
        }
    }

    fn star(&mut self, cx: f32, cy: f32, r: f32, rot: f32) {
        if r < 0.5 {
            return;
        }
        let Some((x0, y0, x1, y1)) =
            self.bbox(cx - r - 1.0, cy - r - 1.0, cx + r + 1.0, cy + r + 1.0)
        else {
            return;
        };
        let (s, c) = rot.sin_cos();
        let aa = 1.5 / r;
        for y in y0..y1 {
            for x in x0..x1 {
                let (dx, dy) = ((x as f32 + 0.5 - cx) / r, (y as f32 + 0.5 - cy) / r);
                let (u, v) = (dx * c + dy * s, -dx * s + dy * c);
                let q = (u.abs().powf(2.0 / 3.0) + v.abs().powf(2.0 / 3.0)).powf(1.5);
                let cov = smoothstep(1.0 + aa, 1.0 - aa, q);
                if cov <= 0.0 {
                    continue;
                }
                let z = (1.0 - q).clamp(0.0, 1.0).sqrt();
                let l = (dx * dx + dy * dy).sqrt().max(1e-3);
                let k = (1.0 - z * z).sqrt();
                self.put(x, y, cov, [dx / l * k, dy / l * k, z]);
            }
        }
    }

    fn ring(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, rot: f32, w: f32) {
        let w = w.max(0.6);
        let m = rx.max(ry) + w + 1.0;
        let Some((x0, y0, x1, y1)) = self.bbox(cx - m, cy - m, cx + m, cy + m) else {
            return;
        };
        let (s, c) = rot.sin_cos();
        for y in y0..y1 {
            for x in x0..x1 {
                let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                let (u, v) = (dx * c + dy * s, -dx * s + dy * c);
                let e = ((u / rx).powi(2) + (v / ry).powi(2)).sqrt();
                let d = (e - 1.0) * rx.min(ry);
                let cov = (w - d.abs() + 0.5).clamp(0.0, 1.0);
                if cov <= 0.0 {
                    continue;
                }
                let nn = (d / w).clamp(-1.0, 1.0);
                let l = (dx * dx + dy * dy).sqrt().max(1e-3);
                self.put(
                    x,
                    y,
                    cov,
                    [dx / l * nn, dy / l * nn, (1.0 - nn * nn).sqrt()],
                );
            }
        }
    }

    fn dot(&mut self, cx: f32, cy: f32, r: f32) {
        let r = r.max(0.6);
        let Some((x0, y0, x1, y1)) =
            self.bbox(cx - r - 1.0, cy - r - 1.0, cx + r + 1.0, cy + r + 1.0)
        else {
            return;
        };
        for y in y0..y1 {
            for x in x0..x1 {
                let (dx, dy) = ((x as f32 + 0.5 - cx) / r, (y as f32 + 0.5 - cy) / r);
                let d2 = dx * dx + dy * dy;
                let cov = (r * (1.0 - d2.sqrt()) + 0.5).clamp(0.0, 1.0);
                if cov <= 0.0 {
                    continue;
                }
                self.put(x, y, cov, [dx, dy, (1.0 - d2).max(0.0).sqrt()]);
            }
        }
    }
}

/// Хромова «оточка»: темні й світлі смуги відбиття.
const CHROME: [[f32; 3]; 7] = [
    [0.03, 0.04, 0.06],
    [0.32, 0.36, 0.44],
    [0.92, 0.95, 0.99],
    [0.18, 0.21, 0.27],
    [0.55, 0.6, 0.7],
    [0.95, 0.97, 1.0],
    [1.0, 1.0, 1.0],
];

impl Effect for Ornaments {
    fn meta(&self) -> &EffectMeta {
        &META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let (w, h) = img.dimensions();
        if w < 2 || h < 2 {
            return img.clone();
        }
        let (wf, hf) = (w as f32, h as f32);
        let side = wf.min(hf);
        let src = Src::new(img);
        let (guide, (cx, cy)) = build_guide(p, &src, wf, hf);
        let style = p.text("style");
        let follow = p.text("follow");
        let sym = p.text("symmetry");
        let k = p.num("speed").round().max(1.0) as f32;
        let anim = p.text("animation");
        let pulse = if anim == "pulse" {
            1.0 + 0.22 * (TAU * ctx.phase * k).sin()
        } else {
            1.0
        };
        let seed = ctx.seed ^ (p.num("variant") as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut gn = Gen {
            guide: &guide,
            rng: Rng(seed | 1),
            w: wf,
            h: hf,
            len: side * (0.05 + 0.6 * (p.num("length") / 100.0) as f32),
            thick: side * (0.002 + 0.02 * (p.num("thickness") / 100.0) as f32),
            curl: (p.num("curl") / 100.0) as f32,
            spikes: (p.num("spikes") / 100.0) as f32,
            outline: false,
            els: Vec::new(),
        };
        // Сектор, у якому ростуть насінини (решту дає симетрія).
        let in_sector = |x: f32, y: f32| match sym {
            "mirror" => x <= cx,
            "quad" => x <= cx && y <= cy,
            "radial" => {
                let a = (y - cy).atan2(x - cx).rem_euclid(TAU);
                a < TAU / 6.0
            }
            _ => true,
        };
        let per = match sym {
            "quad" => 0.3,
            "radial" => 0.22,
            "mirror" => 0.55,
            _ => 1.0,
        };
        let n = ((4.0 + 0.9 * p.num("amount") as f32) * per)
            .round()
            .max(1.0) as usize;
        const STYLE_MIX: [&str; 5] = ["tribal", "thorns", "sigil", "flourish", "sparkles"];
        for i in 0..n {
            let outline = match follow {
                "fill" => false,
                "outline" => true,
                _ => i % 2 == 1,
            };
            gn.outline = outline;
            // Насінина: усередині форми або біля її краю.
            let mut found = None;
            for _ in 0..80 {
                let (x, y) = (gn.rng.r(0.0, wf), gn.rng.r(0.0, hf));
                if !in_sector(x, y) {
                    continue;
                }
                let ok = if outline {
                    let s = guide.s(x, y);
                    (0.3..0.7).contains(&s)
                } else {
                    guide.m(x, y) > 0.5
                };
                if ok {
                    found = Some((x, y));
                    break;
                }
            }
            let Some((x, y)) = found else {
                continue;
            };
            let hd = gn.rng.r(0.0, TAU);
            let st = if style == "mixed" {
                STYLE_MIX[(gn.rng.f() * STYLE_MIX.len() as f32) as usize % STYLE_MIX.len()]
            } else {
                style
            };
            gn.stroke(st, x, y, hd);
        }
        let els = symmetrize(std::mem::take(&mut gn.els), sym, cx, cy);
        // Растеризація.
        let (wu, hu) = (w as usize, h as usize);
        let mut ras = Raster {
            w: wu,
            h: hu,
            cov: vec![0.0; wu * hu],
            shade: vec![0.0; wu * hu],
            edge: vec![0.0; wu * hu],
        };
        let twinkle = anim == "twinkle";
        for e in &els {
            match *e {
                El::Stroke(ref pts) => {
                    for ab in pts.windows(2) {
                        let (a, b) = (ab[0], ab[1]);
                        if a.r < 0.25 && b.r < 0.25 {
                            continue;
                        }
                        ras.capsule(
                            Pt {
                                r: a.r * pulse,
                                ..a
                            },
                            Pt {
                                r: b.r * pulse,
                                ..b
                            },
                        );
                    }
                }
                El::Star { x, y, r, rot, tw } => {
                    let s = if twinkle {
                        0.35 + 0.65 * (0.5 + 0.5 * (TAU * (ctx.phase * k + tw)).sin())
                    } else {
                        1.0
                    };
                    ras.star(x, y, r * s * pulse, rot);
                }
                El::Ring {
                    x,
                    y,
                    rx,
                    ry,
                    rot,
                    w,
                } => ras.ring(x, y, rx, ry, rot, w * pulse),
                El::Dot { x, y, r } => ras.dot(x, y, r * pulse),
            }
        }
        // Кольори ліній.
        let finish = p.text("finish");
        let cmode = p.text("color");
        let cols = ramp_colors(ctx.palette);
        let shine_on = anim == "shine";
        let band = ctx.phase * 1.7 - 0.35;
        let color_at = |x: usize, y: usize| -> ([f32; 3], f32) {
            let i = y * wu + x;
            let mut cov = ras.cov[i];
            if cov <= 0.0 {
                return ([0.0; 3], 0.0);
            }
            let (sh, edge) = (ras.shade[i], ras.edge[i]);
            let spec = sh.powi(22);
            let tint = match cmode {
                "palette" => ramp(&cols, 0.3 + 0.7 * sh),
                "image" => {
                    let c = rgb(src.at(x as i32, y as i32));
                    let m = c[0].max(c[1]).max(c[2]).max(0.05);
                    [c[0] / m, c[1] / m, c[2] / m]
                }
                "black" => [0.06, 0.06, 0.07],
                _ => [1.0; 3],
            };
            let mut c = match finish {
                "solid" => {
                    let k = 0.45 + 0.55 * sh;
                    [
                        tint[0] * k + spec * 0.3,
                        tint[1] * k + spec * 0.3,
                        tint[2] * k + spec * 0.3,
                    ]
                }
                "neon" => {
                    let core = smoothstep(0.7, 0.15, edge);
                    mix3(
                        [tint[0] * 0.85, tint[1] * 0.85, tint[2] * 0.85],
                        [1.0; 3],
                        core * 0.85,
                    )
                }
                "outline" => {
                    cov *= smoothstep(0.35, 0.65, edge);
                    tint
                }
                _ => {
                    let v = (sh * 0.85 + 0.15 * (1.0 - edge)).clamp(0.0, 1.0);
                    let ch = ramp(&CHROME, v);
                    let t = mix3([1.0; 3], tint, if cmode == "white" { 0.0 } else { 0.6 });
                    [
                        ch[0] * t[0] + spec,
                        ch[1] * t[1] + spec,
                        ch[2] * t[2] + spec,
                    ]
                }
            };
            if shine_on {
                let d = (x as f32 / wf + y as f32 / hf) * 0.5 - band;
                let s = (-(d / 0.045).powi(2)).exp() * 0.9;
                for ch in &mut c {
                    *ch += s;
                }
            }
            (c, cov)
        };
        // Сяйво: розмиті кольори на зменшеній сітці.
        let glow = (p.num("glow") / 100.0) as f32 * if anim == "pulse" { pulse } else { 1.0 };
        let q = 4usize;
        let (lw, lh) = (wu.div_ceil(q), hu.div_ceil(q));
        let glow_buf = if glow > 0.0 {
            let mut small = vec![[0.0f32; 3]; lw * lh];
            for y in 0..hu {
                for x in 0..wu {
                    let (c, a) = color_at(x, y);
                    if a > 0.0 {
                        let s = &mut small[(y / q) * lw + x / q];
                        let k = if finish == "neon" { 0.9 } else { 1.0 };
                        for ch in 0..3 {
                            s[ch] += c[ch].min(1.5) * a * k / (q * q) as f32;
                        }
                    }
                }
            }
            blur_grid(&small, lw, lh, (side / q as f32) * 0.012 + 1.0)
        } else {
            Vec::new()
        };
        let bg = p.text("background");
        render(img, |x, y| {
            let s = rgb(src.at(x as i32, y as i32));
            let base = match bg {
                "black" => [0.0; 3],
                "white" => [1.0; 3],
                "dimmed" => [s[0] * 0.3, s[1] * 0.3, s[2] * 0.3],
                _ => s,
            };
            let (c, a) = color_at(x as usize, y as usize);
            let mut o = mix3(base, c, a.min(1.0));
            if !glow_buf.is_empty() {
                let g = Guide::at_rgb(
                    &glow_buf,
                    lw,
                    lh,
                    (x as f32 + 0.5) / q as f32,
                    (y as f32 + 0.5) / q as f32,
                );
                for ch in 0..3 {
                    let gk = (g[ch] * glow * 2.2).min(0.92);
                    o[ch] = 1.0 - (1.0 - o[ch].clamp(0.0, 1.0)) * (1.0 - gk);
                }
            }
            o
        })
    }
}

impl Guide {
    fn at_rgb(v: &[[f32; 3]], w: usize, h: usize, x: f32, y: f32) -> [f32; 3] {
        let (x, y) = ((x - 0.5).max(0.0), (y - 0.5).max(0.0));
        let (x0, y0) = ((x as usize).min(w - 1), (y as usize).min(h - 1));
        let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let g = |xx: usize, yy: usize| v[yy * w + xx];
        let mut o = [0.0; 3];
        for (c, oc) in o.iter_mut().enumerate() {
            let a = g(x0, y0)[c] + (g(x1, y0)[c] - g(x0, y0)[c]) * fx;
            let b = g(x0, y1)[c] + (g(x1, y1)[c] - g(x0, y1)[c]) * fx;
            *oc = a + (b - a) * fy;
        }
        o
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(p: ParamMap) -> Image {
        let img = Image::from_pixel(160, 120, image::Rgba([40, 40, 60, 255]));
        let pal = gc_palette::find_builtin("Green Phosphor").unwrap().clone();
        let ctx = EffectCtx {
            palette: &pal,
            seed: 7,
            phase: 0.0,
            accel: None,
        };
        Ornaments.apply(&img, &ctx, &p)
    }

    fn changed(a: &Image) -> usize {
        a.pixels().filter(|p| p[0] != 40 || p[2] != 60).count()
    }

    #[test]
    fn every_guide_and_style_draws_something() {
        let base = gc_core::params::defaults(META.controls);
        for g in GUIDES.iter().filter(|g| !matches!(**g, "image" | "file")) {
            let out = run(base.clone().with("guide", *g));
            assert!(changed(&out) > 50, "guide {g}");
        }
        for s in STYLES {
            let out = run(base.clone().with("style", *s));
            assert!(changed(&out) > 50, "style {s}");
        }
        // Порожній ескіз: нічого не малюємо, але й не падаємо.
        let out = run(base.with("guide", "file"));
        assert_eq!(changed(&out), 0);
    }

    #[test]
    fn mirror_symmetry_is_symmetric() {
        let p = gc_core::params::defaults(META.controls)
            .with("animation", "none")
            .with("glow", 0.0);
        let out = run(p);
        let (w, h) = out.dimensions();
        let mut diff = 0u64;
        for y in 0..h {
            for x in 0..w / 2 {
                let (a, b) = (out.get_pixel(x, y), out.get_pixel(w - 1 - x, y));
                diff += (a[0] as i32 - b[0] as i32).unsigned_abs() as u64;
            }
        }
        // Освітлення не симетричне (світло зліва-згори), тож лише форма.
        let mean = diff as f64 / (w as f64 * h as f64 / 2.0);
        assert!(mean < 40.0, "mean diff {mean}");
    }

    #[test]
    fn controls_follow_the_guide() {
        let p = gc_core::params::defaults(META.controls);
        assert!(!ornament_control_shown("guideText", &p));
        assert!(ornament_control_shown(
            "guideText",
            &p.clone().with("guide", "text")
        ));
        assert!(ornament_control_shown(
            "threshold",
            &p.clone().with("guide", "file")
        ));
        assert!(!ornament_control_shown("guideX", &p.with("guide", "frame")));
    }
}
