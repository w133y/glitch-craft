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
        slider("thickness", "Thickness", 1.0, 100.0, 1.0, 50.0),
        slider("curl", "Curl", 0.0, 100.0, 1.0, 50.0),
        slider("spikes", "Spikes", 0.0, 100.0, 1.0, 50.0),
        slider("variant", "Variant", 0.0, 99.0, 1.0, 0.0),
        slider("melt", "Melt", 0.0, 100.0, 1.0, 60.0),
        slider("liquid", "Liquid", 0.0, 100.0, 1.0, 30.0),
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
        "symmetry" => g != "text",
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
    /// Середня ширина форми в пікселях кадру (4 × середня глибина).
    feat: f32,
    /// Відстань до краю всередині форми (у клітинках сітки).
    dt: Vec<f32>,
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

/// Морфологічне закриття: заливає щілини й штрихування ескізу, щоб скелет
/// і ширина форми не розсипались на волокна.
fn close_mask(m: &[f32], gw: usize, gh: usize) -> Vec<f32> {
    let r = ((gw.max(gh) as f32 * 0.007).round() as u32).max(1);
    let grow: Vec<f32> = crate::util::box_blur(m, gw as u32, gh as u32, r)
        .into_iter()
        .map(|v| smoothstep(0.15, 0.3, v))
        .collect();
    crate::util::box_blur(&grow, gw as u32, gh as u32, r)
        .into_iter()
        .map(|v| smoothstep(0.7, 0.85, v))
        .collect()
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
        "text" => {
            // Моноширинний шрифт тонкий — робимо літери жирнішими.
            let t = text_mask(p.text("guideText"), gw, gh, cx * g, cy * g, size);
            let r = ((gw.max(gh) as f32 * 0.006).round() as u32).max(1);
            crate::util::box_blur(&t, gw as u32, gh as u32, r)
                .into_iter()
                .map(|v| smoothstep(0.12, 0.3, v))
                .collect()
        }
        "image" => close_mask(
            &(0..gw * gh)
                .map(|i| {
                    let (x, y) = ((i % gw) as f32 + 0.5, (i / gw) as f32 + 0.5);
                    let l = luma(rgb(src.sample(x / g, y / g)));
                    let l = if inv { 1.0 - l } else { l };
                    smoothstep(thr - 0.04, thr + 0.04, l)
                })
                .collect::<Vec<f32>>(),
            gw,
            gh,
        ),
        "file" => load_sketch(p.text("guideFile"), gw, gh)
            .map(|v| {
                v.into_iter()
                    .map(|l| {
                        let l = if inv { 1.0 - l } else { l };
                        smoothstep(thr - 0.04, thr + 0.04, l)
                    })
                    .collect::<Vec<f32>>()
            })
            .map(|v| close_mask(&v, gw, gh))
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
    // Відстань до краю (фаска 3-4), у клітинках.
    let mut dt: Vec<f32> = m.iter().map(|&v| if v > 0.5 { 1e6 } else { 0.0 }).collect();
    for pass in 0..2 {
        let ys: Vec<usize> = if pass == 0 {
            (0..gh).collect()
        } else {
            (0..gh).rev().collect()
        };
        for &y in &ys {
            let xs: Vec<usize> = if pass == 0 {
                (0..gw).collect()
            } else {
                (0..gw).rev().collect()
            };
            for &x in &xs {
                let i = y * gw + x;
                if dt[i] == 0.0 {
                    continue;
                }
                let mut v = dt[i];
                let (sx, sy): (i64, i64) = if pass == 0 { (-1, -1) } else { (1, 1) };
                for (ox, oy, c) in [(sx, 0, 1.0), (0, sy, 1.0), (sx, sy, 1.4), (-sx, sy, 1.4)] {
                    let (nx, ny) = (x as i64 + ox, y as i64 + oy);
                    let nv = if nx < 0 || ny < 0 || nx >= gw as i64 || ny >= gh as i64 {
                        0.0
                    } else {
                        dt[ny as usize * gw + nx as usize]
                    };
                    v = v.min(nv + c);
                }
                dt[i] = v;
            }
        }
    }
    // Ширина форми: для смуги ширини W середня глибина — W/4. Стійко до зубчастих
    // країв ескізу (на відміну від площа/периметр).
    let (sum, cnt) = dt
        .iter()
        .filter(|&&d| d > 0.0)
        .fold((0.0f32, 0usize), |(s, c), &d| (s + d, c + 1));
    let feat = if cnt > 0 {
        4.0 * sum / cnt as f32 / g
    } else {
        f32::MAX
    };
    (
        Guide {
            gw,
            gh,
            g,
            m,
            s,
            feat,
            dt,
        },
        (cx, cy),
    )
}

/// Скелет маски (стоншення Чжана — Суня) і його гілки: ламані між кінцями
/// й розгалуженнями. Повертає (точки в клітинках сітки, кінець-голка на початку,
/// кінець-голка в кінці).
/// Гілка скелета: точки й чи є вільним кінцем її початок / кінець.
type Branch = (Vec<(f32, f32)>, bool, bool);

