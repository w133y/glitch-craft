//! Y2K / gothic ornaments: a squiggle generator along a guide shape.
//!
//! The guide (wings, halo, crown, horns, frame, corners, a library shape, text,
//! photo brightness or your own sketch from a file) becomes a mask. Strokes grow inside
//! it or along its outline, steered by the gradient of the blurred mask; the style sets the
//! stroke profile (tribal, spikes, barbed wire, sigil, gothic flourish, sparkles).
//! Motion is only a sheen/pulse/twinkle: the shape itself does not depend on the phase.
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
    "image", "file", "path",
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
        dropdown("guide", "Guide Shape", GUIDES, "center"),
        dropdown("guideShape", "Shape", GUIDE_SHAPES, "heart"),
        text("guideText", "Text", "Y2K", 16, false),
        file("guideFile", "Sketch", FileKind::Image),
        // A pen path (see [`encode_guide_path`]); filled by the Pen tool button.
        text("guidePath", "Pen Path", "", 40_000, false),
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
            &["mirror", "none", "quad", "radial", "kaleido"],
            "mirror",
        ),
        slider("copies", "Copies", 2.0, 16.0, 1.0, 6.0),
        slider("amount", "Amount", 1.0, 100.0, 1.0, 40.0),
        slider("length", "Stroke Length", 5.0, 100.0, 1.0, 45.0),
        slider("thickness", "Thickness", 1.0, 100.0, 1.0, 50.0),
        slider("curl", "Curl", 0.0, 100.0, 1.0, 50.0),
        slider("spikes", "Spikes", 0.0, 100.0, 1.0, 50.0),
        slider("variant", "Variant", 0.0, 99.0, 1.0, 0.0),
        slider("melt", "Melt", 0.0, 100.0, 1.0, 60.0),
        slider("liquid", "Liquid", 0.0, 100.0, 1.0, 0.0),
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
        slider("speed", "Speed", -5.0, 6.0, 1.0, 1.0),
        dropdown(
            "background",
            "Background",
            &["photo", "dimmed", "black", "white"],
            "photo",
        ),
    ],
};

/// Which settings to show for the chosen guide.
pub fn ornament_control_shown(control: &str, p: &ParamMap) -> bool {
    let g = p.text("guide");
    match control {
        "guideShape" => g == "shape",
        "guideText" => g == "text",
        "guideFile" => g == "file",
        "guidePath" => false,
        "guideSize" => g != "path",
        "threshold" | "invert" => g == "image" || g == "file",
        "symmetry" => g != "text",
        "copies" => g != "text" && matches!(p.text("symmetry"), "radial" | "kaleido"),
        "guideX" | "guideY" => {
            !matches!(g, "sides" | "frame" | "corners" | "image" | "file" | "path")
        }
        "speed" => p.text("animation") != "none",
        _ => true,
    }
}

// ---------- Randomness ----------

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

// ---------- Guide ----------

/// The guide mask on a reduced-resolution grid and its blurred version.
struct Guide {
    gw: usize,
    gh: usize,
    g: f32,
    m: Vec<f32>,
    s: Vec<f32>,
    /// The average shape width in frame pixels (4 × the average depth).
    feat: f32,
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
    /// The mask in frame pixels.
    fn m(&self, x: f32, y: f32) -> f32 {
        Self::at(&self.m, self.gw, self.gh, x * self.g, y * self.g)
    }
    fn s(&self, x: f32, y: f32) -> f32 {
        Self::at(&self.s, self.gw, self.gh, x * self.g, y * self.g)
    }
    /// The normalised gradient of the blurred mask (points into the shape).
    fn grad(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        let e = 1.0 / self.g;
        let gx = self.s(x + e, y) - self.s(x - e, y);
        let gy = self.s(x, y + e) - self.s(x, y - e);
        let l = (gx * gx + gy * gy).sqrt();
        (l > 1e-4).then_some((gx / l, gy / l))
    }
}

/// Distance functions of the guides in coordinates (u right, v up), unit — the radius.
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

/// Cache of guide sketches from files.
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
            // Light paper — a dark shape; a dark background — a light shape.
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

/// Guide text: monospace glyphs fitted to the frame width.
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

/// Morphological closing: fills the gaps and hatching of a sketch so the skeleton
/// and the shape width do not fall apart into fibres.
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

/// The symmetry centre and the guide mask.
/// The path for the Path guide: `c` / `o` (closed or not), then points `x,y` as frame
/// fractions separated by `;`. Long polylines are thinned to ~2000 points.
pub fn encode_guide_path(line: &[[f32; 2]], closed: bool, w: f32, h: f32) -> String {
    let step = line.len().div_ceil(2000).max(1);
    let mut s = String::from(if closed { "c" } else { "o" });
    for q in line.iter().step_by(step) {
        s.push_str(&format!(
            ";{:.4},{:.4}",
            q[0] / w.max(1.0),
            q[1] / h.max(1.0)
        ));
    }
    s
}

/// The inverse of [`encode_guide_path`]: points in `gw × gh` grid pixels.
fn decode_guide_path(s: &str, gw: f32, gh: f32) -> Option<(Vec<[f32; 2]>, bool)> {
    let mut parts = s.split(';');
    let closed = match parts.next()? {
        "c" => true,
        "o" => false,
        _ => return None,
    };
    let pts: Vec<[f32; 2]> = parts
        .filter_map(|p| {
            let (x, y) = p.split_once(',')?;
            let (x, y) = (x.trim().parse::<f32>().ok()?, y.trim().parse::<f32>().ok()?);
            (x.is_finite() && y.is_finite()).then_some([x * gw, y * gh])
        })
        .collect();
    (pts.len() >= 2).then_some((pts, closed))
}

fn build_guide(p: &ParamMap, src: &Src, w: f32, h: f32) -> (Guide, (f32, f32)) {
    let g = (360.0 / w.max(h)).min(1.0);
    let (gw, gh) = (
        ((w * g).round() as usize).max(2),
        ((h * g).round() as usize).max(2),
    );
    let kind = p.text("guide");
    let size = (p.num("guideSize") / 100.0) as f32;
    let free = !matches!(
        kind,
        "sides" | "frame" | "corners" | "image" | "file" | "path"
    );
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
            // The monospace font is thin — make the letters bolder.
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
        "path" => match decode_guide_path(p.text("guidePath"), gw as f32, gh as f32) {
            Some((pts, true)) if pts.len() >= 3 => {
                gc_core::path::coverage(&pts, gw as u32, gh as u32)
            }
            Some((pts, _)) => {
                // An open path — a band along the line.
                let band = gw.max(gh) as f32 * 0.035 * size;
                gc_core::path::stroke_coverage(&pts, false, band, (0, 0, gw as u32, gh as u32))
            }
            None => vec![0.0; gw * gh],
        },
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
    // Distance to the edge (3-4 chamfer), in cells.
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
    // Shape width: for a band of width W the average depth is W/4. Robust to jagged
    // sketch edges (unlike area/perimeter).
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
        },
        (cx, cy),
    )
}

/// The mask skeleton (Zhang–Suen thinning) and its branches: polylines between ends
/// and junctions. Returns (points in grid cells, a needle end at the start,
/// a needle end at the end).
/// A polyline.
type Line = Vec<(f32, f32)>;

/// A skeleton branch: points and whether its start / end is a free end.
type Branch = (Line, bool, bool);