fn skeleton_paths(m: &[f32], gw: usize, gh: usize) -> Vec<Branch> {
    let mut b: Vec<bool> = m.iter().map(|&v| v > 0.5).collect();
    let at = |b: &[bool], x: i64, y: i64| -> bool {
        x >= 0 && y >= 0 && x < gw as i64 && y < gh as i64 && b[y as usize * gw + x as usize]
    };
    // Сусіди P2..P9 за годинниковою, починаючи згори.
    const N8: [(i64, i64); 8] = [
        (0, -1),
        (1, -1),
        (1, 0),
        (1, 1),
        (0, 1),
        (-1, 1),
        (-1, 0),
        (-1, -1),
    ];
    loop {
        let mut changed = false;
        for step in 0..2 {
            let mut del = Vec::new();
            for y in 0..gh as i64 {
                for x in 0..gw as i64 {
                    if !at(&b, x, y) {
                        continue;
                    }
                    let p: Vec<bool> = N8.iter().map(|&(dx, dy)| at(&b, x + dx, y + dy)).collect();
                    let n = p.iter().filter(|&&v| v).count();
                    if !(2..=6).contains(&n) {
                        continue;
                    }
                    let a = (0..8).filter(|&i| !p[i] && p[(i + 1) % 8]).count();
                    if a != 1 {
                        continue;
                    }
                    let ok = if step == 0 {
                        !(p[0] && p[2] && p[4]) && !(p[2] && p[4] && p[6])
                    } else {
                        !(p[0] && p[2] && p[6]) && !(p[0] && p[4] && p[6])
                    };
                    if ok {
                        del.push(y as usize * gw + x as usize);
                    }
                }
            }
            changed |= !del.is_empty();
            for i in del {
                b[i] = false;
            }
        }
        if !changed {
            break;
        }
    }
    let nb = |i: usize| -> Vec<usize> {
        let (x, y) = ((i % gw) as i64, (i / gw) as i64);
        N8.iter()
            .filter(|&&(dx, dy)| at(&b, x + dx, y + dy))
            .map(|&(dx, dy)| (y + dy) as usize * gw + (x + dx) as usize)
            .collect()
    };
    let deg: Vec<usize> = (0..gw * gh)
        .map(|i| if b[i] { nb(i).len() } else { 0 })
        .collect();
    let node = |i: usize| deg[i] != 2;
    let mut seen = vec![false; gw * gh];
    let mut out = Vec::new();
    let pt = |i: usize| ((i % gw) as f32 + 0.5, (i / gw) as f32 + 0.5);
    let trace = |start: usize, first: usize, seen: &mut Vec<bool>| {
        let mut path = vec![pt(start), pt(first)];
        let (mut prev, mut cur) = (start, first);
        while !node(cur) {
            seen[cur] = true;
            let Some(&next) = nb(cur)
                .iter()
                .find(|&&q| q != prev && (!seen[q] || node(q)))
            else {
                break;
            };
            path.push(pt(next));
            prev = cur;
            cur = next;
            if cur == start {
                break;
            }
        }
        seen[cur] |= !node(cur);
        (path, deg[start] == 1, deg[cur] == 1)
    };
    for i in 0..gw * gh {
        if b[i] && node(i) && deg[i] > 0 {
            for q in nb(i) {
                if !seen[q] && !node(q) {
                    out.push(trace(i, q, &mut seen));
                }
            }
        }
    }
    // Замкнені петлі без розгалужень.
    for i in 0..gw * gh {
        if b[i]
            && !seen[i]
            && !node(i)
            && let Some(&q) = nb(i).first()
        {
            seen[i] = true;
            let (p, _, _) = trace(i, q, &mut seen);
            out.push((p, false, false));
        }
    }
    out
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
    /// Світловий спалах-зірочка (не метал).
    Flare {
        x: f32,
        y: f32,
        r: f32,
        tw: f32,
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
    sym: &'a str,
    /// Зайняте місце: відстань до намальованих лез на сітці напрямної.
    occ: Vec<f32>,
    cx: f32,
    cy: f32,
    els: Vec<El>,
}

impl Gen<'_> {
    /// Сектор, у якому ростуть штрихи (решту дає симетрія); `m` — запас за віссю.
    fn in_sector(&self, x: f32, y: f32, m: f32) -> bool {
        let (cx, cy) = (self.cx, self.cy);
        match self.sym {
            "mirror" => x <= cx + m,
            "quad" => x <= cx + m && y <= cy + m,
            "radial" => {
                let d = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt().max(1.0);
                let e = (m / d).min(0.5);
                let a = (y - cy).atan2(x - cx);
                let a = if a < -e { a + TAU } else { a };
                a < TAU / 6.0 + e
            }
            _ => true,
        }
    }

    /// Плавна крива (клотоїда): кривизна сталої або змінної ознаки + гачок на кінчику.
    /// `bend` — у який бік гнеться (±1), `hook` — наскільки загинається кінчик.
    /// `steer` — триматися форми (усередині або вздовж контуру).
    #[allow(clippy::too_many_arguments)]
    fn curve(
        &mut self,
        x: f32,
        y: f32,
        heading: f32,
        len: f32,
        steer: bool,
        bend: f32,
        hook: f32,
    ) -> Vec<(f32, f32, f32)> {
        let step = (self.thick * 0.3).max(1.0).min((len / 6.0).max(0.5));
        let n = (len / step).ceil().max(2.0) as usize;
        let l = len.max(1.0);
        let k0 = bend * self.rng.r(0.6, 2.0) * (0.35 + 1.65 * self.curl) / l;
        // Частина кривих — S-подібні: кривизна міняє знак посередині.
        let flip = if self.rng.f() < 0.35 {
            self.rng.r(1.2, 2.2)
        } else {
            0.0
        };
        let hk = bend * hook * (0.5 + 3.0 * self.curl) * 5.0 / l;
        let wob = self.rng.r(0.0, TAU);
        let wamp = 0.6 * self.curl / l;
        let (mut x, mut y, mut hd) = (x, y, heading);
        let mut side = 0.0;
        let mut out = Vec::with_capacity(n + 1);
        out.push((x, y, hd));
        for i in 0..n {
            let t = i as f32 / n as f32;
            let k = k0 * (1.0 - flip * t)
                + hk * smoothstep(0.55, 1.0, t).powi(2)
                + wamp * (t * 7.0 + wob).sin();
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
                    Some(((tx + gx * e, ty + gy * e), 0.3))
                } else if s < 0.65 {
                    let e = (0.65 - s) * 5.0;
                    let gain = (step / l * 25.0).min(0.3);
                    Some(((hd.cos() + gx * e, hd.sin() + gy * e), gain))
                } else {
                    None
                };
                if let Some(((tx, ty), gain)) = target {
                    let d = (ty.atan2(tx) - hd + PI).rem_euclid(TAU) - PI;
                    hd += d * gain;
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
            // За віссю симетрії малює дзеркальна копія: там штрихи сходяться.
            if steer && i > 2 && !self.in_sector(x, y, self.thick * 0.4) {
                break;
            }
        }
        out
    }

    /// Звужений штрих: профіль товщини `prof(t, напрям)`.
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

    /// Лезо: кругла основа, найширше на п'ятій частині, голка на кінці.
    fn blade(t: f32) -> f32 {
        if t < 0.2 {
            0.62 + 0.38 * (t / 0.2 * PI * 0.5).sin()
        } else {
            ((1.0 - t) / 0.8).powf(1.3)
        }
    }

    /// Серп: гострий з обох кінців.
    fn crescent(t: f32) -> f32 {
        (PI * t).sin().powf(0.7) * (1.0 - 0.4 * t) * 1.2
    }

    /// Напрям кривої в точці `i`: +1 — повертає за годинниковою, −1 — проти.
    fn turn_at(path: &[(f32, f32, f32)], i: usize, fallback: f32) -> f32 {
        let (a, b) = (
            path[i.saturating_sub(1)].2,
            path[(i + 1).min(path.len() - 1)].2,
        );
        let d = (b - a + PI).rem_euclid(TAU) - PI;
        if d.abs() > 1e-4 { d.signum() } else { fallback }
    }

    /// Трайбл: лезо, від опуклого боку якого по дотичній відходять менші леза.
    #[allow(clippy::too_many_arguments)]
    fn tribal(
        &mut self,
        x: f32,
        y: f32,
        hd: f32,
        len: f32,
        w: f32,
        depth: u32,
        bend: f32,
        steer: bool,
    ) {
        let hook = self.rng.r(0.4, 1.0) * if depth == 0 { 1.0 } else { 1.4 };
        let path = self.curve(x, y, hd, len, steer, bend, hook);
        let cres = depth == 0 && self.rng.f() < 0.3;
        let prof = move |t: f32| {
            if cres {
                Self::crescent(t)
            } else {
                Self::blade(t)
            }
        };
        self.els
            .push(El::Stroke(Self::taper(&path, w, |t, _| prof(t))));
        let n = path.len();
        if depth >= 2 || n < 8 {
            return;
        }
        let per = if depth == 0 { 4.5 } else { 2.5 };
        let kids = (self.spikes * per + self.rng.f()).floor() as usize;
        for j in 0..kids {
            let t = 0.12 + (j as f32 + self.rng.r(0.15, 0.85)) / kids as f32 * 0.6;
            let i = ((t * (n - 1) as f32) as usize).clamp(1, n - 2);
            let (bx, by, bh) = path[i];
            let ks = Self::turn_at(&path, i, bend);
            // Здебільшого — з опуклого боку, як у справжніх трайблів.
            let side = if self.rng.f() < 0.8 { -ks } else { ks };
            let dir = bh + side * self.rng.r(0.35, 0.8);
            let cw = w * prof(t) * self.rng.r(0.6, 0.8);
            let cl = len * self.rng.r(0.3, 0.5) * (1.0 - 0.45 * t);
            if cw < 0.6 || cl < 3.0 {
                continue;
            }
            // Гілка загинається назад, до напряму батька — «гачок уперед».
            self.tribal(bx, by, dir, cl, cw, depth + 1, -side, false);
        }
    }

    // ---------- Трайбл, що заповнює форму ----------

    /// Вільне місце (до найближчого вже намальованого леза), пікселі кадру.
    fn occ_at(&self, x: f32, y: f32) -> f32 {
        let g = self.guide.g;
        let (gx, gy) = (x * g, y * g);
        if gx < 0.0 || gy < 0.0 || gx >= self.guide.gw as f32 || gy >= self.guide.gh as f32 {
            return 0.0;
        }
        Guide::at(&self.occ, self.guide.gw, self.guide.gh, gx, gy) / g
    }

    /// Де можна рости: усередині форми або в смузі вздовж її краю.
    fn region(&self, x: f32, y: f32) -> f32 {
        if self.outline {
            (1.0 - (self.guide.s(x, y) - 0.5).abs() * 3.5).clamp(0.0, 1.0)
        } else {
            self.guide.m(x, y)
        }
    }

    /// Позначити лезо зайнятим (поле відстаней на сітці напрямної).
    fn stamp(&mut self, pts: &[Pt]) {
        let (gw, gh, g) = (self.guide.gw, self.guide.gh, self.guide.g);
        let reach = self.thick * 6.0;
        for ab in pts.windows(2) {
            let (a, b) = (ab[0], ab[1]);
            let m = a.r.max(b.r) + reach;
            let x0 = ((a.x.min(b.x) - m) * g).floor().max(0.0) as usize;
            let y0 = ((a.y.min(b.y) - m) * g).floor().max(0.0) as usize;
            let x1 = (((a.x.max(b.x) + m) * g).ceil().max(0.0) as usize).min(gw);
            let y1 = (((a.y.max(b.y) + m) * g).ceil().max(0.0) as usize).min(gh);
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let l2 = (dx * dx + dy * dy).max(1e-6);
            for yy in y0..y1 {
                for xx in x0..x1 {
                    let (px, py) = ((xx as f32 + 0.5) / g, (yy as f32 + 0.5) / g);
                    let (qx, qy) = (px - a.x, py - a.y);
                    let t = ((qx * dx + qy * dy) / l2).clamp(0.0, 1.0);
                    let r = a.r + (b.r - a.r) * t;
                    let d = ((qx - dx * t).powi(2) + (qy - dy * t).powi(2)).sqrt() - r;
                    let o = &mut self.occ[yy * gw + xx];
                    *o = o.min(d * g);
                }
            }
        }
    }

    /// Наскільки точка вільна для леза товщини `w` (0 — зайнято, 1 — простір).
    fn free(&self, x: f32, y: f32, w: f32) -> f32 {
        ((self.occ_at(x, y) - w * 1.3) / (w * 2.0)).clamp(0.0, 1.0)
    }

    /// Ріст леза: на кожному кроці обираємо поворот туди, де є форма й вільне місце;
    /// уперлися — кінчик. `bend` — у який бік лезо любить закручуватись,
    /// `grace` — скільки пройти, не зважаючи на зайнятість (вихід із батька).
    #[allow(clippy::too_many_arguments)]
    fn grow(
        &mut self,
        x: f32,
        y: f32,
        hd: f32,
        w: f32,
        max_len: f32,
        bend: f32,
        grace: f32,
    ) -> Vec<(f32, f32, f32)> {
        let step = (w * 0.4).clamp(1.0, 6.0);
        let dmax = (step / (w * 2.0).max(3.0)).min(0.45);
        let mut rot = 0.0f32;
        let max_rot = 2.2 + self.curl * 1.2;
        let (l1, l2) = (w * 1.1 + step, w * 3.0 + step);
        let (mut x, mut y, mut hd) = (x, y, hd);
        let mut turn = bend * dmax * 0.3;
        let mut walked = 0.0;
        let wob = self.rng.r(0.0, TAU);
        let mut out = vec![(x, y, hd)];
        while walked < max_len {
            let mut best = (f32::MIN, 0.0, 0.0);
            let mut straight = 0.0;
            for c in -4..=4 {
                let u = c as f32 / 4.0;
                let a = hd + dmax * u;
                let a2 = a + dmax * u * (l1 / step) * 0.5;
                let (p1x, p1y) = (x + a.cos() * l1, y + a.sin() * l1);
                let (p2x, p2y) = (x + a2.cos() * l2, y + a2.sin() * l2);
                let v1 = self.region(p1x, p1y).min(self.free(p1x, p1y, w));
                let v2 = self.region(p2x, p2y).min(self.free(p2x, p2y, w));
                let wobble = (walked / (w * 6.0) + wob).sin() * 0.15;
                let sc = v1 * 2.0 + v2 + (self.curl * 0.3 * bend + wobble) * u
                    - 0.1 * (u - turn / dmax).abs();
                if c == 0 {
                    straight = v1;
                }
                if sc > best.0 {
                    best = (sc, a - hd, v1);
                }
            }
            if walked > grace && best.2 < 0.3 {
                break;
            }
            turn = turn * 0.55 + best.1 * 0.45;
            hd += turn;
            rot += turn;
            // Без спіралей: лезо закручується щонайбільше на півоберта з гаком —
            // якщо тільки поворот не змушує форма (прямо — тупик).
            if rot.abs() > max_rot && straight > 0.6 {
                break;
            }
            x += hd.cos() * step;
            y += hd.sin() * step;
            walked += step;
            out.push((x, y, hd));
            if walked > grace && !self.in_sector(x, y, w * 0.3) {
                break;
            }
        }
        out
    }

    /// Лезо з гілками, що теж ростуть у вільне місце.
    #[allow(clippy::too_many_arguments)]
    fn tribal_grow(
        &mut self,
        x: f32,
        y: f32,
        hd: f32,
        w: f32,
        max_len: f32,
        depth: u32,
        bend: f32,
        grace: f32,
    ) -> bool {
        let mut path = self.grow(x, y, hd, w, max_len, bend, grace);
        if path.len() < 3 {
            return false;
        }
        // Згладжування: ріст смикається між кандидатами, а лезо має бути чистою кривою.
        let passes = ((w / 1.5) as usize).clamp(2, 8);
        for _ in 0..passes {
            let prev = path.clone();
            for i in 1..path.len() - 1 {
                path[i].0 = (prev[i - 1].0 + 2.0 * prev[i].0 + prev[i + 1].0) * 0.25;
                path[i].1 = (prev[i - 1].1 + 2.0 * prev[i].1 + prev[i + 1].1) * 0.25;
            }
        }
        for i in 1..path.len() {
            path[i].2 = (path[i].1 - path[i - 1].1).atan2(path[i].0 - path[i - 1].0);
        }
        let mut acc = vec![0.0f32];
        for p in path.windows(2) {
            let d = ((p[1].0 - p[0].0).powi(2) + (p[1].1 - p[0].1).powi(2)).sqrt();
            acc.push(acc[acc.len() - 1] + d);
        }
        let total = acc[acc.len() - 1].max(1e-3);
        if total < w * 1.5 {
            return false;
        }
        let prof = move |t: f32| {
            if depth == 0 {
                (PI * (0.14 + 0.86 * t)).sin().powf(0.6)
            } else {
                Self::blade(t)
            }
        };
        let pts: Vec<Pt> = path
            .iter()
            .zip(&acc)
            .map(|(&(px, py, _), &s)| Pt {
                x: px,
                y: py,
                r: w * prof(s / total),
            })
            .collect();
        // Короткий самотній стовбур — «пігулка»: не малюємо, лише позначаємо
        // точку посіву, щоб не сіяти туди знову.
        if depth == 0 && total < w * 3.5 {
            self.stamp(&[Pt { x, y, r: w * 1.2 }, Pt { x, y, r: w * 1.2 }]);
            return false;
        }
        self.stamp(&pts);
        let radii: Vec<f32> = pts.iter().map(|q| q.r).collect();
        self.els.push(El::Stroke(pts));
        if depth <= 1 {
            self.needles(&path, &acc, &radii, w, bend, grace);
        }
        if depth >= 2 {
            return true;
        }
        let spacing = w * (8.0 - 4.0 * self.spikes);
        let mut s = grace + spacing * self.rng.r(0.4, 0.9);
        while s < total * 0.88 {
            let i = acc.partition_point(|&a| a < s).min(path.len() - 1);
            let (bx, by, bh) = path[i];
            let t = s / total;
            let r = w * prof(t);
            if r < 1.0 {
                break;
            }
            // Бік, де більше місця.
            let probe = |gn: &Self, side: f32| {
                let a = bh + side * PI * 0.5;
                let d = r + w * 2.0;
                gn.region(bx + a.cos() * d, by + a.sin() * d).min(gn.free(
                    bx + a.cos() * d,
                    by + a.sin() * d,
                    r * 0.6,
                ))
            };
            let (pl, pr) = (probe(self, -1.0), probe(self, 1.0));
            let side = if (pl - pr).abs() < 0.1 {
                self.rng.sign()
            } else if pr > pl {
                1.0
            } else {
                -1.0
            };
            if pl.max(pr) > 0.15 || depth >= 2 {
                let dir = bh + side * self.rng.r(0.35, 0.8);
                let cw = r * self.rng.r(0.6, 0.85);
                let cl = total * self.rng.r(0.35, 0.7);
                let cb = if self.rng.f() < 0.6 { -side } else { side };
                self.tribal_grow(bx, by, dir, cw, cl, depth + 1, cb, r + cw);
            }
            s += spacing * self.rng.r(0.8, 1.25);
        }
        true
    }

    /// Голки назовні: короткі загнуті леза з опуклого боку, нахилені по ходу.
    #[allow(clippy::too_many_arguments)]
    fn needles(
        &mut self,
        path: &[(f32, f32, f32)],
        acc: &[f32],
        radii: &[f32],
        w: f32,
        bend: f32,
        grace: f32,
    ) {
        let total = acc[acc.len() - 1];
        // Голки назовні: короткі загнуті леза з опуклого боку, нахилені по ходу.
        if self.spikes > 0.0 {
            let gap = w * (9.0 - 6.0 * self.spikes);
            let mut s = gap * self.rng.r(0.5, 1.0) + grace;
            while s < total * 0.8 {
                let i = acc.partition_point(|&a| a < s).clamp(1, path.len() - 2);
                let (bx, by, bh) = path[i];
                let r = radii[i];
                if r < 1.5 {
                    break;
                }
                let ks = Self::turn_at(path, i, bend);
                let side = match self.guide.grad(bx, by) {
                    Some((gx, gy)) if self.rng.f() < 0.7 => {
                        if -bh.sin() * -gx + bh.cos() * -gy >= 0.0 {
                            1.0
                        } else {
                            -1.0
                        }
                    }
                    _ => -ks,
                };
                let a = bh + side * self.rng.r(0.55, 1.05);
                let (ox, oy) = (
                    bx + (bh + side * PI * 0.5).cos() * r * 0.5,
                    by + (bh + side * PI * 0.5).sin() * r * 0.5,
                );
                let len = r * self.rng.r(2.5, 4.5);
                // Вільно там, куди дивиться голка?
                let (tx, ty) = (ox + a.cos() * len, oy + a.sin() * len);
                if self.occ_at(tx, ty) > r * 0.8 {
                    let tip = self.curve(ox, oy, a, len, false, -side, 1.2);
                    let sp = Self::taper(&tip, r * 0.75, |t, _| (1.0 - t).powf(1.4));
                    self.stamp(&sp);
                    self.els.push(El::Stroke(sp));
                }
                s += gap * self.rng.r(0.7, 1.4);
            }
        }
    }

    /// Вузька форма (літери, лінії ескізу): леза йдуть уздовж її скелета,
    /// товщина — за місцевою шириною, вільні кінці — голками.
    fn skeleton_fill(&mut self, w: f32) {
        let (gw, gh, g) = (self.guide.gw, self.guide.gh, self.guide.g);
        let spur = self.guide.feat * 0.6;
        for (raw, tip0, tip1) in skeleton_paths(&self.guide.m, gw, gh) {
            let pts: Vec<(f32, f32)> = raw.iter().map(|&(x, y)| (x / g, y / g)).collect();
            let len: f32 = pts
                .windows(2)
                .map(|p| ((p[1].0 - p[0].0).powi(2) + (p[1].1 - p[0].1).powi(2)).sqrt())
                .sum();
            if (tip0 || tip1) && len < spur || len < w {
                continue;
            }
            // Лише свій сектор: за віссю домалює симетрія (там кінці не голки).
            let mut runs: Vec<Branch> = Vec::new();
            let mut cur: Vec<(f32, f32)> = Vec::new();
            let mut cur_tip = tip0;
            for (k, &q) in pts.iter().enumerate() {
                if self.in_sector(q.0, q.1, w * 0.3) {
                    cur.push(q);
                } else if !cur.is_empty() {
                    runs.push((std::mem::take(&mut cur), cur_tip, false));
                    cur_tip = false;
                } else {
                    cur_tip = false;
                }
                if k == pts.len() - 1 && !cur.is_empty() {
                    runs.push((std::mem::take(&mut cur), cur_tip, tip1));
                }
            }
            for (run, t0, t1) in runs {
                if run.len() < 3 {
                    continue;
                }
                let mut path: Vec<(f32, f32, f32)> =
                    run.iter().map(|&(x, y)| (x, y, 0.0)).collect();
                for _ in 0..4 {
                    let prev = path.clone();
                    for i in 1..path.len() - 1 {
                        path[i].0 = (prev[i - 1].0 + 2.0 * prev[i].0 + prev[i + 1].0) * 0.25;
                        path[i].1 = (prev[i - 1].1 + 2.0 * prev[i].1 + prev[i + 1].1) * 0.25;
                    }
                }
                for i in 1..path.len() {
                    path[i].2 = (path[i].1 - path[i - 1].1).atan2(path[i].0 - path[i - 1].0);
                }
                path[0].2 = path[1].2;
                let mut acc = vec![0.0f32];
                for p in path.windows(2) {
                    let d = ((p[1].0 - p[0].0).powi(2) + (p[1].1 - p[0].1).powi(2)).sqrt();
                    acc.push(acc[acc.len() - 1] + d);
                }
                let total = acc[acc.len() - 1].max(1e-3);
                let taper_len = (total * 0.4).min(w * 6.0).max(1.0);
                let pts: Vec<Pt> = path
                    .iter()
                    .zip(&acc)
                    .map(|(&(x, y, _), &s)| {
                        let deep = Guide::at(&self.guide.dt, gw, gh, x * g, y * g) / g;
                        let mut r = (deep * 0.9).min(w * 1.3).max(1.0);
                        if t0 {
                            r *= (s / taper_len).min(1.0).powf(0.8);
                        }
                        if t1 {
                            r *= ((total - s) / taper_len).min(1.0).powf(0.8);
                        }
                        Pt { x, y, r }
                    })
                    .collect();
                self.stamp(&pts);
                let radii: Vec<f32> = pts.iter().map(|q| q.r).collect();
                self.els.push(El::Stroke(pts));
                let bend = self.rng.sign();
                self.needles(&path, &acc, &radii, w, bend, 0.0);
            }
        }
    }

    /// Заповнити форму стовбурами: кожен проростає з найвільнішої точки.
    fn tribal_fill(&mut self, trunks: usize, w: f32, max_len: f32) {
        let (gw, gh, g) = (self.guide.gw, self.guide.gh, self.guide.g);
        let mut made = 0;
        for _ in 0..trunks * 4 {
            if made >= trunks {
                break;
            }
            let mut best = (0.0f32, 0.0, 0.0);
            for yy in (0..gh).step_by(2) {
                for xx in (0..gw).step_by(2) {
                    let (x, y) = ((xx as f32 + 0.5) / g, (yy as f32 + 0.5) / g);
                    if !self.in_sector(x, y, 0.0) {
                        continue;
                    }
                    let reg = self.region(x, y);
                    if reg < 0.5 {
                        continue;
                    }
                    let room = self.occ[yy * gw + xx] / g;
                    // Посів — лише там, де лезу справді є куди рости.
                    if room < w * 2.4 {
                        continue;
                    }
                    let deep = self.guide.dt[yy * gw + xx] / g;
                    let v = room.min(deep * 2.5 + w) * (0.8 + 0.4 * self.rng.f());
                    if v > best.0 {
                        best = (v, x, y);
                    }
                }
            }
            if best.0 <= 0.0 {
                break;
            }
            let (_, fx, fy) = best;
            // Наступні стовбури проростають із уже намальованого — виходить одне ціле.
            let mut root: Option<(f32, f32, f32)> = None;
            for e in &self.els {
                if let El::Stroke(pts) = e {
                    for q in pts.iter().step_by(2) {
                        if q.r < w * 0.45 {
                            continue;
                        }
                        let d = ((q.x - fx).powi(2) + (q.y - fy).powi(2)).sqrt() - q.r;
                        if root.is_none_or(|r| d < r.2) {
                            root = Some((q.x, q.y, d));
                        }
                    }
                }
            }
            // Приєднуємось, лише якщо шлях до вільного місця лежить у формі
            // (інакше — окремий стовбур: сусідня літера, інша частина ескізу).
            let inside_path = |rx: f32, ry: f32| {
                (1..8).all(|k| {
                    let t = k as f32 / 8.0;
                    self.region(rx + (fx - rx) * t, ry + (fy - ry) * t) > 0.4
                })
            };
            if let Some((rx, ry, d)) = root
                && d < max_len * 0.8
                && inside_path(rx, ry)
            {
                let hd = (fy - ry).atan2(fx - rx) + self.rng.r(-0.4, 0.4);
                let r0 = (d - (((fx - rx).powi(2) + (fy - ry).powi(2)).sqrt())).abs();
                let tw = w * self.rng.r(0.7, 0.95);
                let bend = self.rng.sign();
                if self.tribal_grow(rx, ry, hd, tw, max_len * 0.8, 1, bend, r0 + tw) {
                    made += 1;
                } else {
                    self.stamp(&[Pt { x: fx, y: fy, r: w }, Pt { x: fx, y: fy, r: w }]);
                }
                continue;
            }
            let (x, y) = (fx, fy);
            // Напрям — у бік найбільшого простору.
            let mut hd = self.rng.r(0.0, TAU);
            let mut bv = -1.0;
            for k in 0..16 {
                let a = k as f32 / 16.0 * TAU;
                let mut v = 0.0;
                for d in [w * 3.0, w * 6.0, w * 10.0] {
                    let (px, py) = (x + a.cos() * d, y + a.sin() * d);
                    if self.in_sector(px, py, 0.0) {
                        v += self.region(px, py).min(self.free(px, py, w));
                    }
                }
                v += self.rng.f() * 0.3;
                if v > bv {
                    bv = v;
                    hd = a;
                }
            }
            let bend = self.rng.sign();
            let tw = w * self.rng.r(0.85, 1.15);
            if self.tribal_grow(x, y, hd, tw, max_len, 0, bend, 0.0) {
                made += 1;
            }
        }
    }

    /// Трайбл уздовж контуру: довгий серп-хребет і «язики полум'я» назовні,
    /// усі нахилені по ходу хребта й загнуті гачком.
    fn tribal_spine(&mut self, x: f32, y: f32, hd: f32, len: f32, w: f32, bend: f32) {
        let path = self.curve(x, y, hd, len * 2.0, true, bend, 0.2);
        let n = path.len();
        let spine = |t: f32| Self::crescent(t) * 0.85;
        self.els
            .push(El::Stroke(Self::taper(&path, w, |t, _| spine(t))));
        if n < 8 {
            return;
        }
        let total: f32 = path
            .windows(2)
            .map(|p| ((p[1].0 - p[0].0).powi(2) + (p[1].1 - p[0].1).powi(2)).sqrt())
            .sum();
        let step = (total / (n - 1) as f32).max(0.5);
        let every = (len * (0.34 - 0.22 * self.spikes) / step).max(3.0);
        let mut i = every * self.rng.r(0.3, 0.8);
        while (i as usize) < n - 2 {
            let k = i as usize;
            let (px, py, ph) = path[k];
            let t = k as f32 / (n - 1) as f32;
            // Назовні — проти градієнта напрямної (він дивиться всередину).
            let mut side = match self.guide.grad(px, py) {
                Some((gx, gy)) => {
                    if -ph.sin() * -gx + ph.cos() * -gy >= 0.0 {
                        1.0
                    } else {
                        -1.0
                    }
                }
                None => self.rng.sign(),
            };
            let mut scale = 1.0;
            if self.rng.f() < 0.2 {
                side = -side;
                scale = 0.5;
            }
            let dir = ph + side * self.rng.r(0.45, 0.9);
            let fl = len
                * self.rng.r(0.35, 0.75)
                * (0.4 + 0.6 * (PI * t).sin())
                * scale
                * (0.5 + self.spikes);
            let fw = w * spine(t) * self.rng.r(0.75, 0.95) * scale.sqrt();
            if fw > 0.6 && fl > 3.0 {
                self.tribal(px, py, dir, fl, fw, 1, -side, false);
            }
            i += every * self.rng.r(0.7, 1.3);
        }
    }

    fn stroke(&mut self, style: &str, x: f32, y: f32, hd: f32) {
        let len = self.len * self.rng.r(0.7, 1.2);
        // Готичні лінії тонші за трайбл.
        let w = self.thick * 0.6 * self.rng.r(0.8, 1.2);
        let bend = self.rng.sign();
        match style {
            "tribal" if self.outline => self.tribal_spine(x, y, hd, len, w, bend),
            "tribal" => self.tribal(x, y, hd, len, w, 0, bend, true),
            "thorns" => {
                let path = self.curve(x, y, hd, len, true, bend, 0.3);
                let sw = w * 0.42;
                let stem = |t: f32| (1.0 - t).powf(0.6) * 0.8 + 0.2;
                self.els
                    .push(El::Stroke(Self::taper(&path, sw, |t, _| stem(t))));
                let step = (self.thick * 0.3).max(1.0);
                let every = ((sw * 5.0) / step).max(2.0) as usize;
                let mut side = 1.0;
                let n = path.len();
                for i in (every..n.saturating_sub(2)).step_by(every) {
                    if self.rng.f() > 0.35 + 0.65 * self.spikes {
                        continue;
                    }
                    let (tx, ty, th) = path[i];
                    let t = i as f32 / n as f32;
                    let base = sw * stem(t) * 1.05;
                    let tl = base * self.rng.r(2.8, 4.5);
                    // Шип троянди: широка основа, кінчик загнутий уперед.
                    let a = th + side * self.rng.r(0.95, 1.3);
                    let (mx, my) = (tx + a.cos() * tl * 0.5, ty + a.sin() * tl * 0.5);
                    let b = th + side * 0.45;
                    self.els.push(El::Stroke(vec![
                        Pt {
                            x: tx,
                            y: ty,
                            r: base,
                        },
                        Pt {
                            x: tx + a.cos() * tl * 0.25,
                            y: ty + a.sin() * tl * 0.25,
                            r: base * 0.7,
                        },
                        Pt {
                            x: mx,
                            y: my,
                            r: base * 0.38,
                        },
                        Pt {
                            x: mx + b.cos() * tl * 0.55,
                            y: my + b.sin() * tl * 0.55,
                            r: 0.25,
                        },
                    ]));
                    side = -side;
                }
                if self.rng.f() < self.curl {
                    let &(ex, ey, eh) = path.last().expect("path");
                    let tip = self.curve(ex, ey, eh, len * 0.35, false, bend, 2.0);
                    self.els
                        .push(El::Stroke(Self::taper(&tip, sw * 0.2, |t, _| {
                            1.0 - t * 0.9
                        })));
                }
            }
            "barbed" => {
                let path = self.curve(x, y, hd, len * 1.3, true, bend, 0.0);
                let period = w * 1.8;
                let mut acc = 0.0;
                let mut strands = [Vec::new(), Vec::new()];
                let mut last = (path[0].0, path[0].1);
                let mut next_barb = period * 1.5;
                for &(px, py, ph) in &path {
                    acc += ((px - last.0).powi(2) + (py - last.1).powi(2)).sqrt();
                    last = (px, py);
                    let (nx, ny) = (-ph.sin(), ph.cos());
                    for (k, s) in strands.iter_mut().enumerate() {
                        let o = (acc / period * TAU + k as f32 * PI).sin() * w * 0.34;
                        s.push(Pt {
                            x: px + nx * o,
                            y: py + ny * o,
                            r: w * 0.22,
                        });
                    }
                    if acc > next_barb {
                        next_barb += period * self.rng.r(2.2, 3.4);
                        // Колючка: два дроти, скручені хрестом, з гострими кінцями.
                        for a in [ph + 0.9, ph - 0.9] {
                            let l = w * 1.4;
                            self.els.push(El::Stroke(vec![
                                Pt {
                                    x: px - a.cos() * l,
                                    y: py - a.sin() * l,
                                    r: 0.3,
                                },
                                Pt {
                                    x: px - a.cos() * l * 0.4,
                                    y: py - a.sin() * l * 0.4,
                                    r: w * 0.18,
                                },
                                Pt {
                                    x: px,
                                    y: py,
                                    r: w * 0.24,
                                },
                                Pt {
                                    x: px + a.cos() * l * 0.4,
                                    y: py + a.sin() * l * 0.4,
                                    r: w * 0.18,
                                },
                                Pt {
                                    x: px + a.cos() * l,
                                    y: py + a.sin() * l,
                                    r: 0.3,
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
                let path = self.curve(x, y, hd, len, true, bend, 0.4);
                let pts = Self::taper(&path, w * 0.4, |t, _| (PI * t).sin().powf(0.45) + 0.05);
                self.els.push(El::Stroke(pts));
                let n = path.len();
                for _ in 0..(self.spikes * 3.0).round() as usize {
                    let i = (self.rng.r(0.15, 0.85) * n as f32) as usize;
                    let (bx, by, bh) = path[i.min(n - 1)];
                    let a = bh + self.rng.sign() * self.rng.r(0.4, 1.2);
                    let l = len * self.rng.r(0.12, 0.3);
                    self.els.push(El::Stroke(vec![
                        Pt {
                            x: bx,
                            y: by,
                            r: w * 0.3,
                        },
                        Pt {
                            x: bx + a.cos() * l * 0.5,
                            y: by + a.sin() * l * 0.5,
                            r: w * 0.14,
                        },
                        Pt {
                            x: bx + a.cos() * l,
                            y: by + a.sin() * l,
                            r: 0.25,
                        },
                    ]));
                }
                let &(ex, ey, _) = path.last().expect("path");
                match (self.rng.f() * 5.0) as u32 {
                    0 | 3 => self.els.push(El::Dot {
                        x: ex,
                        y: ey,
                        r: w * 0.6,
                    }),
                    1 => self.els.push(El::Ring {
                        x: ex,
                        y: ey,
                        rx: w * 1.4,
                        ry: w * 1.4,
                        rot: 0.0,
                        w: w * 0.16,
                    }),
                    _ => self.els.push(El::Star {
                        x: ex,
                        y: ey,
                        r: w * 2.4,
                        rot: 0.0,
                        tw: self.rng.f(),
                    }),
                }
            }
            "flourish" => {
                let mut path = self.curve(x, y, hd, len, true, bend, 0.0);
                // Завиток на кінці: кривизна наростає.
                let &(mut ex, mut ey, mut eh) = path.last().expect("path");
                let turn = Self::turn_at(&path, path.len() - 1, bend);
                let step = (self.thick * 0.3).max(1.0);
                let mut k = 1.0 / (len * 0.18).max(4.0);
                for _ in 0..((len * 0.6) / step) as usize {
                    eh += turn * k * step;
                    k *= 1.0 + 0.025 * step / 1.5;
                    ex += eh.cos() * step;
                    ey += eh.sin() * step;
                    path.push((ex, ey, eh));
                }
                // Широке перо під 45°: товщина залежить від напряму.
                let pts = Self::taper(&path, w * 1.1, |t, hd| {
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
                        w: w * 0.14,
                    });
                }
                for _ in 0..(self.rng.f() * 3.0) as usize {
                    let a = self.rng.r(0.0, TAU);
                    let d = r * self.rng.r(1.3, 2.5);
                    self.els.push(El::Dot {
                        x: x + a.cos() * d,
                        y: y + a.sin() * d,
                        r: w * self.rng.r(0.2, 0.45),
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
            &El::Flare { x, y, r, tw } => {
                let (x, y) = f(x, y);
                El::Flare { x, y, r, tw }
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

/// Поле відстаней усього орнаменту. Різні елементи зливаються гладким мінімумом —
/// між гілкою й тілом виростає перетинка, як у краплі рідкого металу.
/// Висота — фаска від краю, нормалі рахуються з висоти.
struct Raster {
    w: usize,
    h: usize,
    /// Відстань до краю (від'ємна всередині), у пікселях.
    d: Vec<f32>,
    id: Vec<u32>,
    cur: u32,
    /// Розмір перетинок.
    k: f32,
    cov: Vec<f32>,
    hgt: Vec<f32>,
}

const LIGHT: [f32; 3] = [-0.48, -0.66, 0.58];
const FAR: f32 = 1e9;

impl Raster {
    fn new(w: usize, h: usize, k: f32) -> Self {
        Self {
            w,
            h,
            d: vec![FAR; w * h],
            id: vec![u32::MAX; w * h],
            cur: 0,
            k: k.max(0.5),
            cov: Vec::new(),
            hgt: Vec::new(),
        }
    }

    #[inline]
    fn put(&mut self, x: usize, y: usize, dist: f32) {
        let i = y * self.w + x;
        let old = self.d[i];
        if self.id[i] == self.cur {
            self.d[i] = old.min(dist);
        } else {
            let k = self.k;
            let hh = (k - (old - dist).abs()).max(0.0) / k;
            self.d[i] = old.min(dist) - hh * hh * k * 0.25;
            self.id[i] = self.cur;
        }
    }

    /// Покриття й висота з поля відстаней. `bevel` — ширина фаски, `liquid` — «рідкі» хвилі.
    fn finish(&mut self, bevel: f32, liquid: f32, seed: f32) {
        let kb = bevel.max(1.0);
        let f = 1.0 / (kb * 1.6);
        self.cov = self.d.iter().map(|&d| (0.5 - d).clamp(0.0, 1.0)).collect();
        let w = self.w;
        // Справжня глибина злитого силуету: без складок на перетинах лез.
        let outside: Vec<bool> = self.d.iter().map(|&d| d >= 0.0).collect();
        let depth = crate::style::edt(&outside, self.w, self.h).v;
        let hgt: Vec<f32> = self
            .d
            .iter()
            .enumerate()
            .map(|(i, &d)| {
                if d >= 0.5 {
                    return 0.0;
                }
                let e = depth[i];
                let inn = if e < 2.0 { (-d).max(0.0) } else { e - 0.5 };
                let x = inn.min(kb);
                let mut h = (kb * kb - (kb - x) * (kb - x)).max(0.0).sqrt();
                if liquid > 0.0 {
                    let (px, py) = ((i % w) as f32 * f, (i / w) as f32 * f);
                    let wav = (px * 1.3 + (py * 0.9 + seed).sin() * 1.7).sin()
                        * (py * 1.1 + (px * 0.7 - seed).sin() * 1.9).sin();
                    h += liquid * kb * 0.35 * wav * smoothstep(0.0, kb * 1.5, inn);
                }
                h
            })
            .collect();
        let br = (kb * 0.2).round().clamp(1.0, 6.0) as u32;
        self.hgt = crate::util::box_blur(
            &crate::util::box_blur(&hgt, self.w as u32, self.h as u32, br),
            self.w as u32,
            self.h as u32,
            br,
        );
    }

    /// Нормаль поверхні з карти висоти.
    fn normal(&self, x: usize, y: usize) -> [f32; 3] {
        let at = |xx: usize, yy: usize| self.hgt[yy * self.w + xx];
        let (xl, xr) = (x.saturating_sub(1), (x + 1).min(self.w - 1));
        let (yu, yd) = (y.saturating_sub(1), (y + 1).min(self.h - 1));
        let gx = (at(xr, y) - at(xl, y)) / (xr - xl).max(1) as f32;
        let gy = (at(x, yd) - at(x, yu)) / (yd - yu).max(1) as f32;
        let l = (gx * gx + gy * gy + 1.0).sqrt();
        [-gx / l, -gy / l, 1.0 / l]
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
        let reach = self.k + 1.0;
        let rm = a.r.max(b.r) + reach;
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
        for y in y0..y1 {
            for x in x0..x1 {
                let (qx, qy) = (x as f32 + 0.5 - a.x, y as f32 + 0.5 - a.y);
                let t = ((qx * dx + qy * dy) / l2).clamp(0.0, 1.0);
                let r = a.r + (b.r - a.r) * t;
                let (ex, ey) = (qx - dx * t, qy - dy * t);
                let d = (ex * ex + ey * ey).sqrt() - r;
                if d < reach {
                    self.put(x, y, d);
                }
            }
        }
    }

    fn star(&mut self, cx: f32, cy: f32, r: f32, rot: f32) {
        if r < 0.5 {
            return;
        }
        let m = r + self.k + 1.0;
        let Some((x0, y0, x1, y1)) = self.bbox(cx - m, cy - m, cx + m, cy + m) else {
            return;
        };
        let (s, c) = rot.sin_cos();
        for y in y0..y1 {
            for x in x0..x1 {
                let (dx, dy) = ((x as f32 + 0.5 - cx) / r, (y as f32 + 0.5 - cy) / r);
                let (u, v) = (dx * c + dy * s, -dx * s + dy * c);
                let q = (u.abs().powf(2.0 / 3.0) + v.abs().powf(2.0 / 3.0)).powf(1.5);
                // Астроїда: промені тонкі, тож відстань стиснута.
                let d = (q - 1.0) * r * 0.3;
                if d < self.k {
                    self.put(x, y, d);
                }
            }
        }
    }

    fn ring(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, rot: f32, w: f32) {
        let w = w.max(0.6);
        let m = rx.max(ry) + w + self.k + 1.0;
        let Some((x0, y0, x1, y1)) = self.bbox(cx - m, cy - m, cx + m, cy + m) else {
            return;
        };
        let (s, c) = rot.sin_cos();
        for y in y0..y1 {
            for x in x0..x1 {
                let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                let (u, v) = (dx * c + dy * s, -dx * s + dy * c);
                let e = ((u / rx).powi(2) + (v / ry).powi(2)).sqrt();
                let d = ((e - 1.0) * rx.min(ry)).abs() - w;
                if d < self.k + 1.0 {
                    self.put(x, y, d);
                }
            }
        }
    }

    fn dot(&mut self, cx: f32, cy: f32, r: f32) {
        let r = r.max(0.6);
        let m = r + self.k + 1.0;
        let Some((x0, y0, x1, y1)) = self.bbox(cx - m, cy - m, cx + m, cy + m) else {
            return;
        };
        for y in y0..y1 {
            for x in x0..x1 {
                let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                let d = (dx * dx + dy * dy).sqrt() - r;
                if d < self.k + 1.0 {
                    self.put(x, y, d);
                }
            }
        }
    }
}

/// Хромове оточення: світле небо над горизонтом, темна смуга під ним, тьмяна земля.
/// `e` — висота відбитого променя (−1 земля, 0 горизонт, 1 зеніт).
fn chrome_env(e: f32) -> [f32; 3] {
    const STOPS: [(f32, [f32; 3]); 10] = [
        (-1.0, [0.1, 0.1, 0.11]),
        (-0.6, [0.36, 0.36, 0.38]),
        (-0.25, [0.07, 0.07, 0.08]),
        (-0.04, [0.015, 0.015, 0.02]),
        (0.04, [0.88, 0.89, 0.92]),
        (0.22, [0.42, 0.43, 0.46]),
        (0.45, [0.1, 0.1, 0.11]),
        (0.62, [0.55, 0.56, 0.6]),
        (0.8, [0.97, 0.97, 1.0]),
        (1.0, [0.7, 0.71, 0.75]),
    ];
    let e = e.clamp(-1.0, 1.0);
    for p in STOPS.windows(2) {
        let ((a, ca), (b, cb)) = (p[0], p[1]);
        if e <= b {
            return mix3(ca, cb, (e - a) / (b - a));
        }
    }
    STOPS[STOPS.len() - 1].1
}

/// Напівшлях світла й погляду — для дзеркального відблиску.
const HALF: [f32; 3] = [-0.2685, -0.3692, 0.8897];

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
        // Текст не віддзеркалюємо — інакше він перестане читатись.
        let sym = if p.text("guide") == "text" {
            "none"
        } else {
            p.text("symmetry")
        };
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
            thick: side * (0.003 + 0.06 * (p.num("thickness") / 100.0) as f32),
            curl: (p.num("curl") / 100.0) as f32,
            spikes: (p.num("spikes") / 100.0) as f32,
            outline: false,
            sym,
            occ: vec![1e6; guide.gw * guide.gh],
            cx,
            cy,
            els: Vec::new(),
        };
        // Тонка форма (літери, лінії ескізу) — тонші штрихи.
        let raw_thick = gn.thick;
        gn.thick = gn.thick.min(guide.feat * 0.3).max(1.0);
        let per = match sym {
            "quad" => 0.3,
            "radial" => 0.22,
            "mirror" => 0.55,
            _ => 1.0,
        };
        // Менше, але виразніших штрихів: трайбл сам розгалужується.
        let dense = match style {
            "tribal" => 1.0,
            "barbed" => 0.8,
            "thorns" | "flourish" => 1.3,
            "sigil" | "mixed" => 1.6,
            _ => 3.0,
        };
        let n = ((3.0 + 0.3 * p.num("amount") as f32) * dense * per)
            .round()
            .max(1.0) as usize;
        const STYLE_MIX: [&str; 5] = ["tribal", "thorns", "sigil", "flourish", "sparkles"];
        let grown = matches!(style, "tribal" | "mixed");
        if grown {
            // Трайбл заповнює форму: стовбури ростуть, поки є вільне місце.
            let trunks = ((2.0 + 0.15 * p.num("amount") as f32) * per * 2.0)
                .round()
                .max(1.0) as usize;
            let (tw, tl) = (gn.thick, gn.len * 2.5);
            gn.outline = follow == "outline";
            // Вузька форма — леза по скелету, решту місця доростить заповнення.
            if guide.feat < raw_thick * 7.0 && follow != "outline" {
                gn.skeleton_fill(raw_thick);
            }
            gn.tribal_fill(trunks, tw, tl);
            // Контурний прохід — лише для широких форм: у вузьких (літери, лінії)
            // він дає дрібні уламки.
            if follow == "both" && guide.feat > tw * 10.0 {
                gn.outline = true;
                gn.tribal_fill(trunks / 2 + 1, tw * 0.7, tl * 0.6);
            }
            if style == "mixed" {
                // Спалахи-зірочки біля кінчиків лез.
                let tips: Vec<(f32, f32)> = gn
                    .els
                    .iter()
                    .filter_map(|e| match e {
                        El::Stroke(p) if p.len() > 4 => p.last().map(|q| (q.x, q.y)),
                        _ => None,
                    })
                    .collect();
                let k = ((2.0 + gn.spikes * 4.0) * per * 2.0).round() as usize;
                for _ in 0..k.min(tips.len()) {
                    let (x, y) = tips[(gn.rng.f() * tips.len() as f32) as usize % tips.len()];
                    let r = gn.thick * gn.rng.r(2.5, 5.0);
                    let a = gn.rng.r(0.0, TAU);
                    gn.els.push(El::Flare {
                        x: x + a.cos() * r * 0.5,
                        y: y + a.sin() * r * 0.5,
                        r,
                        tw: gn.rng.f(),
                    });
                }
            }
        }
        for i in 0..if grown { 0 } else { n } {
            let outline = match follow {
                "fill" => false,
                "outline" => true,
                _ => i % 2 == 1,
            };
            gn.outline = outline;
            // Насінина: біля краю (контур) або глибше всередині форми (заливка).
            let mut found: Option<(f32, f32, f32)> = None;
            let mut tries = 0;
            for _ in 0..120 {
                let (x, y) = (gn.rng.r(0.0, wf), gn.rng.r(0.0, hf));
                if !gn.in_sector(x, y, 0.0) {
                    continue;
                }
                let s = guide.s(x, y);
                let ok = if outline {
                    (0.3..0.7).contains(&s)
                } else {
                    guide.m(x, y) > 0.5
                };
                if !ok {
                    continue;
                }
                let score = if outline { 0.0 } else { s } + gn.rng.r(0.0, 0.3);
                if found.is_none_or(|f| score > f.2) {
                    found = Some((x, y, score));
                }
                tries += 1;
                if outline || tries >= 6 {
                    break;
                }
            }
            let Some((x, y, _)) = found else {
                continue;
            };
            // Напрям: уздовж контуру або від центру назовні — штрихи «розходяться».
            let hd = match (outline, guide.grad(x, y)) {
                (true, Some((gx, gy))) => gx.atan2(-gy) + if gn.rng.f() < 0.5 { PI } else { 0.0 },
                _ => {
                    let (dx, dy) = (x - cx, y - cy);
                    if dx * dx + dy * dy > (side * 0.03).powi(2) {
                        dy.atan2(dx) + gn.rng.r(-0.8, 0.8)
                    } else {
                        gn.rng.r(0.0, TAU)
                    }
                }
            };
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
        // Тонкі готичні лінії не мають розпливатись — їм злиття слабше.
        let melt = (p.num("melt") / 100.0) as f32
            * match style {
                "tribal" | "mixed" => 1.0,
                "flourish" => 0.5,
                _ => 0.25,
            };
        let mut ras = Raster::new(wu, hu, gn.thick * pulse * (0.1 + 1.2 * melt));
        let twinkle = anim == "twinkle";
        for (idx, e) in els.iter().enumerate() {
            ras.cur = idx as u32;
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
                El::Flare { .. } => {}
            }
        }
        ras.finish(
            gn.thick * pulse * 1.4,
            (p.num("liquid") / 100.0) as f32,
            (seed % 1000) as f32 * 0.37,
        );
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
            let n = ras.normal(x, y);
            let sh = (n[0] * LIGHT[0] + n[1] * LIGHT[1] + n[2] * LIGHT[2]).max(0.0);
            let edge = 1.0 - n[2];
            let hv = HALF;
            let spec = (n[0] * hv[0] + n[1] * hv[1] + n[2] * hv[2])
                .max(0.0)
                .powi(60);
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
                    // Відбитий промінь; «верх» оточення трохи нахилений, як і світло.
                    let (rx, ry) = (2.0 * n[2] * n[0], 2.0 * n[2] * n[1]);
                    let e = -(rx * 0.4 + ry * 0.92) + 0.18;
                    let ch = chrome_env(e);
                    // Темний обідок тримає силует на світлому тлі.
                    let rim = 0.45 + 0.55 * smoothstep(0.03, 0.22, n[2]);
                    let t = mix3([1.0; 3], tint, if cmode == "white" { 0.0 } else { 0.65 });
                    [
                        ch[0] * t[0] * rim + spec * 1.2,
                        ch[1] * t[1] * rim + spec * 1.2,
                        ch[2] * t[2] * rim + spec * 1.2,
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
        let flares: Vec<(f32, f32, f32)> = els
            .iter()
            .filter_map(|e| match *e {
                El::Flare { x, y, r, tw } => {
                    let s = if twinkle {
                        0.3 + 0.7 * (0.5 + 0.5 * (TAU * (ctx.phase * k + tw)).sin())
                    } else {
                        1.0
                    };
                    Some((x, y, r * s * pulse))
                }
                _ => None,
            })
            .collect();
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
            // Спалахи: тонкий хрест променів і м'яке ядро.
            for &(fx, fy, r) in &flares {
                let (dx, dy) = ((x as f32 + 0.5 - fx).abs(), (y as f32 + 0.5 - fy).abs());
                if dx > r || dy > r {
                    continue;
                }
                let ray =
                    |a: f32, b: f32| (1.0 - a / r).powi(4) * (-(b / (r * 0.035)).powi(2)).exp();
                let d2 = (dx * dx + dy * dy) / (r * r);
                let v = ray(dx, dy) + ray(dy, dx) + (-d2 / 0.006).exp() + 0.25 * (-d2 / 0.05).exp();
                for ch in &mut o {
                    *ch = 1.0 - (1.0 - ch.clamp(0.0, 1.0)) * (1.0 - v.min(1.0));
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