fn skeleton_paths(m: &[f32], gw: usize, gh: usize) -> Vec<Branch> {
    let mut b: Vec<bool> = m.iter().map(|&v| v > 0.5).collect();
    let at = |b: &[bool], x: i64, y: i64| -> bool {
        x >= 0 && y >= 0 && x < gw as i64 && y < gh as i64 && b[y as usize * gw + x as usize]
    };
    // Neighbours P2..P9 clockwise, starting from the top.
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
    // Steps on diagonals: a pixel is redundant if its neighbours are connected without it
    // (8-connectivity, orthogonal neighbours across a corner are adjacent too).
    for _ in 0..2 {
        for y in 0..gh as i64 {
            for x in 0..gw as i64 {
                if !at(&b, x, y) {
                    continue;
                }
                let p: Vec<bool> = N8.iter().map(|&(dx, dy)| at(&b, x + dx, y + dy)).collect();
                let cnt = p.iter().filter(|&&v| v).count();
                if cnt < 2 {
                    continue;
                }
                let mut comp = [usize::MAX; 8];
                let mut nc = 0;
                for s0 in 0..8 {
                    if !p[s0] || comp[s0] != usize::MAX {
                        continue;
                    }
                    let mut st = vec![s0];
                    comp[s0] = nc;
                    while let Some(k) = st.pop() {
                        let mut adj = vec![(k + 1) % 8, (k + 7) % 8];
                        if k % 2 == 0 {
                            adj.push((k + 2) % 8);
                            adj.push((k + 6) % 8);
                        }
                        for j in adj {
                            if p[j] && comp[j] == usize::MAX {
                                comp[j] = nc;
                                st.push(j);
                            }
                        }
                    }
                    nc += 1;
                }
                if nc == 1 && cnt <= 3 {
                    b[y as usize * gw + x as usize] = false;
                }
            }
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
    let pt = |i: usize| ((i % gw) as f32 + 0.5, (i / gw) as f32 + 0.5);
    // Adjacent node pixels (steps, forks) — one node at their centre.
    let mut cl = vec![usize::MAX; gw * gh];
    let mut cen: Vec<(f32, f32)> = Vec::new();
    for i in 0..gw * gh {
        if !b[i] || !node(i) || cl[i] != usize::MAX {
            continue;
        }
        let id = cen.len();
        let (mut sx, mut sy, mut c) = (0.0, 0.0, 0.0);
        let mut st = vec![i];
        cl[i] = id;
        while let Some(j) = st.pop() {
            let (x, y) = pt(j);
            sx += x;
            sy += y;
            c += 1.0;
            for q in nb(j) {
                if node(q) && cl[q] == usize::MAX {
                    cl[q] = id;
                    st.push(q);
                }
            }
        }
        cen.push((sx / c, sy / c));
    }
    let mut ends = vec![0usize; cen.len()];
    let mut seen = vec![false; gw * gh];
    let mut raw: Vec<(Line, usize, usize)> = Vec::new();
    for i in 0..gw * gh {
        if cl[i] == usize::MAX {
            continue;
        }
        for q in nb(i) {
            if node(q) || seen[q] {
                continue;
            }
            // From a node through simple pixels to the next node.
            let mut path = vec![cen[cl[i]], pt(q)];
            seen[q] = true;
            let (mut prev, mut cur) = (i, q);
            let mut end = usize::MAX;
            loop {
                let nx = nb(cur);
                if let Some(&j) = nx.iter().find(|&&j| {
                    node(j) && j != prev && !(path.len() == 2 && cl[j] == cl[i] && j == i)
                }) {
                    end = cl[j];
                    path.push(cen[end]);
                    break;
                }
                let Some(&j) = nx.iter().find(|&&j| j != prev && !seen[j] && !node(j)) else {
                    break;
                };
                seen[j] = true;
                path.push(pt(j));
                prev = cur;
                cur = j;
            }
            let a = cl[i];
            ends[a] += 1;
            if end != usize::MAX {
                ends[end] += 1;
            }
            raw.push((path, a, end));
        }
    }
    let mut out: Vec<Branch> = raw
        .into_iter()
        .map(|(p, a, e)| {
            let t0 = ends[a] == 1;
            let t1 = e != usize::MAX && ends[e] == 1;
            (p, t0, t1)
        })
        .collect();
    // Single nodes without branches (dots) and closed loops without junctions.
    for i in 0..gw * gh {
        if b[i]
            && !seen[i]
            && !node(i)
            && let Some(&q) = nb(i).iter().find(|&&q| !seen[q])
        {
            seen[i] = true;
            let mut path = vec![pt(i)];
            let (mut prev, mut cur) = (i, q);
            loop {
                seen[cur] = true;
                path.push(pt(cur));
                let Some(&j) = nb(cur).iter().find(|&&j| j != prev && !seen[j]) else {
                    break;
                };
                prev = cur;
                cur = j;
            }
            path.push(pt(i));
            out.push((path, false, false));
        }
    }
    out
}

/// Remove short dead-end spurs from the skeleton graph and join branches at nodes
/// where two remain. Returns the lines and whether their ends are points (dead ends).
fn prune_merge(mut paths: Vec<Vec<(f32, f32)>>, near: f32, spur: f32) -> Vec<Branch> {
    let plen = |p: &[(f32, f32)]| -> f32 {
        p.windows(2)
            .map(|q| ((q[1].0 - q[0].0).powi(2) + (q[1].1 - q[0].1).powi(2)).sqrt())
            .sum()
    };
    let close = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() < near && (a.1 - b.1).abs() < near;
    // How many line ends meet near a point.
    let deg = |paths: &[Vec<(f32, f32)>], q: (f32, f32)| -> usize {
        paths
            .iter()
            .map(|p| close(p[0], q) as usize + close(p[p.len() - 1], q) as usize)
            .sum()
    };
    paths.retain(|p| p.len() >= 2);
    for _ in 0..64 {
        let mut changed = false;
        // Spurs: short lines with a dead end attached to a node.
        let snapshot = paths.clone();
        let before = paths.len();
        paths.retain(|p| {
            let (a, b) = (p[0], p[p.len() - 1]);
            let (da, db) = (deg(&snapshot, a), deg(&snapshot, b));
            let dead = (da == 1) != (db == 1);
            let tiny_loop = close(a, b) && plen(p) < spur;
            !(dead && plen(p) < spur) && !tiny_loop
        });
        changed |= paths.len() != before;
        // Joining at degree-2 nodes.
        'outer: for i in 0..paths.len() {
            for end_i in [false, true] {
                let q = if end_i {
                    paths[i][paths[i].len() - 1]
                } else {
                    paths[i][0]
                };
                if deg(&paths, q) != 2 {
                    continue;
                }
                for j in 0..paths.len() {
                    if j == i {
                        continue;
                    }
                    let (s0, s1) = (
                        close(paths[j][0], q),
                        close(paths[j][paths[j].len() - 1], q),
                    );
                    if !s0 && !s1 {
                        continue;
                    }
                    let mut a = paths[i].clone();
                    let mut b = paths[j].clone();
                    if !end_i {
                        a.reverse();
                    }
                    if s1 {
                        b.reverse();
                    }
                    a.extend(b.into_iter().skip(1));
                    let (hi, lo) = (i.max(j), i.min(j));
                    paths.remove(hi);
                    paths.remove(lo);
                    paths.push(a);
                    changed = true;
                    break 'outer;
                }
            }
        }
        if !changed {
            break;
        }
    }
    let snapshot = paths.clone();
    paths
        .into_iter()
        .map(|p| {
            let (a, b) = (p[0], p[p.len() - 1]);
            let closed = close(a, b) && p.len() > 3;
            let t0 = !closed && deg(&snapshot, a) == 1;
            let t1 = !closed && deg(&snapshot, b) == 1;
            (p, t0, t1)
        })
        .collect()
}

// ---------- Generation ----------

/// A stroke point: coordinates and half thickness.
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
    /// A star-shaped light flash (not metal).
    Flare {
        x: f32,
        y: f32,
        r: f32,
        tw: f32,
    },
}

impl El {
    /// The middle and the reach (radius) of the element.
    fn bounds(&self) -> (f32, f32, f32) {
        match self {
            El::Stroke(pts) => {
                let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
                for p in pts {
                    (x0, y0) = (x0.min(p.x - p.r), y0.min(p.y - p.r));
                    (x1, y1) = (x1.max(p.x + p.r), y1.max(p.y + p.r));
                }
                if pts.is_empty() {
                    return (0.0, 0.0, 0.0);
                }
                (
                    (x0 + x1) * 0.5,
                    (y0 + y1) * 0.5,
                    (x1 - x0).hypot(y1 - y0) * 0.5,
                )
            }
            &El::Star { x, y, r, .. } | &El::Dot { x, y, r } | &El::Flare { x, y, r, .. } => {
                (x, y, r)
            }
            &El::Ring {
                x, y, rx, ry, w, ..
            } => (x, y, rx.max(ry) + w),
        }
    }

    /// Element `i` as edited when taken apart (moved, resized about its middle); `None` —
    /// hidden. Where it is drawn is noted for picking.
    fn edited(self, i: u32, ctx: &EffectCtx, w: f32, h: f32) -> Option<El> {
        let m = ctx.object(i, w, h)?;
        let (cx, cy, reach) = self.bounds();
        let s = m.scale;
        let at = |x: f32, y: f32| (cx + (x - cx) * s + m.dx, cy + (y - cy) * s + m.dy);
        ctx.mark(i, cx + m.dx, cy + m.dy, reach * s);
        if s == 1.0 && m.dx == 0.0 && m.dy == 0.0 {
            return Some(self);
        }
        Some(match self {
            El::Stroke(pts) => El::Stroke(
                pts.into_iter()
                    .map(|p| {
                        let (x, y) = at(p.x, p.y);
                        Pt { x, y, r: p.r * s }
                    })
                    .collect(),
            ),
            El::Star { x, y, r, rot, tw } => {
                let (x, y) = at(x, y);
                El::Star {
                    x,
                    y,
                    r: r * s,
                    rot,
                    tw,
                }
            }
            El::Ring {
                x,
                y,
                rx,
                ry,
                rot,
                w,
            } => {
                let (x, y) = at(x, y);
                El::Ring {
                    x,
                    y,
                    rx: rx * s,
                    ry: ry * s,
                    rot,
                    w: w * s,
                }
            }
            El::Dot { x, y, r } => {
                let (x, y) = at(x, y);
                El::Dot { x, y, r: r * s }
            }
            El::Flare { x, y, r, tw } => {
                let (x, y) = at(x, y);
                El::Flare { x, y, r: r * s, tw }
            }
        })
    }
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
    /// A narrow shape: details may go slightly past the edge.
    slack: bool,
    sym: &'a str,
    /// Number of copies for radial symmetry and the kaleidoscope.
    nsym: usize,
    /// Occupied space: distance to the drawn blades on the guide grid.
    occ: Vec<f32>,
    cx: f32,
    cy: f32,
    els: Vec<El>,
}

impl Gen<'_> {
    /// The sector where strokes grow (symmetry gives the rest); `m` — a margin past the axis.
    fn in_sector(&self, x: f32, y: f32, m: f32) -> bool {
        let (cx, cy) = (self.cx, self.cy);
        match self.sym {
            "mirror" => x <= cx + m,
            "quad" => x <= cx + m && y <= cy + m,
            "radial" | "kaleido" => {
                let d = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt().max(1.0);
                let e = (m / d).min(0.5);
                let a = (y - cy).atan2(x - cx);
                let a = if a < -e { a + TAU } else { a };
                let span = if self.sym == "kaleido" { PI } else { TAU };
                a < span / self.nsym as f32 + e
            }
            _ => true,
        }
    }

    /// A smooth curve (clothoid): curvature of a constant or changing sign + a hook at the tip.
    /// `bend` — which way it bends (±1), `hook` — how much the tip curls.
    /// `steer` — keep to the shape (inside or along the outline).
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
        // Some curves are S-shaped: the curvature changes sign in the middle.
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
            // Past the symmetry axis the mirrored copy draws: strokes meet there.
            if steer && i > 2 && !self.in_sector(x, y, self.thick * 0.4) {
                break;
            }
        }
        out
    }

    /// A tapered stroke: thickness profile `prof(t, direction)`.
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

    /// Blade: a round base, widest at one fifth, a needle at the end.
    fn blade(t: f32) -> f32 {
        if t < 0.2 {
            0.62 + 0.38 * (t / 0.2 * PI * 0.5).sin()
        } else {
            ((1.0 - t) / 0.8).powf(1.3)
        }
    }

    /// Crescent: sharp at both ends.
    fn crescent(t: f32) -> f32 {
        (PI * t).sin().powf(0.7) * (1.0 - 0.4 * t) * 1.2
    }

    /// The curve direction at point `i`: +1 — turns clockwise, −1 — anticlockwise.
    fn turn_at(path: &[(f32, f32, f32)], i: usize, fallback: f32) -> f32 {
        let (a, b) = (
            path[i.saturating_sub(1)].2,
            path[(i + 1).min(path.len() - 1)].2,
        );
        let d = (b - a + PI).rem_euclid(TAU) - PI;
        if d.abs() > 1e-4 { d.signum() } else { fallback }
    }

    /// Tribal: a blade from whose convex side smaller blades branch off tangentially.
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
            // Mostly from the convex side, like real tribals.
            let side = if self.rng.f() < 0.8 { -ks } else { ks };
            let dir = bh + side * self.rng.r(0.35, 0.8);
            let cw = w * prof(t) * self.rng.r(0.6, 0.8);
            let cl = len * self.rng.r(0.3, 0.5) * (1.0 - 0.45 * t);
            if cw < 0.6 || cl < 3.0 {
                continue;
            }
            // The branch curls back towards the parent's direction — a "forward hook".
            self.tribal(bx, by, dir, cl, cw, depth + 1, -side, false);
        }
    }

    // ---------- Tribal that fills the shape ----------

    /// Free space (to the nearest already drawn blade), frame pixels.
    fn occ_at(&self, x: f32, y: f32) -> f32 {
        let g = self.guide.g;
        let (gx, gy) = (x * g, y * g);
        if gx < 0.0 || gy < 0.0 || gx >= self.guide.gw as f32 || gy >= self.guide.gh as f32 {
            return 0.0;
        }
        Guide::at(&self.occ, self.guide.gw, self.guide.gh, gx, gy) / g
    }

    /// Where it may grow: inside the shape or in a band along its edge.
    fn region(&self, x: f32, y: f32) -> f32 {
        if self.outline {
            (1.0 - (self.guide.s(x, y) - 0.5).abs() * 3.5).clamp(0.0, 1.0)
        } else {
            self.guide.m(x, y)
        }
    }

    /// Mark a blade as occupied (the distance field on the guide grid).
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

    /// A narrow shape (letters, sketch lines): blades run along its skeleton,
    /// free ends become points, each blade gets branches and hooks.
    fn skeleton_fill(&mut self, w: f32) {
        let (gw, gh, g) = (self.guide.gw, self.guide.gh, self.guide.g);
        let spur = self.guide.feat * 0.6;
        let paths: Vec<Vec<(f32, f32)>> = skeleton_paths(&self.guide.m, gw, gh)
            .into_iter()
            .map(|(raw, _, _)| raw.iter().map(|&(x, y)| (x / g, y / g)).collect())
            .collect();
        let kept = prune_merge(paths, 0.4 / g, spur);
        for (pts, tip0, tip1) in kept {
            // Only its own sector: symmetry draws the rest past the axis (the ends there are not needles).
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
                let mut path: Vec<(f32, f32)> = run;
                for _ in 0..12 {
                    let prev = path.clone();
                    for i in 1..path.len() - 1 {
                        path[i].0 = (prev[i - 1].0 + 2.0 * prev[i].0 + prev[i + 1].0) * 0.25;
                        path[i].1 = (prev[i - 1].1 + 2.0 * prev[i].1 + prev[i + 1].1) * 0.25;
                    }
                }
                // The free stroke ends leave the letter as a long curled needle —
                // the letter itself becomes a blade.
                let ext = w * (3.0 + 5.0 * self.spikes);
                if t0 {
                    let bend = self.rng.r(-0.35, 0.35);
                    let mut tip = Self::needle(&path, false, ext, bend);
                    tip.reverse();
                    tip.extend_from_slice(&path);
                    path = tip;
                }
                if t1 {
                    let bend = self.rng.r(-0.35, 0.35);
                    let tip = Self::needle(&path, true, ext, bend);
                    path.extend(tip);
                }
                let mut acc = vec![0.0f32];
                for p in path.windows(2) {
                    let d = ((p[1].0 - p[0].0).powi(2) + (p[1].1 - p[0].1).powi(2)).sqrt();
                    acc.push(acc[acc.len() - 1] + d);
                }
                let total = acc[acc.len() - 1].max(1e-3);
                let taper_len = (total * 0.45).min(w * 9.0).max(1.0);
                let pts: Vec<Pt> = path
                    .iter()
                    .zip(&acc)
                    .map(|(&(x, y), &s)| {
                        // The blade's belly: the stroke is a bit thicker in the middle.
                        let mut r = w * (0.85 + 0.3 * (PI * s / total).sin());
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
                self.els.push(El::Stroke(pts.clone()));
                let bend = self.rng.sign();
                self.branch_out(&pts, 0, bend);
                self.sprout(&pts, bend);
            }
        }
    }

    /// Extending the path past the end (`end`) or the start: `len` along the tangent
    /// gradually bending by `bend` radians. Without the first (shared) point.
    fn needle(path: &[(f32, f32)], end: bool, len: f32, bend: f32) -> Vec<(f32, f32)> {
        let n = path.len();
        let k = (n / 6).clamp(1, n - 1);
        let (a, b) = if end {
            (path[n - 1 - k], path[n - 1])
        } else {
            (path[k], path[0])
        };
        let mut hd = (b.1 - a.1).atan2(b.0 - a.0);
        let steps = 12;
        let step = len / steps as f32;
        let (mut x, mut y) = b;
        (0..steps)
            .map(|_| {
                hd += bend / steps as f32;
                x += hd.cos() * step;
                y += hd.sin() * step;
                (x, y)
            })
            .collect()
    }

    // ---------- Curved blades (a composition like chrome tribal sigils) ----------

    /// A cubic Bézier blade curve: start (x, y) with direction `a0`, curl `curl`
    /// (radians over the whole length), `sb` — a chord offset that gives an S-bend.
    #[allow(clippy::too_many_arguments)]
    fn bez_pts(x: f32, y: f32, a0: f32, len: f32, curl: f32, sb: f32, n: usize) -> Vec<(f32, f32)> {
        let am = a0 + curl * 0.5 + sb;
        let ch = len * (1.0 - curl.abs() * 0.12).max(0.5);
        let p3 = (x + am.cos() * ch, y + am.sin() * ch);
        let p1 = (x + a0.cos() * len * 0.38, y + a0.sin() * len * 0.38);
        let a1 = a0 + curl;
        let p2 = (p3.0 - a1.cos() * len * 0.38, p3.1 - a1.sin() * len * 0.38);
        (0..n)
            .map(|i| {
                let t = i as f32 / (n - 1) as f32;
                let u = 1.0 - t;
                let (b0, b1, b2, b3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                (
                    b0 * x + b1 * p1.0 + b2 * p2.0 + b3 * p3.0,
                    b0 * y + b1 * p1.1 + b2 * p2.1 + b3 * p3.1,
                )
            })
            .collect()
    }

    /// Blade profile: thick near the root, a needle at the tip. `root` — the share
    /// of the length over which the blade gains thickness; `both` — sharpen the root too.
    fn blade_prof(t: f32, root: f32, both: bool) -> f32 {
        if both {
            return (PI * t).sin().max(0.0).powf(0.6);
        }
        let a = (t / root.max(1e-3)).min(1.0).sqrt();
        // The maximum of a·(1−t)^0.9 near the root — normalise to 1.
        let m = (1.0 - root * 0.5).powf(0.9);
        (a * (1.0 - t).powf(0.9) / m).min(1.0)
    }

    /// How many blade points fit: in the shape, in its own sector and not on another blade.
    /// No checks near the root (`grace`) — the blade grows out of the parent there.
    fn fit(&self, pts: &[(f32, f32)], rad: &[f32], grace: f32, gap: f32) -> usize {
        let (x0, y0) = pts[0];
        for (i, &(x, y)) in pts.iter().enumerate() {
            if ((x - x0).powi(2) + (y - y0).powi(2)).sqrt() < grace {
                continue;
            }
            let r = rad[i];
            if !self.in_sector(x, y, r * 0.6)
                || x < 0.0
                || y < 0.0
                || x >= self.w
                || y >= self.h
                || if self.slack {
                    self.guide.s(x, y) < 0.15
                } else {
                    self.region(x, y) < 0.5
                }
                || self.occ_at(x, y) < r + gap
            {
                return i;
            }
        }
        pts.len()
    }

    /// Try several blade variants and place the longest one that fits.
    /// Returns the points of the placed blade.
    #[allow(clippy::too_many_arguments)]
    fn try_blade(
        &mut self,
        x: f32,
        y: f32,
        heads: &dyn Fn(&mut Rng) -> (f32, f32, f32, f32),
        w: f32,
        root: f32,
        grace: f32,
        min_len: f32,
        tries: usize,
    ) -> Option<Vec<Pt>> {
        let mut best: Option<(f32, Line)> = None;
        for _ in 0..tries {
            let (a0, len, curl, sb) = heads(&mut self.rng);
            let n = ((len / (w * 0.35).max(1.5)) as usize).clamp(16, 200);
            let pts = Self::bez_pts(x, y, a0, len, curl, sb, n);
            let rad: Vec<f32> = (0..n)
                .map(|i| w * Self::blade_prof(i as f32 / (n - 1) as f32, root, false))
                .collect();
            let k = self.fit(&pts, &rad, grace, w * 0.45);
            if k < 4 {
                continue;
            }
            let got = len * (k - 1) as f32 / (n - 1) as f32;
            // Smooth bends are worth more than straight sticks.
            let score = got * (0.85 + 0.3 * self.rng.f()) * (1.0 + 0.35 * curl.abs().min(2.0));
            if got >= min_len && best.as_ref().is_none_or(|b| score > b.0) {
                best = Some((score, pts[..k].to_vec()));
            }
        }
        let (_, path) = best?;
        let n = path.len();
        let pts: Vec<Pt> = path
            .iter()
            .enumerate()
            .map(|(i, &(x, y))| Pt {
                x,
                y,
                r: w * Self::blade_prof(i as f32 / (n - 1) as f32, root, false),
            })
            .collect();
        self.stamp(&pts);
        self.els.push(El::Stroke(pts.clone()));
        Some(pts)
    }

    // ---------- Crescents (a composition like chrome tribal tattoos) ----------

    /// Crescent: an arc from `(x, y)` in direction `a0`, curl `curl`; both ends are needles,
    /// widest at fraction `peak` of the length. The root goes back by `back`
    /// so the crescent grows through its parent.
    #[allow(clippy::too_many_arguments)]
    fn sickle(
        x: f32,
        y: f32,
        a0: f32,
        len: f32,
        curl: f32,
        w: f32,
        peak: f32,
        back: f32,
    ) -> Vec<Pt> {
        let (sx, sy) = (x - a0.cos() * len * back, y - a0.sin() * len * back);
        let n = ((len / (w * 0.3).max(1.5)) as usize).clamp(24, 240);
        let g = 0.5f32.ln() / peak.clamp(0.1, 0.9).ln();
        Self::bez_pts(sx, sy, a0, len, curl, 0.0, n)
            .into_iter()
            .enumerate()
            .map(|(i, (x, y))| {
                let t = i as f32 / (n - 1) as f32;
                Pt {
                    x,
                    y,
                    r: w * (PI * t.powf(g)).sin().max(0.0).powf(0.8),
                }
            })
            .collect()
    }

    /// The crescent lies in the shape and in its sector, and its tip is in free space.
    fn sickle_ok(&self, pts: &[Pt], gap: f32, need: f32) -> bool {
        let n = pts.len();
        let mut inside = 0;
        // The blade barely goes past the frame edge — the tips must stay visible.
        let mut out = 0;
        for (i, q) in pts.iter().enumerate() {
            if q.x < 0.0 || q.y < 0.0 || q.x >= self.w || q.y >= self.h {
                out += 1;
                if out * 10 > n {
                    return false;
                }
                continue;
            }
            let reg = if self.slack {
                true
            } else if self.outline {
                self.region(q.x, q.y) > 0.3
            } else {
                self.guide.s(q.x, q.y) > 0.35
            };
            if reg && self.in_sector(q.x, q.y, q.r * 0.5 + 1.0) {
                inside += 1;
            }
            if i * 10 > n * 6 && self.occ_at(q.x, q.y) < q.r + gap {
                return false;
            }
        }
        inside as f32 >= n as f32 * need
    }

    /// Place the first crescent, out of several tries, that fits.
    fn try_sickle(
        &mut self,
        tries: usize,
        gap: f32,
        make: &dyn Fn(&mut Rng) -> Vec<Pt>,
    ) -> Option<Vec<Pt>> {
        for k in 0..tries {
            let pts = make(&mut self.rng);
            // The last tries are more lenient: better to go slightly outside the shape than leave a gap.
            let need = if k + 2 >= tries { 0.6 } else { 0.78 };
            if pts.len() > 3 && self.sickle_ok(&pts, gap, need) {
                self.stamp(&pts);
                self.els.push(El::Stroke(pts.clone()));
                return Some(pts);
            }
        }
        None
    }

    /// A chrome tribal of crescents: a "tail" from the bottom of the shape, from each crescent's body
    /// the next ones grow (fanning upwards), claws on the convex side.
    /// `budget` — how many large crescents, `wf` — thickness multiplier, `lf` — length.
    fn sickle_fill(&mut self, budget: usize, wf: f32, lf: f32) {
        let (gw, gh, g) = (self.guide.gw, self.guide.gh, self.guide.g);
        // The shape bounds in its sector and the lowest point (for the mirror — near the axis).
        let (mut ymin, mut ymax) = (f32::MAX, f32::MIN);
        let mut low: Option<(f32, f32)> = None;
        let mirror = self.sym == "mirror";
        for yy in 0..gh {
            for xx in 0..gw {
                if self.guide.m[yy * gw + xx] < 0.5 {
                    continue;
                }
                let (x, y) = ((xx as f32 + 0.5) / g, (yy as f32 + 0.5) / g);
                if !self.in_sector(x, y, 0.0) {
                    continue;
                }
                ymin = ymin.min(y);
                ymax = ymax.max(y);
                let near_axis = !mirror || self.cx - x < (self.w.min(self.h)) * 0.12;
                if near_axis && low.is_none_or(|l| y > l.1) {
                    low = Some((x, y));
                }
            }
        }
        let Some((lx, ly)) = low else {
            return;
        };
        // Growth axis: from the lowest point to the farthest point of the shape.
        let mut far = (0.0f32, -PI * 0.5);
        for yy in (0..gh).step_by(2) {
            for xx in (0..gw).step_by(2) {
                if self.guide.m[yy * gw + xx] < 0.5 {
                    continue;
                }
                let (x, y) = ((xx as f32 + 0.5) / g, (yy as f32 + 0.5) / g);
                let d = ((x - lx).powi(2) + (y - ly).powi(2)).sqrt();
                if d > far.0 && self.in_sector(x, y, 0.0) {
                    far = (d, (y - ly).atan2(x - lx));
                }
            }
        }
        let unit = (ymax - ymin).max(far.0 * 0.85).max(self.thick * 8.0) * 0.68 * lf;
        let curl = 0.6 + 0.8 * self.curl;
        // Vertical shapes stay vertical; side ones grow along themselves.
        let up = if (far.1 + PI * 0.5).abs() < 0.5 {
            -PI * 0.5
        } else {
            far.1
        };
        // A wide gap between crescents — large "windows", like in chrome tattoos.
        let gap = self.thick * 1.4;
        // Tail: a long crescent from the lower needle upwards.
        // With the mirror we grow in the left half — the tail leans left.
        let side0 = if mirror { -1.0 } else { self.rng.sign() };
        let tail = self.try_sickle(12, gap, &|r: &mut Rng| {
            let len = unit * r.r(0.75, 0.95);
            Self::sickle(
                lx,
                ly - len * 0.04,
                up + side0 * r.r(0.25, 0.6),
                len,
                -side0 * r.r(0.9, 1.7) * curl,
                len * 0.085 * wf,
                0.65,
                0.0,
            )
        });
        let Some(tail) = tail else {
            return;
        };
        let mut placed = vec![tail.clone()];
        let mut frontier = std::collections::VecDeque::new();
        frontier.push_back((tail, -side0, unit * 0.9, 0u32));
        let mut count = 1;
        while let Some((par, side, plen, depth)) = frontier.pop_front() {
            if count >= budget {
                break;
            }
            let kids = if depth < 3 && self.rng.f() < 0.5 {
                2
            } else {
                1
            };
            for kk in 0..kids {
                let s2 = if kk == 0 { side } else { -side };
                let n = par.len();
                let made = self.try_sickle(8, gap, &|r: &mut Rng| {
                    let j = (r.r(0.5, 0.85) * (n - 1) as f32) as usize;
                    let a = par[j];
                    let len = (plen * r.r(0.8, 1.05)).min(unit * 1.05);
                    Self::sickle(
                        a.x,
                        a.y,
                        up - s2 * r.r(0.35, 1.7),
                        len,
                        s2 * r.r(1.6, 3.0) * curl,
                        len * r.r(0.06, 0.085) * wf,
                        r.r(0.3, 0.6),
                        r.r(0.1, 0.22),
                    )
                });
                let Some(kid) = made else {
                    continue;
                };
                count += 1;
                let klen: f32 = kid
                    .windows(2)
                    .map(|q| ((q[1].x - q[0].x).powi(2) + (q[1].y - q[0].y).powi(2)).sqrt())
                    .sum();
                self.claws(&kid, s2, klen, wf);
                placed.push(kid.clone());
                if klen > unit * 0.3 {
                    frontier.push_back((kid, -s2, klen, depth + 1));
                }
            }
        }
        // A narrow shape did not fit the fan — the tongues go past its bounds.
        if count * 2 < budget {
            self.slack = true;
            for p in &placed {
                let bend = self.rng.sign();
                self.sprout(p, bend);
            }
            self.slack = false;
        }
    }

    /// Crescent tongues along a narrow shape's stroke: they leave at an angle alternately
    /// on both sides and curl forward along the stroke, each with claws.
    fn sprout(&mut self, pts: &[Pt], bend: f32) {
        let n = pts.len();
        let total: f32 = pts
            .windows(2)
            .map(|p| ((p[1].x - p[0].x).powi(2) + (p[1].y - p[0].y).powi(2)).sqrt())
            .sum();
        let wmax = pts.iter().fold(0.0f32, |m, q| m.max(q.r));
        if n < 8 || wmax < 1.2 || total < wmax * 6.0 {
            return;
        }
        let k = ((total / (wmax * 5.0)) * (0.6 + self.spikes))
            .round()
            .clamp(1.0, 9.0) as usize;
        let curl = 0.6 + 0.8 * self.curl;
        for i in 0..k {
            let side = if i % 2 == 0 { bend } else { -bend };
            let made = self.try_sickle(8, self.thick * 0.25, &|r: &mut Rng| {
                let t = ((i as f32 + r.r(0.15, 0.85)) / k as f32) * 0.85 + 0.05;
                let j = (t * (n - 1) as f32) as usize;
                let q = pts[j];
                let len = (wmax * r.r(5.0, 10.0) * (1.15 - t * 0.5)).min(total * 0.45);
                Self::sickle(
                    q.x,
                    q.y,
                    Self::heading(pts, j) + side * r.r(0.55, 1.25),
                    len,
                    -side * r.r(0.4, 1.2) * curl,
                    (q.r * 0.95).min(len * 0.13),
                    r.r(0.3, 0.5),
                    0.15,
                )
            });
            if let Some(kid) = made {
                let klen: f32 = kid
                    .windows(2)
                    .map(|q| ((q[1].x - q[0].x).powi(2) + (q[1].y - q[0].y).powi(2)).sqrt())
                    .sum();
                let kw = kid.iter().fold(0.0f32, |m, q| m.max(q.r));
                self.claws(&kid, -side, klen, kw / (klen * 0.12 * 0.5).max(1e-3) * 0.5);
            }
        }
    }

    /// Claws: short crescents on the convex side, curled back.
    fn claws(&mut self, par: &[Pt], s2: f32, plen: f32, wf: f32) {
        let k = (0.3 + 1.6 * self.spikes * self.rng.f()).round() as usize;
        let n = par.len();
        let curl = 0.6 + 0.8 * self.curl;
        for _ in 0..k {
            self.try_sickle(4, self.thick * 0.6, &|r: &mut Rng| {
                let j = (r.r(0.3, 0.65) * (n - 1) as f32) as usize;
                let hj = Self::heading(par, j);
                let len = plen * r.r(0.45, 0.75);
                Self::sickle(
                    par[j].x,
                    par[j].y,
                    hj - s2 * r.r(0.9, 1.6),
                    len,
                    s2 * r.r(1.0, 2.2) * curl,
                    len * 0.12 * wf,
                    0.25,
                    0.08,
                )
            });
        }
    }

    /// The path direction at point `i`.
    fn heading(pts: &[Pt], i: usize) -> f32 {
        let (a, b) = (pts[i.saturating_sub(1)], pts[(i + 1).min(pts.len() - 1)]);
        (b.y - a.y).atan2(b.x - a.x)
    }

    /// Blade details: branches (recursive), back hooks, a thin "echo"
    /// along the convex side, and thorns.
    fn branch_out(&mut self, pts: &[Pt], depth: u32, bend: f32) {
        let n = pts.len();
        if n < 8 {
            return;
        }
        let total: f32 = pts
            .windows(2)
            .map(|p| ((p[1].x - p[0].x).powi(2) + (p[1].y - p[0].y).powi(2)).sqrt())
            .sum();
        let wmax = pts.iter().fold(0.0f32, |m, q| m.max(q.r));
        if wmax < 1.2 || total < wmax * 5.0 {
            return;
        }
        let det = 0.6 + self.spikes;
        // Branches: leave forward at an angle and curl the same way.
        if depth < 3 {
            let nb = ((total / (wmax * 7.0)) * det).round().clamp(1.0, 5.0) as usize;
            for _ in 0..nb {
                let i = ((self.rng.r(0.2, 0.75)) * (n - 1) as f32) as usize;
                let q = pts[i];
                if q.r < 1.0 {
                    continue;
                }
                let ta = Self::heading(pts, i);
                let side = if self.rng.f() < 0.72 { -bend } else { bend };
                let curl = self.curl;
                let blen = total * (1.0 - i as f32 / n as f32) * 1.1;
                let heads = move |r: &mut Rng| {
                    (
                        ta + side * r.r(0.35, 0.95),
                        blen * r.r(0.45, 0.85),
                        side * r.r(0.5, 1.4 + 1.2 * curl),
                        -side * r.r(0.0, 0.35),
                    )
                };
                let w = q.r * self.rng.r(0.7, 0.9);
                if let Some(b) =
                    self.try_blade(q.x, q.y, &heads, w, 0.08, q.r * 3.5 + w, w * 3.0, 10)
                {
                    self.branch_out(&b, depth + 1, side);
                }
            }
        }
        // Back hooks: short, looking back towards the root.
        if depth < 2 {
            let nh = ((total / (wmax * 12.0)) * det).round().clamp(0.0, 3.0) as usize;
            for _ in 0..nh {
                let i = (self.rng.r(0.35, 0.8) * (n - 1) as f32) as usize;
                let q = pts[i];
                if q.r < 1.0 {
                    continue;
                }
                let ta = Self::heading(pts, i) + PI;
                let side = bend;
                let heads = move |r: &mut Rng| {
                    (
                        ta - side * r.r(0.6, 1.1),
                        q.r * r.r(4.0, 7.0),
                        -side * r.r(0.7, 1.4),
                        0.0,
                    )
                };
                self.try_blade(q.x, q.y, &heads, q.r * 0.7, 0.05, q.r * 2.5, q.r * 2.0, 6);
            }
        }
        // "Echo": a thin blade parallel to the convex side — gives narrow gaps.
        if depth == 0 && self.rng.f() < 0.4 + 0.4 * self.spikes {
            let off = -bend * wmax * 2.3;
            let (a, b) = ((n as f32 * 0.15) as usize, (n as f32 * 0.8) as usize);
            if b > a + 6 {
                let path: Vec<(f32, f32)> = (a..b)
                    .map(|i| {
                        let h = Self::heading(pts, i) + PI * 0.5;
                        (pts[i].x + h.cos() * off, pts[i].y + h.sin() * off)
                    })
                    .collect();
                let m = path.len();
                let rad: Vec<f32> = (0..m)
                    .map(|i| wmax * 0.42 * Self::blade_prof(i as f32 / (m - 1) as f32, 0.0, true))
                    .collect();
                let k = self.fit(&path, &rad, 0.0, wmax * 0.3);
                if k > m / 2 {
                    let e: Vec<Pt> = path[..k]
                        .iter()
                        .enumerate()
                        .map(|(i, &(x, y))| Pt {
                            x,
                            y,
                            r: wmax * 0.42 * Self::blade_prof(i as f32 / (k - 1) as f32, 0.0, true),
                        })
                        .collect();
                    self.stamp(&e);
                    self.els.push(El::Stroke(e));
                }
            }
        }
    }

    /// Tribal along the outline: a long crescent spine and outward "flame tongues",
    /// all leaning along the spine and curled into a hook.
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
            // Outward — against the guide gradient (it points inwards).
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
        // Gothic lines are thinner than tribal.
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
                    // A rose thorn: a wide base, the tip curled forward.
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
                        // A barb: two wires twisted into a cross, with sharp ends.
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
                // A curl at the end: the curvature grows.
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
                // A broad pen at 45°: thickness depends on direction.
                let pts = Self::taper(&path, w * 1.1, |t, hd| {
                    let nib = 0.22 + 0.78 * (hd - PI / 4.0).sin().abs();
                    nib * ((PI * t.min(0.97)).sin().powf(0.35) * (1.0 - t * 0.7))
                });
                self.els.push(El::Stroke(pts));
            }
            _ => {
                // Sparkles: stars, orbits, dots.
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

/// Mirrored/rotated copies.
fn symmetrize(els: Vec<El>, mode: &str, n: usize, cx: f32, cy: f32) -> Vec<El> {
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
        "radial" | "kaleido" => {
            let kal = mode == "kaleido";
            for k in 0..n {
                let a = k as f32 * TAU / n as f32;
                let (s, c) = a.sin_cos();
                for e in &els {
                    if k > 0 {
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
                    // Kaleidoscope: each sector is mirrored as well.
                    if kal {
                        out.push(tf(
                            e,
                            &|x, y| {
                                let (dx, dy) = (x - cx, cy - y);
                                (cx + dx * c - dy * s, cy + dx * s + dy * c)
                            },
                            true,
                            a,
                        ));
                    }
                }
            }
        }
        _ => {}
    }
    let mut all = els;
    all.extend(out);
    all
}

/// "Inflating" the silhouette: solve lap(u) = -1 inside, u = 0 outside.
/// Cascaded multigrid: the coarse grid converges in hundreds of iterations, each
/// finer level only refines it (in its own level's cells u is multiplied by 4).
fn inflate(inside: &[bool], w: usize, h: usize) -> Vec<f32> {
    let mut lv = vec![(inside.to_vec(), w, h)];
    while lv.len() < 9 {
        let (m, pw, ph) = &lv[lv.len() - 1];
        if pw.max(ph) <= &96 {
            break;
        }
        let (nw, nh) = (pw.div_ceil(2), ph.div_ceil(2));
        let mut nm = vec![false; nw * nh];
        for y in 0..nh {
            for x in 0..nw {
                let mut c = 0;
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let (sx, sy) = ((2 * x + dx).min(pw - 1), (2 * y + dy).min(ph - 1));
                    c += m[sy * pw + sx] as u32;
                }
                nm[y * nw + x] = c >= 2;
            }
        }
        lv.push((nm, nw, nh));
    }
    let mut u: Vec<f32> = Vec::new();
    let mut prev: (usize, usize) = (0, 0);
    for (k, (m, lw, lh)) in lv.iter().enumerate().rev() {
        let (lw, lh) = (*lw, *lh);
        let mut cur = vec![0.0f32; lw * lh];
        if !u.is_empty() {
            let (pw, ph) = prev;
            for y in 0..lh {
                for x in 0..lw {
                    if !m[y * lw + x] {
                        continue;
                    }
                    let fx = ((x as f32 + 0.5) * 0.5 - 0.5).clamp(0.0, (pw - 1) as f32);
                    let fy = ((y as f32 + 0.5) * 0.5 - 0.5).clamp(0.0, (ph - 1) as f32);
                    let (x0, y0) = (fx as usize, fy as usize);
                    let (x1, y1) = ((x0 + 1).min(pw - 1), (y0 + 1).min(ph - 1));
                    let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
                    let a = u[y0 * pw + x0] + (u[y0 * pw + x1] - u[y0 * pw + x0]) * tx;
                    let b = u[y1 * pw + x0] + (u[y1 * pw + x1] - u[y1 * pw + x0]) * tx;
                    cur[y * lw + x] = 4.0 * (a + (b - a) * ty);
                }
            }
        }
        let cells: Vec<usize> = (0..lw * lh)
            .filter(|&i| {
                let (x, y) = (i % lw, i / lw);
                m[i] && x > 0 && y > 0 && x + 1 < lw && y + 1 < lh
            })
            .collect();
        let iters = if k == lv.len() - 1 { 400 } else { 24 };
        for _ in 0..iters {
            for &i in &cells {
                let s = cur[i - 1] + cur[i + 1] + cur[i - lw] + cur[i + lw];
                let v = (s + 1.0) * 0.25;
                cur[i] += (v - cur[i]) * 1.85;
            }
        }
        u = cur;
        prev = (lw, lh);
    }
    u
}

// ---------- Rasterisation ----------

/// The distance field of the whole ornament. Elements merge by a smooth minimum —
/// a web grows between a branch and the body, like in a drop of liquid metal.
/// Height — a bevel from the edge; normals are computed from the height.
struct Raster {
    w: usize,
    h: usize,
    /// Distance to the edge (negative inside), in pixels.
    d: Vec<f32>,
    /// The exact distance of the current element (merged with the rest in `end`).
    tmp: Vec<f32>,
    /// The frame the current element touched.
    tb: (usize, usize, usize, usize),
    /// Web size.
    k: f32,
    cov: Vec<f32>,
    hgt: Vec<f32>,
    /// Distance to the edge inside (pixels).
    dep: Vec<f32>,
}

const LIGHT: [f32; 3] = [-0.48, -0.66, 0.58];
const FAR: f32 = 1e9;

impl Raster {
    fn new(w: usize, h: usize, k: f32) -> Self {
        Self {
            w,
            h,
            d: vec![FAR; w * h],
            tmp: vec![FAR; w * h],
            tb: (usize::MAX, usize::MAX, 0, 0),
            k: k.max(0.5),
            cov: Vec::new(),
            hgt: Vec::new(),
            dep: Vec::new(),
        }
    }

    #[inline]
    fn put(&mut self, x: usize, y: usize, dist: f32) {
        let i = y * self.w + x;
        if dist < self.tmp[i] {
            self.tmp[i] = dist;
        }
        let t = &mut self.tb;
        t.0 = t.0.min(x);
        t.1 = t.1.min(y);
        t.2 = t.2.max(x + 1);
        t.3 = t.3.max(y + 1);
    }

    /// Merge the current element with the rest by a smooth minimum — a web grows
    /// between the blades, like in a drop of liquid metal.
    fn end(&mut self) {
        let (x0, y0, x1, y1) = self.tb;
        if x0 >= x1 {
            return;
        }
        let k = self.k;
        for y in y0..y1 {
            for x in x0..x1 {
                let i = y * self.w + x;
                let dist = self.tmp[i];
                if dist >= FAR {
                    continue;
                }
                self.tmp[i] = FAR;
                let old = self.d[i];
                let hh = (k - (old - dist).abs()).max(0.0) / k;
                self.d[i] = old.min(dist) - hh * hh * k * 0.25;
            }
        }
        self.tb = (usize::MAX, usize::MAX, 0, 0);
    }

    /// Coverage and height from the distance field. The silhouette is "inflated" like a balloon
    /// (the Poisson equation, height — the root of the solution): smooth liquid metal without
    /// creases at intersections. `liquid` adds waves on the surface.
    fn finish(&mut self, liquid: f32, seed: f32) {
        self.cov = self.d.iter().map(|&d| (0.5 - d).clamp(0.0, 1.0)).collect();
        let w = self.w;
        let inside: Vec<bool> = self.d.iter().map(|&d| d < 0.0).collect();
        let outside: Vec<bool> = inside.iter().map(|&b| !b).collect();
        self.dep = crate::style::edt(&outside, self.w, self.h).v;
        let u = inflate(&inside, self.w, self.h);
        let f = 0.08;
        let hgt: Vec<f32> = u
            .iter()
            .enumerate()
            .map(|(i, &v)| {
                let mut h = v.max(0.0).sqrt() * 1.7;
                if liquid > 0.0 && h > 0.0 {
                    let (px, py) = (
                        (i % w) as f32 * f / (1.0 + h * 0.08),
                        (i / w) as f32 * f / (1.0 + h * 0.08),
                    );
                    let wav = (px * 1.3 + (py * 0.9 + seed).sin() * 1.7).sin()
                        * (py * 1.1 + (px * 0.7 - seed).sin() * 1.9).sin();
                    h *= 1.0 + liquid * 0.12 * wav;
                }
                h
            })
            .collect();
        self.hgt = crate::util::box_blur(
            &crate::util::box_blur(&hgt, self.w as u32, self.h as u32, 1),
            self.w as u32,
            self.h as u32,
            1,
        );
    }

    /// The surface normal from the height map.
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
                // Astroid: the rays are thin, so the distance is compressed.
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

/// The studio reflected in the chrome: sky and floor bands by the ray height
/// and vertical softboxes at the side. `r` — the reflected ray (y down, z towards the viewer).
fn chrome_env(r: [f32; 3]) -> [f32; 3] {
    const STOPS: [(f32, f32); 13] = [
        (-1.0, 0.1),
        (-0.75, 0.55),
        (-0.55, 0.05),
        (-0.35, 0.0),
        (-0.22, 0.45),
        (-0.08, 0.95),
        (0.08, 1.0),
        (0.22, 0.55),
        (0.38, 0.06),
        (0.55, 0.02),
        (0.72, 0.7),
        (0.88, 1.0),
        (1.0, 0.9),
    ];
    let el = (-r[1]).clamp(-1.0, 1.0).asin() / (PI * 0.5);
    let az = r[0].atan2(r[2]);
    let mut v = STOPS[STOPS.len() - 1].1;
    for p in STOPS.windows(2) {
        let ((a, ca), (b, cb)) = (p[0], p[1]);
        if el <= b {
            v = ca + (cb - ca) * ((el - a) / (b - a));
            break;
        }
    }
    let lift = (el + 0.6).clamp(0.0, 1.0);
    for (c, wd, amp) in [
        (-1.05f32, 0.22f32, 0.9f32),
        (1.0, 0.18, 0.7),
        (2.3, 0.3, 0.5),
    ] {
        let mut da = az - c;
        while da > PI {
            da -= TAU;
        }
        while da < -PI {
            da += TAU;
        }
        v += amp * (-(da / wd).powi(2)).exp() * lift;
    }
    let v = v.min(1.2);
    [v * 0.97, v * 0.98, v]
}

/// The half vector of light and view — for the specular highlight.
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
        // Text is not mirrored — otherwise it would no longer read.
        let sym = if p.text("guide") == "text" {
            "none"
        } else {
            p.text("symmetry")
        };
        let nsym = (p.num("copies").round() as usize).clamp(2, 16);
        let k = crate::motion::speed_of(p);
        let anim = p.text("animation");
        let pulse = if anim == "pulse" {
            1.0 + 0.22 * (TAU * ctx.phase * k).sin()
        } else {
            1.0
        };
        let seed = ctx.seed
            ^ (p.num("variant").round() as i64 as u64)
                .wrapping_add(1)
                .wrapping_mul(0x9E37_79B9_7F4A_7C15);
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
            slack: false,
            sym,
            nsym,
            occ: vec![1e6; guide.gw * guide.gh],
            cx,
            cy,
            els: Vec::new(),
        };
        // A thin shape (letters, sketch lines) — thinner strokes.
        let raw_thick = gn.thick;
        gn.thick = gn.thick.min(guide.feat * 0.3).max(1.0);
        let per = match sym {
            "quad" => 0.3,
            "radial" => 1.3 / nsym as f32,
            "kaleido" => 0.65 / nsym as f32,
            "mirror" => 0.55,
            _ => 1.0,
        };
        // Fewer but bolder strokes: the tribal branches by itself.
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
            // Tribal fills the shape: trunks grow while there is free space.
            gn.outline = follow == "outline";
            // A narrow shape — blades along the skeleton; the fill grows the rest of the space.
            if guide.feat < raw_thick * 7.0 && follow != "outline" {
                gn.slack = true;
                gn.skeleton_fill(raw_thick);
            }
            if !gn.slack {
                let budget = ((4.0 + 0.18 * p.num("amount") as f32)
                    * if sym == "none" { 1.0 } else { 0.75 })
                .round() as usize;
                let wf = (raw_thick / (side * 0.033)).clamp(0.3, 2.5);
                let lf = 0.6 + 0.9 * (p.num("length") / 100.0) as f32;
                gn.sickle_fill(budget, wf, lf);
            }
        }
        for i in 0..if grown { 0 } else { n } {
            let outline = match follow {
                "fill" => false,
                "outline" => true,
                _ => i % 2 == 1,
            };
            gn.outline = outline;
            // Seed: near the edge (outline) or deeper inside the shape (fill).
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
            // Direction: along the outline or outwards from the centre — the strokes "diverge".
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
        if style != "sparkles" {
            // Star flashes near the tips — in every style, more of them in "mixed".
            let tips: Vec<(f32, f32)> = gn
                .els
                .iter()
                .filter_map(|e| match e {
                    El::Stroke(p) if p.len() > 4 => p.last().map(|q| (q.x, q.y)),
                    _ => None,
                })
                .collect();
            let k = if style == "mixed" {
                ((2.0 + gn.spikes * 4.0) * per * 2.0).round() as usize
            } else {
                ((1.0 + gn.spikes * 2.0) * per).round().max(1.0) as usize
            };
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
        let els = symmetrize(std::mem::take(&mut gn.els), sym, nsym, cx, cy);
        // Taken apart into objects: each element moved, resized or hidden on its own.
        let els: Vec<El> = if ctx.objects.is_some() || ctx.probe.is_some() {
            els.into_iter()
                .enumerate()
                .filter_map(|(i, e)| e.edited(i as u32, ctx, wf, hf))
                .collect()
        } else {
            els
        };
        if ctx.probe.is_some() {
            // Only looking up where the elements are.
            return img.clone();
        }
        // Rasterisation.
        let (wu, hu) = (w as usize, h as usize);
        // Thin gothic lines must not blur out — weaker merging for them.
        let melt = (p.num("melt") / 100.0) as f32
            * match style {
                "tribal" | "mixed" => 0.7,
                "flourish" => 0.5,
                _ => 0.25,
            };
        let mut ras = Raster::new(wu, hu, gn.thick * pulse * (0.1 + 1.2 * melt));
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
                El::Flare { .. } => {}
            }
            ras.end();
        }
        ras.finish(
            (p.num("liquid") / 100.0) as f32,
            (seed % 1000) as f32 * 0.37,
        );
        // Line colours.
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
                    // The studio's specular reflection.
                    let r = [
                        2.0 * n[2] * n[0],
                        2.0 * n[2] * n[1],
                        2.0 * n[2] * n[2] - 1.0,
                    ];
                    let ch = chrome_env(r);
                    // A dark rim keeps the silhouette on a light background.
                    let rim = 0.35 + 0.65 * (ras.dep[i] / 1.5).min(1.0);
                    let t = mix3([1.0; 3], tint, if cmode == "white" { 0.0 } else { 0.65 });
                    [
                        ch[0] * t[0] * rim + spec * 0.4,
                        ch[1] * t[1] * rim + spec * 0.4,
                        ch[2] * t[2] * rim + spec * 0.4,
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
        // Glow: blurred colours on a reduced grid.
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
            // Flashes: a thin cross of rays and a soft core.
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
            scale: 1.0,
            objects: None,
            probe: None,
        };
        Ornaments.apply(&img, &ctx, &p)
    }

    fn changed(a: &Image) -> usize {
        a.pixels().filter(|p| p[0] != 40 || p[2] != 60).count()
    }

    #[test]
    fn every_guide_and_style_draws_something() {
        let base = gc_core::params::defaults(META.controls);
        for g in GUIDES
            .iter()
            .filter(|g| !matches!(**g, "image" | "file" | "path"))
        {
            let out = run(base.clone().with("guide", *g));
            assert!(changed(&out) > 50, "guide {g}");
        }
        for s in STYLES {
            let out = run(base.clone().with("style", *s));
            assert!(changed(&out) > 50, "style {s}");
        }
        // A pen path: closed and open; empty or broken — no panic.
        let line: Vec<[f32; 2]> = (0..40)
            .map(|i| {
                let t = i as f32 / 40.0 * TAU;
                [80.0 + 40.0 * t.cos(), 60.0 + 30.0 * t.sin()]
            })
            .collect();
        for closed in [true, false] {
            let enc = encode_guide_path(&line, closed, 160.0, 120.0);
            let (pts, c) = decode_guide_path(&enc, 160.0, 120.0).unwrap();
            assert_eq!((pts.len(), c), (40, closed));
            assert!((pts[0][0] - 120.0).abs() < 0.1 && (pts[0][1] - 60.0).abs() < 0.1);
            let out = run(base
                .clone()
                .with("guide", "path")
                .with("guidePath", enc.as_str()));
            assert!(changed(&out) > 50, "path closed={closed}");
        }
        for junk in ["", "x;1,2", "c;nan,1;2,3", "c;0.5,0.5"] {
            run(base.clone().with("guide", "path").with("guidePath", junk));
        }
        // An empty sketch: we draw nothing, but we do not crash either.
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
        // The lighting is not symmetric (light from the top left), so only the shape.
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
