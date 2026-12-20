//! "Text and symbols": ASCII (symbols by brightness or a phrase), "Custom shape" (a symbol, emoji
//! or PNG in each cell) and "Tone shapes" (a shape per tone band). Glyphs — `ab_glyph`; the built-in monospace Hack font and
//! Noto Emoji — from the egui fonts. `ascii_grid` is shared by rendering and export.
use crate::motion::shapes::shape_sd;
use crate::{Category, Effect, EffectCtx, EffectMeta, Features};
use ab_glyph::{Font, FontArc, PxScale, ScaleFont};
use gc_core::params::{bands, dial, dropdown, file, slider, text, toggle};
use gc_core::{FileKind, Image, ParamMap};
use gc_palette::{Palette, Rgb};
use rayon::prelude::*;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

// ---------- Fonts ----------

pub(crate) fn builtin_mono() -> &'static FontArc {
    static F: OnceLock<FontArc> = OnceLock::new();
    F.get_or_init(|| FontArc::try_from_slice(epaint_default_fonts::HACK_REGULAR).expect("Hack"))
}

pub(crate) fn builtin_emoji() -> &'static FontArc {
    static F: OnceLock<FontArc> = OnceLock::new();
    F.get_or_init(|| {
        FontArc::try_from_slice(epaint_default_fonts::NOTO_EMOJI_REGULAR).expect("Noto Emoji")
    })
}

/// The font parameter prefix for a font installed in the system: `sys:<family>`.
pub const SYSTEM_FONT: &str = "sys:";

/// A custom font: a file by path or `sys:<family>` from the system (cached; unreadable — `None`,
/// then the built-in one).
fn custom_font(path: &str) -> Option<FontArc> {
    if path.is_empty() {
        return None;
    }
    if let Some(family) = path.strip_prefix(SYSTEM_FONT) {
        return crate::typeset::system_font(family);
    }
    static CACHE: OnceLock<Mutex<HashMap<String, Option<FontArc>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    let mut c = cache.lock().unwrap_or_else(|e| e.into_inner());
    c.entry(path.to_string())
        .or_insert_with(|| {
            std::fs::read(path)
                .ok()
                .and_then(|b| FontArc::try_from_vec(b).ok())
        })
        .clone()
}

pub(crate) fn builtin_extra() -> &'static [FontArc; 2] {
    static F: OnceLock<[FontArc; 2]> = OnceLock::new();
    F.get_or_init(|| {
        [
            FontArc::try_from_slice(epaint_default_fonts::UBUNTU_LIGHT).expect("Ubuntu"),
            FontArc::try_from_slice(epaint_default_fonts::EMOJI_ICON).expect("emoji icons"),
        ]
    })
}

/// The font for a symbol: custom → Hack → Noto Emoji → Ubuntu → icons; `None` — the glyph is nowhere.
fn font_for(main: &FontArc, ch: char) -> Option<&FontArc> {
    let [ubuntu, icons] = builtin_extra();
    [main, builtin_mono(), builtin_emoji(), ubuntu, icons]
        .into_iter()
        .find(|f| f.glyph_id(ch).0 != 0)
}

/// Coverage 0–1 of size `w × h`.
#[derive(Clone)]
pub(crate) struct Bitmap {
    w: u32,
    h: u32,
    data: Vec<f32>,
}

impl Bitmap {
    fn empty(w: u32, h: u32) -> Self {
        Self {
            w,
            h,
            data: vec![0.0; (w * h) as usize],
        }
    }

    fn get(&self, x: i32, y: i32) -> f32 {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
            0.0
        } else {
            self.data[(y as u32 * self.w + x as u32) as usize]
        }
    }

    /// A bilinear sample in bitmap pixel coordinates.
    pub(crate) fn sample(&self, x: f32, y: f32) -> f32 {
        let (x, y) = (x - 0.5, y - 0.5);
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let (x0, y0) = (x0 as i32, y0 as i32);
        let a = self.get(x0, y0) * (1.0 - fx) + self.get(x0 + 1, y0) * fx;
        let b = self.get(x0, y0 + 1) * (1.0 - fx) + self.get(x0 + 1, y0 + 1) * fx;
        a * (1.0 - fy) + b * fy
    }
}

/// The cell size of monospace text for height `px`: (width, height).
fn cell_metrics(font: &FontArc, px: u32) -> (u32, u32) {
    let sf = font.as_scaled(PxScale::from(px as f32));
    let adv = sf.h_advance(font.glyph_id('M'));
    ((adv.round() as u32).max(1), px.max(1))
}

/// A glyph in a `w × h` cell (baseline — by the font ascent).
pub(crate) fn glyph_cell(main: &FontArc, ch: char, w: u32, h: u32) -> Bitmap {
    let mut bm = Bitmap::empty(w, h);
    if ch == ' ' {
        return bm;
    }
    let Some(font) = font_for(main, ch).or_else(|| font_for(main, '?')) else {
        return bm;
    };
    let ch = if font.glyph_id(ch).0 != 0 { ch } else { '?' };
    let sf = font.as_scaled(PxScale::from(h as f32));
    let adv = sf.h_advance(font.glyph_id(ch));
    let x0 = (w as f32 - adv) / 2.0;
    let g = font
        .glyph_id(ch)
        .with_scale_and_position(PxScale::from(h as f32), ab_glyph::point(x0, sf.ascent()));
    if let Some(og) = font.outline_glyph(g) {
        let b = og.px_bounds();
        og.draw(|x, y, c| {
            let (px, py) = (b.min.x as i32 + x as i32, b.min.y as i32 + y as i32);
            if px >= 0 && py >= 0 && (px as u32) < w && (py as u32) < h {
                bm.data[(py as u32 * w + px as u32) as usize] = c.clamp(0.0, 1.0);
            }
        });
    }
    bm
}

/// A symbol fitted into a `size × size` square (for "Custom shape").
fn glyph_fit(main: &FontArc, ch: char, size: u32) -> Bitmap {
    let mut bm = Bitmap::empty(size, size);
    let Some(font) = font_for(main, ch) else {
        return bm;
    };
    let probe = font
        .glyph_id(ch)
        .with_scale_and_position(PxScale::from(size as f32), ab_glyph::point(0.0, 0.0));
    let Some(og) = font.outline_glyph(probe) else {
        return bm;
    };
    let b = og.px_bounds();
    let k = (size as f32 * 0.98) / b.width().max(b.height()).max(1.0);
    let scale = PxScale::from(size as f32 * k);
    let g = font
        .glyph_id(ch)
        .with_scale_and_position(scale, ab_glyph::point(0.0, 0.0));
    let Some(og) = font.outline_glyph(g) else {
        return bm;
    };
    let b = og.px_bounds();
    let (ox, oy) = (
        ((size as f32 - b.width()) / 2.0).round() as i32,
        ((size as f32 - b.height()) / 2.0).round() as i32,
    );
    og.draw(|x, y, c| {
        let (px, py) = (ox + x as i32, oy + y as i32);
        if px >= 0 && py >= 0 && (px as u32) < size && (py as u32) < size {
            bm.data[(py as u32 * size + px as u32) as usize] = c.clamp(0.0, 1.0);
        }
    });
    bm
}

type StampCache = HashMap<(String, u32), Option<Bitmap>>;

/// A picture as a stamp: an SVG by its shape; a PNG by transparency, or dark areas without it
/// (cached by path).
fn image_stamp(path: &str, size: u32) -> Option<Bitmap> {
    if path.is_empty() {
        return None;
    }
    static CACHE: OnceLock<Mutex<StampCache>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    let mut c = cache.lock().unwrap_or_else(|e| e.into_inner());
    c.entry((path.to_string(), size))
        .or_insert_with(|| {
            if path.to_ascii_lowercase().ends_with(".svg") {
                let text = std::fs::read_to_string(path).ok()?;
                let data = crate::svg::rasterize(&text, size).ok()?;
                return Some(Bitmap {
                    w: size,
                    h: size,
                    data,
                });
            }
            let img = image::open(path).ok()?.to_rgba8();
            let img =
                image::imageops::resize(&img, size, size, image::imageops::FilterType::Triangle);
            let has_alpha = img.pixels().any(|p| p[3] < 250);
            let data = img
                .pixels()
                .map(|p| {
                    if has_alpha {
                        p[3] as f32 / 255.0
                    } else {
                        1.0 - crate::util::luma([
                            p[0] as f32 / 255.0,
                            p[1] as f32 / 255.0,
                            p[2] as f32 / 255.0,
                        ])
                    }
                })
                .collect();
            Some(Bitmap {
                w: size,
                h: size,
                data,
            })
        })
        .clone()
}

// ---------- Shared: cells, colours, background ----------

pub const CHARSETS: &[(&str, &str)] = &[
    ("standard", " .:-=+*#%@"),
    ("blocks", " ░▒▓█"),
    ("binary", " 01"),
    (
        "dense",
        " .'`^\",:;Il!i><~+_-?][}{1)(|/tfjrxnuvczXYUJCLQ0OZmwqpdbkhao*#MW&8%B@$",
    ),
    // Characters with a distinct shape (lines, corners, arcs) — for "by shape" placement.
    (
        "detailed",
        " .,:;'`\"^-_~=+*<>/\\|()[]{}!?ilI1tfjrxnuvcztLJ7YTVvXAoaeCOQ0UHNMW#%&@$8",
    ),
];

// ---------- "By shape" placement ----------

/// Cell regions for shape comparison: SX × SY.
const SX: usize = 3;
const SY: usize = 4;
const NS: usize = SX * SY;

/// The bounds of region `i` of `n` on a segment of length `len` (whole pixels, at least one).
fn part(len: u32, n: usize, i: usize) -> (u32, u32) {
    let a = (len as usize * i / n) as u32;
    let b = ((len as usize * (i + 1) / n) as u32)
        .max(a + 1)
        .min(len.max(1));
    (a.min(b.saturating_sub(1)), b)
}

/// A glyph shape: coverage by region and the mean.
struct GlyphShape {
    ch: char,
    v: [f32; NS],
    mean: f32,
}

/// The first character standing for an own SVG shape in the ASCII set "my-shapes" (the
/// Private Use Area: no text uses it).
const OWN_GLYPH: u32 = 0xE000;
/// At most this many own shapes in one set.
const OWN_GLYPHS: usize = 64;

/// The "my-shapes" set: a space and a character per own SVG shape.
fn own_glyph_set() -> Vec<char> {
    let n = crate::motion::shapes::user_shapes().len().min(OWN_GLYPHS);
    std::iter::once(' ')
        .chain((0..n as u32).filter_map(|i| char::from_u32(OWN_GLYPH + i)))
        .collect()
}

/// A cell of the ASCII effect: an own shape fitted into it, or a font glyph.
fn ascii_cell(main: &FontArc, ch: char, w: u32, h: u32) -> Bitmap {
    let i = (ch as u32).wrapping_sub(OWN_GLYPH) as usize;
    let own = crate::motion::shapes::user_shapes();
    let Some(name) = (i < OWN_GLYPHS).then(|| own.get(i)).flatten() else {
        return glyph_cell(main, ch, w, h);
    };
    // The shape's [-1, 1] square fills 92% of the cell's shorter side.
    let half = w.min(h) as f32 * 0.46;
    let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
    let data = (0..w * h)
        .map(|k| {
            let u = ((k % w) as f32 + 0.5 - cx) / half;
            let v = (cy - (k / w) as f32 - 0.5) / half;
            (0.5 - crate::motion::shapes::shape_sd(name, u, v) * half).clamp(0.0, 1.0)
        })
        .collect();
    Bitmap { w, h, data }
}

/// The glyph shapes of a set (no repeats), normalised by the real coverage in the font: the lightest
/// has mean 0, the densest — 1 (the tone does not depend on the order of characters in the set).
fn glyph_shapes(font: &FontArc, set: &[char], cw: u32, ch: u32, smooth: bool) -> Vec<GlyphShape> {
    let mut seen = std::collections::HashSet::new();
    let mut out: Vec<GlyphShape> = set
        .iter()
        .filter(|c| seen.insert(**c))
        .map(|&c| {
            let bm = ascii_cell(font, c, cw, ch);
            let mut v = [0.0f32; NS];
            for (j, item) in v.iter_mut().enumerate() {
                let ((x0, x1), (y0, y1)) = (part(cw, SX, j % SX), part(ch, SY, j / SX));
                let mut acc = 0.0;
                for y in y0..y1 {
                    for x in x0..x1 {
                        let c = bm.data[(y * cw + x) as usize];
                        // Without anti-aliasing the glyph is drawn at a 0.5 threshold — we count what is visible.
                        acc += if smooth { c } else { (c >= 0.5) as u8 as f32 };
                    }
                }
                *item = acc / ((x1 - x0) * (y1 - y0)) as f32;
            }
            let mean = v.iter().sum::<f32>() / NS as f32;
            GlyphShape { ch: c, v, mean }
        })
        .collect();
    let top = out.iter().map(|g| g.mean).fold(0.0f32, f32::max);
    let low = out.iter().map(|g| g.mean).fold(top, f32::min);
    if top > 0.0 {
        // Without a space in the set the lightest character is "0", otherwise dark areas are blown out.
        let span = if top - low > 1e-3 { top - low } else { top };
        let low = if top - low > 1e-3 { low } else { 0.0 };
        for g in &mut out {
            g.v = g.v.map(|x| ((x - low) / span).clamp(0.0, 1.0));
            g.mean = ((g.mean - low) / span).clamp(0.0, 1.0);
        }
    }
    out
}

/// Density by region of each cell (0 — background, 1 — full "ink").
fn cell_regions(
    img: &Image,
    cw: u32,
    ch: u32,
    cols: u32,
    rows: u32,
    dens: &(dyn Fn(f32) -> f32 + Sync),
) -> Vec<[f32; NS]> {
    let (w, h) = img.dimensions();
    (0..rows * cols)
        .into_par_iter()
        .map(|i| {
            let (cx, cy) = (i % cols, i / cols);
            let mut v = [0.0f32; NS];
            let mut cell_acc = (0.0f32, 0.0f32);
            let mut empty = [false; NS];
            for (j, item) in v.iter_mut().enumerate() {
                let ((x0, x1), (y0, y1)) = (part(cw, SX, j % SX), part(ch, SY, j / SX));
                let (mut acc, mut n) = (0.0f32, 0.0f32);
                for y in (cy * ch + y0)..(cy * ch + y1).min(h) {
                    for x in (cx * cw + x0)..(cx * cw + x1).min(w) {
                        let p = img.get_pixel(x, y);
                        acc += dens(lum([p[0] as f32, p[1] as f32, p[2] as f32]));
                        n += 1.0;
                    }
                }
                if n > 0.0 {
                    *item = acc / n;
                    cell_acc = (cell_acc.0 + acc, cell_acc.1 + n);
                } else {
                    empty[j] = true;
                }
            }
            // Regions past the frame edge — the cell mean.
            let m = cell_acc.0 / cell_acc.1.max(1.0);
            for j in 0..NS {
                if empty[j] {
                    v[j] = m;
                }
            }
            v
        })
        .collect()
}

/// The best glyph for a cell: coverage by region close to `v` (deviations from the mean
/// amplified `gain` times), and the mean close to `m` (the tone).
fn best_glyph<'a>(
    shapes: &'a [GlyphShape],
    v: &[f32; NS],
    m: f32,
    weight: f32,
    gain: f32,
) -> &'a GlyphShape {
    let m0 = v.iter().sum::<f32>() / NS as f32;
    let target: [f32; NS] = std::array::from_fn(|i| m + (v[i] - m0) * gain);
    shapes
        .iter()
        .min_by(|a, b| {
            let score = |g: &GlyphShape| {
                let tone = (g.mean - m).powi(2);
                let shape: f32 =
                    (0..NS).map(|i| (target[i] - g.v[i]).powi(2)).sum::<f32>() / NS as f32;
                tone * 2.0 + weight * shape
            };
            score(a).total_cmp(&score(b))
        })
        .expect("non-empty charset")
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Background {
    Solid([u8; 3]),
    /// A muted photo under the symbols.
    Dimmed,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cell {
    pub ch: char,
    pub fg: [u8; 3],
    /// Density 0–1 (how much "ink" is in the cell).
    pub density: f32,
}

/// The symbol grid (for rendering and export).
pub struct Grid {
    pub cols: u32,
    pub rows: u32,
    /// Grid step (a symbol together with spacing).
    pub cell_w: u32,
    pub cell_h: u32,
    /// Symbol size (without spacing).
    pub glyph_w: u32,
    pub glyph_h: u32,
    pub cells: Vec<Cell>,
    pub bg: Background,
}

impl Grid {
    pub fn at(&self, cx: u32, cy: u32) -> &Cell {
        &self.cells[(cy * self.cols + cx) as usize]
    }

    /// Text rows (for `.txt`).
    pub fn lines(&self) -> Vec<String> {
        (0..self.rows)
            .map(|y| {
                (0..self.cols)
                    .map(|x| self.at(x, y).ch)
                    .collect::<String>()
                    .trim_end()
                    .to_string()
            })
            .collect()
    }
}

fn rgb_f(c: Rgb) -> [f32; 3] {
    [c.0 as f32, c.1 as f32, c.2 as f32]
}

fn lum(c: [f32; 3]) -> f32 {
    (0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2]) / 255.0
}

fn nearest(colors: &[Rgb], c: [f32; 3], skip: Option<Rgb>) -> [u8; 3] {
    colors
        .iter()
        .filter(|p| colors.len() < 2 || Some(**p) != skip)
        .min_by(|a, b| {
            let d = |p: &Rgb| {
                let q = rgb_f(*p);
                (0..3).map(|i| (q[i] - c[i]).powi(2)).sum::<f32>()
            };
            d(a).total_cmp(&d(b))
        })
        .map_or([255; 3], |p| [p.0, p.1, p.2])
}

/// The background and whether it is light (then the "ink" is the dark areas).
fn background(p: &ParamMap, pal: &Palette) -> (Background, bool, Option<Rgb>) {
    match p.text("background") {
        "black" => (Background::Solid([0; 3]), false, None),
        "white" => (Background::Solid([255; 3]), true, None),
        "dimmed" => (Background::Dimmed, false, None),
        _ => {
            let dark = pal
                .colors
                .iter()
                .copied()
                .min_by(|a, b| lum(rgb_f(*a)).total_cmp(&lum(rgb_f(*b))))
                .unwrap_or(Rgb(0, 0, 0));
            let bright = lum(rgb_f(dark)) > 0.5;
            (
                Background::Solid([dark.0, dark.1, dark.2]),
                bright,
                Some(dark),
            )
        }
    }
}

/// The average colour and brightness of each cell (row by row).
fn cell_stats(img: &Image, cw: u32, ch: u32) -> (u32, u32, Vec<[f32; 3]>) {
    let (w, h) = img.dimensions();
    let cols = w.div_ceil(cw).max(1);
    let rows = h.div_ceil(ch).max(1);
    let stats = (0..rows * cols)
        .into_par_iter()
        .map(|i| {
            let (cx, cy) = (i % cols, i / cols);
            let mut acc = [0.0f32; 3];
            let mut n = 0.0f32;
            for y in cy * ch..((cy + 1) * ch).min(h) {
                for x in cx * cw..((cx + 1) * cw).min(w) {
                    let p = img.get_pixel(x, y);
                    for k in 0..3 {
                        acc[k] += p[k] as f32;
                    }
                    n += 1.0;
                }
            }
            acc.map(|v| v / n.max(1.0))
        })
        .collect();
    (cols, rows, stats)
}

/// ASCII tone: auto levels, contrast, brightness, inversion and light background → density 0–1.
#[derive(Clone, Copy, Debug)]
struct Tone {
    lo: f32,
    span: f32,
    contrast: f32,
    bright: f32,
    flip: bool,
}

impl Tone {
    fn new(p: &ParamMap, stats: &[[f32; 3]], bright_bg: bool) -> Self {
        let (lo, hi) = if p.flag("autoLevels") && !stats.is_empty() {
            // Levels by cell: the darkest and lightest 1 % are not counted.
            let mut l: Vec<f32> = stats.iter().map(|c| lum(*c)).collect();
            l.sort_by(f32::total_cmp);
            let q = |f: f32| l[((l.len() - 1) as f32 * f).round() as usize];
            let (a, b) = (q(0.01), q(0.99));
            if b - a > 0.04 { (a, b) } else { (0.0, 1.0) }
        } else {
            (0.0, 1.0)
        };
        Self {
            lo,
            span: hi - lo,
            contrast: (p.num("contrast") / 100.0) as f32,
            bright: (p.num("brightness") / 100.0) as f32,
            flip: bright_bg != p.flag("invert"),
        }
    }

    /// Brightness 0–1 after levels (without clipping).
    fn level(&self, l: f32) -> f32 {
        (l - self.lo) / self.span
    }

    fn density(&self, l: f32) -> f32 {
        let d = ((self.level(l) - 0.5) * self.contrast + 0.5 + self.bright).clamp(0.0, 1.0);
        if self.flip { 1.0 - d } else { d }
    }
}

/// Edge characters by the on-screen line direction: horizontal, "/", vertical, "\".
const EDGE_CHARS: [char; 4] = ['-', '/', '|', '\\'];

/// Edges in cells: for each, an index into `EDGE_CHARS` if it holds a clear line with
/// contrast (after levels) above `threshold`.
fn cell_edges(
    img: &Image,
    cw: u32,
    ch: u32,
    cols: u32,
    rows: u32,
    tone: &Tone,
    threshold: f32,
) -> Vec<Option<usize>> {
    let (w, h) = img.dimensions();
    let l: Vec<f32> = img
        .pixels()
        .map(|p| tone.level(lum([p[0] as f32, p[1] as f32, p[2] as f32])))
        .collect();
    let at = |x: i64, y: i64| {
        l[(y.clamp(0, h as i64 - 1) * w as i64 + x.clamp(0, w as i64 - 1)) as usize]
    };
    (0..rows * cols)
        .into_par_iter()
        .map(|i| {
            let (cx, cy) = (i % cols, i / cols);
            let (mut sxx, mut syy, mut sxy, mut mag) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for y in cy * ch..((cy + 1) * ch).min(h) {
                for x in cx * cw..((cx + 1) * cw).min(w) {
                    let (x, y) = (x as i64, y as i64);
                    // Sobel divided by 8: the brightness derivative per pixel.
                    let gx = (at(x + 1, y - 1) + 2.0 * at(x + 1, y) + at(x + 1, y + 1)
                        - at(x - 1, y - 1)
                        - 2.0 * at(x - 1, y)
                        - at(x - 1, y + 1))
                        / 8.0;
                    let gy = (at(x - 1, y + 1) + 2.0 * at(x, y + 1) + at(x + 1, y + 1)
                        - at(x - 1, y - 1)
                        - 2.0 * at(x, y - 1)
                        - at(x + 1, y - 1))
                        / 8.0;
                    sxx += gx * gx;
                    syy += gy * gy;
                    sxy += gx * gy;
                    mag += gx.hypot(gy);
                }
            }
            // Sum of gradient magnitudes / cell side ≈ the contrast of the line crossing it.
            let strength = mag / ((cw + ch) as f32 / 2.0);
            let tr = sxx + syy;
            if tr <= 1e-9 {
                return None;
            }
            // Direction coherence: 1 — a single line, 0 — noise or texture.
            let coherence = ((sxx - syy).powi(2) + 4.0 * sxy * sxy).sqrt() / tr;
            if strength * coherence < threshold {
                return None;
            }
            // Gradient direction (y down) → line direction (perpendicular) → on-screen angle (y up).
            let grad = 0.5 * (2.0 * sxy).atan2(sxx - syy);
            let line = -(grad + std::f32::consts::FRAC_PI_2);
            let k = (line / std::f32::consts::FRAC_PI_4).round() as i64;
            Some(k.rem_euclid(4) as usize)
        })
        .collect()
}

/// Cell density accounting for contrast, inversion and light background.
fn density(p: &ParamMap, c: [f32; 3], bright_bg: bool) -> f32 {
    let k = (p.num("contrast") / 100.0) as f32;
    let mut l = ((lum(c) - 0.5) * k + 0.5).clamp(0.0, 1.0);
    if bright_bg {
        l = 1.0 - l;
    }
    if p.flag("invert") {
        l = 1.0 - l;
    }
    l
}

/// The cell's "ink" colour.
fn ink(p: &ParamMap, pal: &Palette, c: [f32; 3], bright_bg: bool, bg: Option<Rgb>) -> [u8; 3] {
    match p.text("color") {
        "image" => c.map(|v| v.round() as u8),
        "mono" => {
            if bright_bg {
                [0; 3]
            } else {
                [255; 3]
            }
        }
        _ => nearest(&pal.colors, c, bg),
    }
}

fn hash(seed: u64, a: u32, b: u32, k: u32) -> f32 {
    let mut z = seed
        ^ (a as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (b as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
        ^ (k as u64).wrapping_mul(0x1656_67B1_9E37_79F9);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((z ^ (z >> 31)) >> 11) as f32 / (1u64 << 53) as f32
}

/// The glyph cell of the ASCII effect for its `cellSize`.
fn ascii_glyph(p: &ParamMap) -> (u32, u32) {
    let font = custom_font(p.text("font")).unwrap_or_else(|| builtin_mono().clone());
    cell_metrics(&font, p.num("cellSize").round().max(2.0) as u32)
}

/// The ASCII grid for a picture (after "before effect").
pub fn ascii_grid(img: &Image, p: &ParamMap, pal: &Palette) -> Grid {
    ascii_grid_at(img, p, pal, 1.0)
}

/// The same for a picture `k` times larger than the one the settings were made for
/// (`cellSize` already enlarged): symbols are chosen by their look at the 1× size, so a
/// larger render picks the same characters.
pub fn ascii_grid_at(img: &Image, p: &ParamMap, pal: &Palette, k: f32) -> Grid {
    let (gw, gh) = ascii_glyph(p);
    let font = custom_font(p.text("font")).unwrap_or_else(|| builtin_mono().clone());
    let base = (p.num("cellSize") / k as f64).round().max(2.0) as u32;
    let (sw, sh) = if k == 1.0 {
        (gw, gh)
    } else {
        cell_metrics(&font, base)
    };
    let (cw, ch) = pitch(p, gw, gh);
    let (cols, rows, stats) = cell_stats(img, cw, ch);
    let (bg, bright_bg, bg_col) = background(p, pal);
    let set: Vec<char> = match p.text("charset") {
        "custom" if !p.text("chars").is_empty() => p.text("chars").chars().collect(),
        "my-shapes" if !crate::motion::shapes::user_shapes().is_empty() => own_glyph_set(),
        name => CHARSETS
            .iter()
            .find(|c| c.0 == name)
            .map_or(CHARSETS[0].1, |c| c.1)
            .chars()
            .collect(),
    };
    let phrase: Vec<char> = p.text("text").chars().collect();
    let text_mode = p.text("mode") == "text" && phrase.iter().any(|c| !c.is_whitespace());
    let tone = Tone::new(p, &stats, bright_bg);
    // Symbols — by the real coverage in the font; "by shape" — also density by region.
    let shape = (!text_mode && !set.is_empty()).then(|| {
        let regions = (p.text("placement") == "shape")
            .then(|| cell_regions(img, cw, ch, cols, rows, &|l| tone.density(l)));
        let edges = p.flag("edges").then(|| {
            let t = (p.num("edgeThreshold") / 100.0) as f32 * 0.5;
            cell_edges(img, cw, ch, cols, rows, &tone, t)
        });
        (
            glyph_shapes(&font, &set, sw, sh, p.flag("smooth")),
            regions,
            edges,
        )
    });
    let threshold = (p.num("threshold") / 100.0) as f32;
    let repeat = p.flag("repeat");
    // A space between repeats, unless the phrase ends with one.
    let gap_at_end = phrase.last().is_some_and(|c| c.is_whitespace());
    let mut cells = Vec::with_capacity(stats.len());
    let mut k = 0usize;
    let mut done = false;
    for cy in 0..rows {
        let mut skip_row = false;
        for cx in 0..cols {
            let c = stats[(cy * cols + cx) as usize];
            let d = tone.density(lum(c));
            let ch_ = if text_mode {
                // The phrase goes onto the "dark" cells in turn. Without repeat (the verse once) a new
                // phrase line is a new grid row; with repeat the text is continuous, line breaks are spaces.
                if done || skip_row || d < threshold {
                    ' '
                } else {
                    loop {
                        if k >= phrase.len() {
                            if repeat {
                                k = 0;
                                if !gap_at_end {
                                    break ' ';
                                }
                            } else {
                                done = true;
                                break ' ';
                            }
                        }
                        let n = phrase[k];
                        k += 1;
                        if n == '\n' {
                            if repeat {
                                break ' ';
                            }
                            skip_row = true;
                            break ' ';
                        }
                        if n != '\r' {
                            break n;
                        }
                    }
                }
            } else {
                // Symbols — after the loop (dithering needs neighbours).
                ' '
            };
            cells.push(Cell {
                ch: ch_,
                fg: ink(p, pal, c, bright_bg, bg_col),
                density: d,
            });
        }
    }
    if let Some((shapes, regions, edges)) = &shape {
        place_glyphs(
            p,
            shapes,
            regions.as_deref(),
            edges.as_deref(),
            cols,
            rows,
            &mut cells,
        );
    }
    Grid {
        cols,
        rows,
        cell_w: cw,
        cell_h: ch,
        glyph_w: gw,
        glyph_h: gh,
        cells,
        bg,
    }
}

/// Symbols by tone (or "by shape" when there are `regions`), edge lines (`edges`) and symbol
/// dithering (the tone error goes to neighbours, as in Floyd — Steinberg).
fn place_glyphs(
    p: &ParamMap,
    shapes: &[GlyphShape],
    regions: Option<&[[f32; NS]]>,
    edges: Option<&[Option<usize>]>,
    cols: u32,
    rows: u32,
    cells: &mut [Cell],
) {
    let detail = (p.num("detail") / 100.0) as f32;
    let (weight, gain) = if regions.is_some() {
        (detail * 2.0, 1.0 + detail * 1.5)
    } else {
        (0.0, 1.0)
    };
    let dither = p.flag("ditherChars");
    let (cols, rows) = (cols as usize, rows as usize);
    let mut err = vec![0.0f32; cols * rows];
    for cy in 0..rows {
        for cx in 0..cols {
            let i = cy * cols + cx;
            let v = regions.map_or([cells[i].density; NS], |r| r[i]);
            let m0 = v.iter().sum::<f32>() / NS as f32;
            if let Some(k) = edges.and_then(|e| e[i]) {
                // An edge line; its tone error is not spread — otherwise lines get "dirt" around them.
                cells[i].ch = EDGE_CHARS[k];
                cells[i].density = m0;
                continue;
            }
            let m = (m0 + err[i]).clamp(-0.5, 1.5);
            let g = best_glyph(shapes, &v, m, weight, gain);
            cells[i].ch = g.ch;
            cells[i].density = m0;
            if dither {
                let e = m - g.mean;
                let mut push = |dx: isize, dy: usize, k: f32| {
                    let x = cx as isize + dx;
                    if x >= 0 && (x as usize) < cols && cy + dy < rows {
                        err[(cy + dy) * cols + x as usize] += e * k;
                    }
                };
                push(1, 0, 7.0 / 16.0);
                push(-1, 1, 3.0 / 16.0);
                push(0, 1, 5.0 / 16.0);
                push(1, 1, 1.0 / 16.0);
            }
        }
    }
}

/// The grid of ASCII layer `id` for export: the input is the render of the layers below it (`render`) and "before effect".
/// `None` — no such layer, or it is not ASCII.
pub fn layer_grid(
    doc: &gc_core::Document,
    id: gc_core::LayerId,
    render: impl FnOnce(&gc_core::Document) -> Image,
) -> Option<Grid> {
    let mut below = doc.upto(id)?;
    let layer = below.layers.pop()?;
    let gc_core::LayerKind::Effect(e) = &layer.kind else {
        return None;
    };
    if e.algo_id != ASCII_META.id {
        return None;
    }
    let input = render(&below);
    let pre = crate::adjust::apply_adjustments(&input, &e.pre);
    let p = gc_core::params::sanitize(ASCII_META.controls, &e.params);
    let pal = e.palette.reduced(e.color_depth.clamp(2, 256));
    Some(ascii_grid(&pre, &p, &pal))
}

/// The grid text (`.txt`).
pub fn to_txt(g: &Grid) -> String {
    let mut s = g.lines().join("\n");
    s.push('\n');
    s
}

fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

/// Coloured HTML (`<pre>` with runs of the same colour).
pub fn to_html(g: &Grid, title: &str) -> String {
    let esc = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    };
    let bg = match g.bg {
        Background::Solid(c) => hex(c),
        Background::Dimmed => "#111111".into(),
    };
    let mut body = String::new();
    for y in 0..g.rows {
        let mut run: Option<([u8; 3], String)> = None;
        let flush = |run: &mut Option<([u8; 3], String)>, body: &mut String| {
            if let Some((c, t)) = run.take() {
                body.push_str(&format!(
                    "<span style=\"color:{}\">{}</span>",
                    hex(c),
                    esc(&t)
                ));
            }
        };
        for x in 0..g.cols {
            let c = g.at(x, y);
            if c.ch == ' ' {
                // Uncoloured spaces join the current run.
                match &mut run {
                    Some((_, t)) => t.push(' '),
                    None => body.push(' '),
                }
                continue;
            }
            match &mut run {
                Some((col, t)) if *col == c.fg => t.push(c.ch),
                _ => {
                    flush(&mut run, &mut body);
                    run = Some((c.fg, c.ch.to_string()));
                }
            }
        }
        flush(&mut run, &mut body);
        body.push('\n');
    }
    format!(
        "<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\"><title>{}</title></head>\n\
         <body style=\"margin:0;background:{bg}\">\n\
         <pre style=\"margin:0;padding:16px;font:{}px/{} monospace{}\">{body}</pre>\n\
         </body></html>\n",
        esc(title),
        g.glyph_h,
        g.cell_h as f32 / g.glyph_h.max(1) as f32,
        if g.cell_w == g.glyph_w {
            String::new()
        } else {
            format!(";letter-spacing:{}px", g.cell_w as i64 - g.glyph_w as i64)
        },
    )
}

/// The grid step with spacing between symbols (`spacingX`, `spacingY` in % of the symbol size).
fn pitch(p: &ParamMap, gw: u32, gh: u32) -> (u32, u32) {
    let f = |g: u32, s: f64| ((g as f64 * (1.0 + s / 100.0)).round() as u32).max(1);
    (f(gw, p.num("spacingX")), f(gh, p.num("spacingY")))
}

/// Symbol layout: grid step, size, rotation, jitter and random variations
/// (deterministic by seed).
struct Layout {
    /// Grid step (a cell together with spacing).
    pitch: (u32, u32),
    /// Symbol size at scale 1.
    glyph: (f32, f32),
    scale: f32,
    /// The largest extra stamp scale (in "Custom shape" — "Max size").
    grow: f32,
    size_rand: f32,
    rot: f32,
    rot_rand: f32,
    off_rand: f32,
    row_shift: f32,
    jitter: f32,
    seed: u64,
}

/// The transform of one cell: centre shift, rotation (sin, cos) and 1/scale.
#[derive(Clone, Copy)]
struct Xf {
    dx: f32,
    dy: f32,
    sin: f32,
    cos: f32,
    inv: f32,
}

impl Xf {
    /// A point relative to the cell centre → coordinates in the symbol space (centre — 0,0).
    fn map(&self, x: f32, y: f32) -> (f32, f32) {
        let (x, y) = (x - self.dx, y - self.dy);
        (
            (x * self.cos - y * self.sin) * self.inv,
            (x * self.sin + y * self.cos) * self.inv,
        )
    }
}

impl Layout {
    fn new(p: &ParamMap, seed: u64, pitch: (u32, u32), glyph: (f32, f32)) -> Self {
        let pc = |k: &str| (p.num(k) / 100.0) as f32;
        Self {
            pitch,
            glyph,
            scale: pc("glyphScale").max(0.01),
            grow: 1.0,
            size_rand: pc("sizeRandom").clamp(0.0, 1.0),
            rot: (p.num("rotation") as f32).to_radians(),
            rot_rand: (p.num("rotationRandom") as f32).to_radians(),
            off_rand: pc("offsetRandom"),
            row_shift: pc("rowShift"),
            jitter: pc("jitter"),
            seed,
        }
    }

    /// The largest symbol scale.
    fn max_scale(&self) -> f32 {
        self.scale * (1.0 + self.size_rand) * self.grow.max(1.0)
    }

    fn xf(&self, cx: u32, cy: u32) -> Xf {
        let (gw, gh) = self.glyph;
        let (pw, ph) = (self.pitch.0 as f32, self.pitch.1 as f32);
        let h = |k| hash(self.seed, cx, cy, k);
        let (mut a, mut dx, mut dy, mut s) = (self.rot, 0.0, 0.0, self.scale);
        if self.jitter > 0.0 {
            a += (h(1) - 0.5) * 2.0 * self.jitter * 0.7;
            dx += (h(2) - 0.5) * self.jitter * 0.5 * gw;
            dy += (h(3) - 0.5) * self.jitter * 0.5 * gh;
        }
        if self.rot_rand > 0.0 {
            a += (h(4) - 0.5) * 2.0 * self.rot_rand;
        }
        if self.size_rand > 0.0 {
            s *= 1.0 + (h(5) - 0.5) * 2.0 * self.size_rand;
        }
        if self.off_rand > 0.0 {
            dx += (h(6) - 0.5) * self.off_rand * pw;
            dy += (h(7) - 0.5) * self.off_rand * ph;
        }
        if cy % 2 == 1 {
            dx += self.row_shift * pw;
        }
        let (sin, cos) = (-a).sin_cos();
        Xf {
            dx,
            dy,
            sin,
            cos,
            inv: 1.0 / s.max(1e-3),
        }
    }

    /// How many neighbouring cells (in x, in y) a symbol can touch.
    fn reach(&self) -> (u32, u32) {
        let s = self.max_scale();
        let (hw, hh) = (self.glyph.0 * s / 2.0, self.glyph.1 * s / 2.0);
        let rotated = self.rot != 0.0 || self.rot_rand > 0.0 || self.jitter > 0.0;
        let (ex, ey) = if rotated {
            let r = hw.hypot(hh);
            (r, r)
        } else {
            (hw, hh)
        };
        let (pw, ph) = (self.pitch.0 as f32, self.pitch.1 as f32);
        let ex =
            ex + self.jitter * 0.25 * self.glyph.0 + self.off_rand * 0.5 * pw + self.row_shift * pw;
        let ey = ey + self.jitter * 0.25 * self.glyph.1 + self.off_rand * 0.5 * ph;
        let r = |e: f32, p: f32| (((e - p / 2.0) / p - 1e-4).ceil().max(0.0) as u32).min(3);
        (r(ex, pw), r(ey, ph))
    }
}

/// The shared grid render: background, then "ink" by coverage `cover(cell, u, v)` (u, v — in the
/// cell's symbol space). A symbol may reach into neighbouring cells — the densest is taken.
fn paint(
    img: &Image,
    grid: &Grid,
    smooth: bool,
    lay: &Layout,
    cover: &(dyn Fn(&Cell, f32, f32) -> f32 + Sync),
) -> Image {
    let (w, _) = img.dimensions();
    let mut out = img.clone();
    let (cw, ch) = (grid.cell_w, grid.cell_h);
    let (cols, rows) = (grid.cols, grid.rows);
    let xfs: Vec<Xf> = (0..cols * rows)
        .map(|i| lay.xf(i % cols, i / cols))
        .collect();
    let (rx, ry) = lay.reach();
    out.par_chunks_mut((w * 4) as usize)
        .enumerate()
        .for_each(|(y, row)| {
            let y = y as u32;
            let cy = y / ch;
            for x in 0..w {
                let cx = x / cw;
                let px = &mut row[(x * 4) as usize..(x * 4 + 4) as usize];
                let bg = match grid.bg {
                    Background::Solid(c) => c.map(|v| v as f32),
                    Background::Dimmed => [px[0], px[1], px[2]].map(|v| v as f32 * 0.3),
                };
                let (mut k, mut fg) = (0.0f32, grid.at(cx, cy).fg);
                for ny in cy.saturating_sub(ry)..=(cy + ry).min(rows - 1) {
                    for nx in cx.saturating_sub(rx)..=(cx + rx).min(cols - 1) {
                        let cell = grid.at(nx, ny);
                        let lx = (x as i64 - (nx * cw) as i64) as f32 + 0.5 - cw as f32 / 2.0;
                        let ly = (y as i64 - (ny * ch) as i64) as f32 + 0.5 - ch as f32 / 2.0;
                        let (u, v) = xfs[(ny * cols + nx) as usize].map(lx, ly);
                        let c = cover(cell, u, v).clamp(0.0, 1.0);
                        if c > k {
                            (k, fg) = (c, cell.fg);
                        }
                    }
                }
                if !smooth {
                    k = if k >= 0.5 { 1.0 } else { 0.0 };
                }
                for i in 0..3 {
                    px[i] = (bg[i] + (fg[i] as f32 - bg[i]) * k).round() as u8;
                }
            }
        });
    out
}

/// Whether a control makes sense for the current parameters (extra ones are hidden in Properties).
pub fn control_shown(effect: &str, control: &str, p: &ParamMap) -> bool {
    let text = p.text("mode") == "text";
    match (effect, control) {
        ("ascii", "charset" | "placement") => !text,
        ("ascii", "detail") => !text && p.text("placement") == "shape",
        ("ascii", "ditherChars" | "edges") => !text,
        ("ascii", "edgeThreshold") => !text && p.flag("edges"),
        ("ascii", "chars") => !text && p.text("charset") == "custom",
        ("ascii", "text" | "repeat" | "threshold") => text,
        ("shape-grid", "symbol") => p.text("source") != "image",
        ("shape-grid", "image") => p.text("source") == "image",
        ("shape-grid", "minSize") => p.flag("sizeByBrightness"),
        ("tone-shapes", "featherPattern") => p.num("feather") > 0.0,
        ("led-screen", c) => crate::motion::led_control_shown(c, p),
        ("floating-shapes", c) => crate::motion::floating_control_shown(c, p),
        ("ornaments", c) => crate::motion::ornament_control_shown(c, p),
        _ => true,
    }
}

// ---------- ASCII ----------

pub struct Ascii;

static ASCII_META: EffectMeta = EffectMeta {
    id: "ascii",
    name: "ASCII",
    category: Category::Text,
    description: "Picture made of characters: brightness picks the symbol, or your text fills the dark areas.",
    features: Features {
        palette: true,
        depth: true,
        dpi: false,
        lum: false,
    },
    controls: &[
        dropdown("mode", "Mode", &["brightness", "text"], "brightness"),
        dropdown(
            "placement",
            "Placement",
            &["brightness", "shape"],
            "brightness",
        ),
        slider("detail", "Detail", 0.0, 100.0, 1.0, 60.0),
        toggle("ditherChars", "Dither Chars", false),
        toggle("edges", "Edge Lines", false),
        slider("edgeThreshold", "Edge Threshold", 0.0, 100.0, 1.0, 30.0),
        dropdown(
            "charset",
            "Charset",
            &[
                "standard",
                "detailed",
                "blocks",
                "binary",
                "dense",
                "custom",
                "my-shapes",
            ],
            "standard",
        ),
        text("chars", "Custom Chars", " .:-=+*#%@", 96, false),
        text("text", "Text", "GLITCH CRAFT ", 2000, true),
        toggle("repeat", "Repeat Text", true),
        slider("threshold", "Text Threshold", 0.0, 100.0, 1.0, 25.0),
        slider("cellSize", "Cell Size", 4.0, 64.0, 1.0, 12.0).px(),
        toggle("autoLevels", "Auto Levels", true),
        slider("brightness", "Brightness", -100.0, 100.0, 1.0, 0.0),
        dropdown("color", "Color", &["palette", "image", "mono"], "palette"),
        dropdown(
            "background",
            "Background",
            &["palette", "black", "white", "dimmed"],
            "palette",
        ),
        slider("contrast", "Contrast", 20.0, 300.0, 1.0, 100.0),
        toggle("invert", "Invert", false),
        slider("jitter", "Jitter", 0.0, 100.0, 1.0, 0.0),
        slider("spacingX", "Char Spacing", -50.0, 300.0, 1.0, 0.0),
        slider("spacingY", "Row Spacing", -50.0, 300.0, 1.0, 0.0),
        slider("glyphScale", "Symbol Size", 10.0, 400.0, 1.0, 100.0),
        slider("sizeRandom", "Size Variety", 0.0, 100.0, 1.0, 0.0),
        slider("rotation", "Rotation", -180.0, 180.0, 1.0, 0.0),
        slider("rotationRandom", "Random Rotation", 0.0, 180.0, 1.0, 0.0),
        slider("offsetRandom", "Random Offset", 0.0, 100.0, 1.0, 0.0),
        slider("rowShift", "Row Offset", 0.0, 100.0, 1.0, 0.0),
        toggle("smooth", "Smooth Edges", false),
        file("font", "Font", FileKind::Font),
    ],
};

impl Effect for Ascii {
    fn cell(&self, p: &ParamMap) -> Option<(u32, u32)> {
        let (gw, gh) = ascii_glyph(p);
        Some(pitch(p, gw, gh))
    }
    fn meta(&self) -> &EffectMeta {
        &ASCII_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if img.width() == 0 || img.height() == 0 {
            return img.clone();
        }
        let grid = ascii_grid_at(img, p, ctx.palette, ctx.scale);
        let font = custom_font(p.text("font")).unwrap_or_else(|| builtin_mono().clone());
        let (gw, gh) = (grid.glyph_w, grid.glyph_h);
        let lay = Layout::new(
            p,
            ctx.seed,
            (grid.cell_w, grid.cell_h),
            (gw as f32, gh as f32),
        );
        // Enlarged symbols come from larger bitmaps so the edges stay sharp.
        let o = lay.max_scale().ceil().clamp(1.0, 4.0) as u32;
        let mut glyphs: HashMap<char, Bitmap> = HashMap::new();
        for c in &grid.cells {
            glyphs
                .entry(c.ch)
                .or_insert_with(|| ascii_cell(&font, c.ch, gw * o, gh * o));
        }
        let (of, hw, hh) = (o as f32, (gw * o) as f32 / 2.0, (gh * o) as f32 / 2.0);
        paint(img, &grid, p.flag("smooth"), &lay, &|cell, u, v| {
            if cell.ch == ' ' {
                return 0.0;
            }
            glyphs[&cell.ch].sample(u * of + hw, v * of + hh)
        })
    }
}

// ---------- Custom shape ----------

pub struct ShapeGrid;

static SHAPE_META: EffectMeta = EffectMeta {
    id: "shape-grid",
    name: "Custom Shape",
    category: Category::Text,
    description: "Grid of your own shape — a symbol, an emoji or a PNG — sized by brightness.",
    features: Features {
        palette: true,
        depth: true,
        dpi: false,
        lum: false,
    },
    controls: &[
        dropdown("source", "Source", &["symbol", "image"], "symbol"),
        text("symbol", "Symbol", "★", 4, false),
        file("image", "Image", FileKind::Image),
        slider("cellSize", "Cell Size", 4.0, 96.0, 1.0, 16.0).px(),
        toggle("sizeByBrightness", "Size by Brightness", true),
        slider("minSize", "Min Size", 0.0, 100.0, 1.0, 10.0),
        slider("maxSize", "Max Size", 10.0, 150.0, 1.0, 100.0),
        dropdown("color", "Color", &["palette", "image", "mono"], "palette"),
        dropdown(
            "background",
            "Background",
            &["palette", "black", "white", "dimmed"],
            "palette",
        ),
        slider("contrast", "Contrast", 20.0, 300.0, 1.0, 100.0),
        toggle("invert", "Invert", false),
        slider("jitter", "Jitter", 0.0, 100.0, 1.0, 0.0),
        slider("spacingX", "Char Spacing", -50.0, 300.0, 1.0, 0.0),
        slider("spacingY", "Row Spacing", -50.0, 300.0, 1.0, 0.0),
        slider("glyphScale", "Symbol Size", 10.0, 400.0, 1.0, 100.0),
        slider("sizeRandom", "Size Variety", 0.0, 100.0, 1.0, 0.0),
        slider("rotation", "Rotation", -180.0, 180.0, 1.0, 0.0),
        slider("rotationRandom", "Random Rotation", 0.0, 180.0, 1.0, 0.0),
        slider("offsetRandom", "Random Offset", 0.0, 100.0, 1.0, 0.0),
        slider("rowShift", "Row Offset", 0.0, 100.0, 1.0, 0.0),
        toggle("smooth", "Smooth Edges", false),
    ],
};

const STAMP: u32 = 128;

impl Effect for ShapeGrid {
    fn cell(&self, p: &ParamMap) -> Option<(u32, u32)> {
        let cell = p.num("cellSize").round().max(2.0) as u32;
        Some(pitch(p, cell, cell))
    }
    fn meta(&self) -> &EffectMeta {
        &SHAPE_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if img.width() == 0 || img.height() == 0 {
            return img.clone();
        }
        let stamp = (p.text("source") == "image")
            .then(|| image_stamp(p.text("image"), STAMP))
            .flatten()
            .unwrap_or_else(|| {
                let sym = p.text("symbol").chars().next().unwrap_or('●');
                glyph_fit(builtin_mono(), sym, STAMP)
            });
        let cell = p.num("cellSize").round().max(2.0) as u32;
        let (pw, ph) = pitch(p, cell, cell);
        let (cols, rows, stats) = cell_stats(img, pw, ph);
        let pal = ctx.palette;
        let (bg, bright_bg, bg_col) = background(p, pal);
        let cells = stats
            .iter()
            .map(|c| Cell {
                ch: ' ',
                fg: ink(p, pal, *c, bright_bg, bg_col),
                density: density(p, *c, bright_bg),
            })
            .collect();
        let grid = Grid {
            cols,
            rows,
            cell_w: pw,
            cell_h: ph,
            glyph_w: cell,
            glyph_h: cell,
            cells,
            bg,
        };
        let by_size = p.flag("sizeByBrightness");
        let (lo, hi) = (
            (p.num("minSize") / 100.0) as f32,
            (p.num("maxSize") / 100.0) as f32,
        );
        let cf = cell as f32;
        let mut lay = Layout::new(p, ctx.seed, (pw, ph), (cf, cf));
        lay.grow = hi.max(lo);
        paint(img, &grid, p.flag("smooth"), &lay, &|c, u, v| {
            let (size, alpha) = if by_size {
                (lo + (hi - lo.min(hi)) * c.density, 1.0)
            } else {
                (hi, c.density)
            };
            if size <= 0.001 || c.density <= 0.0 {
                return 0.0;
            }
            let k = STAMP as f32 / (size * cf);
            stamp.sample(u * k + STAMP as f32 / 2.0, v * k + STAMP as f32 / 2.0) * alpha
        })
    }
}

// ---------- Tone shapes ----------

pub struct ToneShapes;

/// Ready-made shape sets for the tone bands, from the darkest band to the lightest.
const TONE_SETS: &[&str] = &[
    "custom",
    "geometric",
    "dots",
    "hatching",
    "stars",
    "halloween",
    "pixel",
];

fn tone_set(set: &str) -> Option<&'static [&'static str]> {
    Some(match set {
        "geometric" => &["triangle", "diamond", "hexagon", "octagon", "square"],
        "dots" => &["circle"],
        "hatching" => &["slash", "cross", "hash", "square"],
        "stars" => &["sparkle", "star4", "star", "star6"],
        "halloween" => &["bat", "ghost", "skull", "pumpkin"],
        "pixel" => &["plus", "pixel-heart", "square"],
        _ => return None,
    })
}

/// The shape of each band: its own, or — with a shape set — the set spread over the bands
/// that are not empty (darker bands take the first shapes).
fn band_shapes(bands: &[gc_core::bands::Band], set: &str) -> Vec<String> {
    let Some(list) = tone_set(set) else {
        return bands.iter().map(|b| b.shape.clone()).collect();
    };
    let filled = bands.iter().filter(|b| b.shape != "none").count().max(1);
    let mut j = 0;
    bands
        .iter()
        .map(|b| {
            if b.shape == "none" {
                return b.shape.clone();
            }
            let s = list[(j * list.len() / filled).min(list.len() - 1)];
            j += 1;
            s.to_string()
        })
        .collect()
}

/// Ordered (Bayer 4×4) thresholds for feathering the band boundaries.
const BAYER4: [f32; 16] = [
    0.0, 8.0, 2.0, 10.0, 12.0, 4.0, 14.0, 6.0, 3.0, 11.0, 1.0, 9.0, 15.0, 7.0, 13.0, 5.0,
];

static TONE_META: EffectMeta = EffectMeta {
    id: "tone-shapes",
    name: "Tone Shapes",
    category: Category::Text,
    description: "Splits the tones into bands and draws each band with its own shape, size and width.",
    features: Features {
        palette: true,
        depth: true,
        dpi: false,
        lum: false,
    },
    controls: &[
        bands("bands", "Tone Bands", gc_core::bands::DEFAULT),
        dropdown("shapeSet", "Shape Set", TONE_SETS, "custom"),
        slider("feather", "Feather", 0.0, 100.0, 1.0, 35.0),
        dropdown(
            "featherPattern",
            "Feather Pattern",
            &["ordered", "scatter"],
            "ordered",
        ),
        toggle("invert", "Invert Tones", false),
        slider("cellSize", "Cell Size", 4.0, 96.0, 1.0, 14.0).px(),
        slider("shapeSize", "Shape Size", 10.0, 200.0, 1.0, 100.0),
        slider("toneScaling", "Tone Scaling", 0.0, 100.0, 1.0, 0.0),
        dropdown("layout", "Layout", &["grid", "brick", "honeycomb"], "grid"),
        dial("rotation", "Rotation", 0.0),
        slider("rotationJitter", "Rotation Jitter", 0.0, 180.0, 1.0, 0.0),
        slider("scatter", "Scatter", 0.0, 100.0, 1.0, 0.0),
        dropdown("color", "Color", &["palette", "image", "mono"], "palette"),
        dropdown(
            "background",
            "Background",
            &["palette", "black", "white", "dimmed"],
            "palette",
        ),
        slider("contrast", "Contrast", 20.0, 300.0, 1.0, 100.0),
        toggle("smooth", "Smooth Edges", false),
    ],
};

impl Effect for ToneShapes {
    fn cell(&self, p: &ParamMap) -> Option<(u32, u32)> {
        // Brick and honeycomb rows are shifted: not one grid.
        let cell = p.num("cellSize").round().max(2.0) as u32;
        (p.text("layout") == "grid").then_some((cell, cell))
    }
    fn meta(&self) -> &EffectMeta {
        &TONE_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if img.width() == 0 || img.height() == 0 {
            return img.clone();
        }
        let bands = gc_core::bands::parse(p.text("bands"));
        let shapes = band_shapes(&bands, p.text("shapeSet"));
        let cell = p.num("cellSize").round().max(2.0) as u32;
        let layout = p.text("layout");
        // Honeycomb rows sit closer, as hexagons do.
        let row = if layout == "honeycomb" {
            ((cell as f32 * 0.866).round() as u32).max(1)
        } else {
            cell
        };
        let (cols, rows, stats) = cell_stats(img, cell, row);
        let pal = ctx.palette;
        let (bg, bright_bg, bg_col) = background(p, pal);
        let feather = (p.num("feather") / 100.0) as f32 * 80.0;
        let scatter = p.text("featherPattern") == "scatter";
        let cells = stats
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let (cx, cy) = (i as u32 % cols, i as u32 / cols);
                let t = density(p, *c, bright_bg);
                // Near a band boundary some cells take the neighbouring band.
                let r = if scatter {
                    hash(ctx.seed, cx, cy, 11) - 0.5
                } else {
                    (BAYER4[((cy % 4) * 4 + cx % 4) as usize] + 0.5) / 16.0 - 0.5
                };
                let band =
                    gc_core::bands::band_at(&bands, (t * 255.0 + r * feather).clamp(0.0, 255.0));
                Cell {
                    ch: char::from(b'0' + band as u8),
                    fg: ink(p, pal, *c, bright_bg, bg_col),
                    density: t,
                }
            })
            .collect();
        let grid = Grid {
            cols,
            rows,
            cell_w: cell,
            cell_h: row,
            glyph_w: cell,
            glyph_h: cell,
            cells,
            bg,
        };
        let cf = cell as f32;
        let mut lay = Layout::new(p, ctx.seed, (cell, row), (cf, cf));
        lay.scale = (p.num("shapeSize") / 100.0).max(0.01) as f32;
        lay.rot_rand = (p.num("rotationJitter") as f32).to_radians();
        lay.off_rand = (p.num("scatter") / 100.0) as f32;
        lay.row_shift = if layout == "grid" { 0.0 } else { 0.5 };
        lay.grow = bands
            .iter()
            .map(|b| b.size / 100.0 * (b.width / 100.0).max(1.0))
            .fold(0.01, f32::max);
        let ts = (p.num("toneScaling") / 100.0) as f32;
        let scale = lay.scale;
        paint(img, &grid, p.flag("smooth"), &lay, &|c, u, v| {
            let i = (c.ch as u32).wrapping_sub('0' as u32) as usize;
            let (Some(b), Some(name)) = (bands.get(i), shapes.get(i)) else {
                return 0.0;
            };
            if name == "none" {
                return 0.0;
            }
            let k = 1.0 - ts + ts * (0.25 + 0.75 * c.density);
            let hy = cf * 0.5 * b.size / 100.0 * k;
            let hx = hy * b.width / 100.0;
            if hy < 0.05 {
                return 0.0;
            }
            // The distance in output pixels → anti-aliased coverage.
            0.5 - shape_sd(name, u / hx, -v / hy) * hx.min(hy) * scale
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gc_core::params::defaults;

    fn grad(w: u32, h: u32) -> Image {
        Image::from_fn(w, h, |x, _| {
            let v = (x * 255 / w.max(1)) as u8;
            image::Rgba([v, v / 2, 255 - v, 200])
        })
    }

    fn pal() -> Palette {
        gc_palette::builtin()[0].clone()
    }

    #[test]
    fn builtin_fonts_have_the_charsets() {
        for (_, set) in CHARSETS {
            for c in set.chars().filter(|c| *c != ' ') {
                assert!(builtin_mono().glyph_id(c).0 != 0, "Hack lacks {c:?}");
            }
        }
        assert!(font_for(builtin_mono(), '★').is_some());
        assert!(font_for(builtin_mono(), '😀').is_some());
    }

    #[test]
    fn brightness_maps_to_denser_chars() {
        let p = defaults(ASCII_META.controls)
            .with("background", "black")
            .with("cellSize", 10.0);
        let gray = Image::from_fn(400, 40, |x, _| {
            let v = (x * 255 / 399) as u8;
            image::Rgba([v, v, v, 255])
        });
        let g = ascii_grid(&gray, &p, &pal());
        assert_eq!((g.cols, g.rows), (400u32.div_ceil(g.cell_w), 4));
        let line = &g.lines()[0];
        assert!(line.starts_with(' '), "{line:?}");
        assert!(line.ends_with('@') || line.ends_with('%'), "{line:?}");
    }

    #[test]
    fn text_mode_lays_phrase_in_order_and_once() {
        let img = Image::from_pixel(200, 40, image::Rgba([255, 255, 255, 255]));
        let p = defaults(ASCII_META.controls)
            .with("mode", "text")
            .with("background", "black")
            .with("text", "AB\nCD")
            .with("repeat", false)
            .with("cellSize", 10.0);
        let g = ascii_grid(&img, &p, &pal());
        let lines = g.lines();
        assert_eq!(lines[0], "AB");
        assert_eq!(lines[1], "CD");
        assert!(lines[2..].iter().all(|l| l.is_empty()));
        // With repeat the text is continuous: phrase lines and repeats are separated by spaces.
        let g = ascii_grid(&img, &p.clone().with("repeat", true), &pal());
        assert!(
            g.lines()[0].starts_with("AB CD AB CD"),
            "{:?}",
            g.lines()[0]
        );
        let g = ascii_grid(
            &img,
            &p.clone().with("repeat", true).with("text", "xy"),
            &pal(),
        );
        // No gaps: each row is filled to the edge (the last space trims `lines`).
        assert!(g.lines().iter().all(|l| l.len() as u32 + 1 >= g.cols));
    }

    #[test]
    fn layer_grid_and_exports_match_the_grid() {
        use gc_core::{Document, EffectInstance, Layer, LayerKind};
        let src = Image::from_fn(120, 48, |x, _| {
            let v = (x * 2) as u8;
            image::Rgba([v, v, v, 255])
        });
        let mut doc = Document::new(src.clone());
        let id = doc.alloc_id();
        let mut e = EffectInstance::new("ascii");
        e.params = e.params.clone().with("text", "<a&b>").with("mode", "text");
        doc.layers
            .push(Layer::new(id, "ASCII", LayerKind::Effect(Box::new(e))));
        let g = layer_grid(&doc, id, |d| {
            assert!(d.layers.is_empty(), "input excludes the layer itself");
            (*d.source).clone()
        })
        .expect("ascii layer");
        let txt = to_txt(&g);
        assert_eq!(txt.lines().count() as u32, g.rows);
        assert_eq!(txt.lines().next().unwrap(), g.lines()[0]);
        let html = to_html(&g, "t");
        assert!(html.contains("&lt;a&amp;b&gt;"), "escaped phrase");
        assert!(!html.contains("<a&b>"));
        // HTML text without tags — the same rows.
        let pre = &html[html.find("<pre").unwrap()..html.find("</pre>").unwrap()];
        let pre = &pre[pre.find('>').unwrap() + 1..];
        let mut plain = String::new();
        let mut tag = false;
        for c in pre.chars() {
            match c {
                '<' => tag = true,
                '>' => tag = false,
                c if !tag => plain.push(c),
                _ => {}
            }
        }
        let plain = plain
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&amp;", "&");
        let lines: Vec<&str> = plain.lines().map(str::trim_end).collect();
        assert_eq!(lines, g.lines());
        // A non-ASCII layer — None.
        let id2 = doc.alloc_id();
        doc.layers.push(Layer::new(
            id2,
            "B",
            LayerKind::Effect(Box::new(EffectInstance::new("atkinson"))),
        ));
        assert!(layer_grid(&doc, id2, |d| (*d.source).clone()).is_none());
    }

    #[test]
    fn auto_levels_use_the_whole_charset() {
        // A faint 100–150 gradient: without levels only the middle of the set, with levels from " " to "@".
        let dull = Image::from_fn(400, 40, |x, _| {
            let v = (100 + x * 50 / 399) as u8;
            image::Rgba([v, v, v, 255])
        });
        let p = defaults(ASCII_META.controls)
            .with("background", "black")
            .with("cellSize", 10.0);
        let line = ascii_grid(&dull, &p, &pal()).lines()[0].clone();
        assert!(line.starts_with(' ') && line.ends_with('@'), "{line:?}");
        let flat =
            ascii_grid(&dull, &p.clone().with("autoLevels", false), &pal()).lines()[0].clone();
        assert!(!flat.starts_with(' ') && !flat.contains('@'), "{flat:?}");
        // Brightness shifts the tone.
        let dark = ascii_grid(&dull, &p.clone().with("brightness", -100.0), &pal());
        assert!(dark.lines()[0].trim().is_empty(), "{:?}", dark.lines()[0]);
    }

    #[test]
    fn glyph_tone_follows_real_coverage_not_charset_order() {
        // A set in the "wrong" order: light cells still get the densest character.
        let p = defaults(ASCII_META.controls)
            .with("background", "black")
            .with("charset", "custom")
            .with("chars", "@. ")
            .with("cellSize", 10.0);
        let white = Image::from_pixel(100, 20, image::Rgba([255, 255, 255, 255]));
        let black = Image::from_pixel(100, 20, image::Rgba([0, 0, 0, 255]));
        let p = p.with("autoLevels", false);
        assert!(
            ascii_grid(&white, &p, &pal()).lines()[0]
                .chars()
                .all(|c| c == '@')
        );
        assert!(ascii_grid(&black, &p, &pal()).lines()[0].is_empty());
    }

    #[test]
    fn edge_lines_follow_the_direction() {
        let p = defaults(ASCII_META.controls)
            .with("background", "black")
            .with("edges", true)
            // Blocks — so that the tone characters do not coincide with the edge characters.
            .with("charset", "blocks")
            .with("cellSize", 12.0);
        let edge_chars = |img: &Image| -> Vec<char> {
            let g = ascii_grid(img, &p, &pal());
            g.cells
                .iter()
                .map(|c| c.ch)
                .filter(|c| EDGE_CHARS.contains(c))
                .collect()
        };
        let only = |v: Vec<char>, want: char| {
            assert!(!v.is_empty(), "no edge for {want:?}");
            assert!(v.iter().all(|c| *c == want), "{want:?}: {v:?}");
        };
        let px = |on: bool| {
            let v = if on { 230 } else { 20 };
            image::Rgba([v, v, v, 255])
        };
        only(
            edge_chars(&Image::from_fn(240, 240, |x, _| px(x > 117))),
            '|',
        );
        only(
            edge_chars(&Image::from_fn(240, 240, |_, y| px(y > 117))),
            '-',
        );
        // y down: the x = y border on screen goes from top left to bottom right — "\".
        only(
            edge_chars(&Image::from_fn(240, 240, |x, y| px(x > y))),
            '\\',
        );
        only(
            edge_chars(&Image::from_fn(240, 240, |x, y| px(x + y > 240))),
            '/',
        );
        // A flat fill and no "Edge lines" — no lines at all.
        assert!(edge_chars(&Image::from_pixel(120, 120, px(true))).is_empty());
        let g = ascii_grid(
            &Image::from_fn(240, 240, |x, _| px(x > 117)),
            &p.clone().with("edges", false),
            &pal(),
        );
        assert!(!g.cells.iter().any(|c| c.ch == '|'));
    }

    #[test]
    fn irrelevant_controls_are_hidden() {
        let p = defaults(ASCII_META.controls);
        assert!(control_shown("ascii", "charset", &p));
        assert!(!control_shown("ascii", "chars", &p));
        assert!(!control_shown("ascii", "text", &p));
        let p = p.with("mode", "text");
        assert!(control_shown("ascii", "text", &p) && !control_shown("ascii", "charset", &p));
        let s = defaults(SHAPE_META.controls);
        assert!(control_shown("shape-grid", "symbol", &s));
        assert!(!control_shown("shape-grid", "image", &s));
        assert!(control_shown("atkinson", "anything", &s));
        let p = defaults(ASCII_META.controls);
        assert!(
            control_shown("ascii", "ditherChars", &p),
            "dither works by brightness too"
        );
        assert!(
            !control_shown("ascii", "detail", &p) && !control_shown("ascii", "edgeThreshold", &p)
        );
        let p = p.with("edges", true).with("placement", "shape");
        assert!(
            control_shown("ascii", "detail", &p) && control_shown("ascii", "edgeThreshold", &p)
        );
        // All named controls really exist.
        for (m, ids) in [
            (
                &ASCII_META,
                &[
                    "charset",
                    "chars",
                    "text",
                    "repeat",
                    "threshold",
                    "detail",
                    "ditherChars",
                    "edges",
                    "edgeThreshold",
                ][..],
            ),
            (&SHAPE_META, &["symbol", "image", "minSize"][..]),
        ] {
            for id in ids {
                assert!(m.controls.iter().any(|c| c.id == *id), "{id}");
            }
        }
    }

    #[test]
    fn spacing_sets_the_pitch_and_big_symbols_reach_neighbours() {
        let base = defaults(ASCII_META.controls)
            .with("background", "black")
            .with("cellSize", 10.0);
        let g0 = ascii_grid(&grad(200, 60), &base, &pal());
        assert_eq!((g0.cell_w, g0.cell_h), (g0.glyph_w, g0.glyph_h));
        let p = base.clone().with("spacingX", 100.0).with("spacingY", 50.0);
        let g = ascii_grid(&grad(200, 60), &p, &pal());
        assert_eq!((g.glyph_w, g.glyph_h), (g0.glyph_w, g0.glyph_h));
        assert_eq!(g.cell_w, g.glyph_w * 2);
        assert_eq!(g.cell_h, 15);
        assert!(g.cols < g0.cols && g.rows < g0.rows);
        assert!(to_html(&g, "t").contains("letter-spacing"));
        assert!(!to_html(&g0, "t").contains("letter-spacing"));

        let glyph = (6.0, 10.0);
        assert_eq!(Layout::new(&base, 1, (6, 10), glyph).reach(), (0, 0));
        let big = base.clone().with("glyphScale", 300.0);
        let (rx, ry) = Layout::new(&big, 1, (6, 10), glyph).reach();
        assert!(rx >= 1 && ry >= 1);
        // An enlarged symbol is drawn past its own cell too (the neighbour is empty).
        let one = Image::from_fn(60, 60, |x, y| {
            let v = if (20..40).contains(&x) && (20..40).contains(&y) {
                255
            } else {
                0
            };
            image::Rgba([v, v, v, 255])
        });
        let ctx = EffectCtx {
            palette: &pal(),
            seed: 1,
            phase: 0.0,
            accel: None,
            scale: 1.0,
            objects: None,
            probe: None,
        };
        let sg = defaults(SHAPE_META.controls)
            .with("background", "black")
            .with("symbol", "■")
            .with("cellSize", 20.0)
            .with("sizeByBrightness", false);
        let lit = |img: &Image| (0..60).filter(|&x| img.get_pixel(x, 30)[0] > 128).count();
        let small = ShapeGrid.apply(&one, &ctx, &sg);
        let large = ShapeGrid.apply(&one, &ctx, &sg.with("glyphScale", 250.0));
        assert!(
            lit(&large) > lit(&small) + 15,
            "{} {}",
            lit(&large),
            lit(&small)
        );
    }

    #[test]
    fn system_fonts_load_by_family() {
        assert!(custom_font("sys:No Such Font Family 123").is_none());
        if let Some(f) = crate::typeset::families().first() {
            assert!(custom_font(&format!("{SYSTEM_FONT}{f}")).is_some(), "{f}");
        }
    }

    #[test]
    fn missing_glyph_and_bad_font_fall_back() {
        let p = defaults(ASCII_META.controls)
            .with("charset", "custom")
            .with("chars", " \u{E000}")
            .with("font", "Z:/no/such.ttf");
        let ctx = EffectCtx {
            palette: &pal(),
            seed: 1,
            phase: 0.0,
            accel: None,
            scale: 1.0,
            objects: None,
            probe: None,
        };
        let out = Ascii.apply(&grad(64, 32), &ctx, &p);
        assert_eq!(out.dimensions(), (64, 32));
    }

    #[test]
    fn shapes_grow_with_brightness_and_png_stamp_works() {
        let pal = pal();
        let ctx = EffectCtx {
            palette: &pal,
            seed: 3,
            phase: 0.0,
            accel: None,
            scale: 1.0,
            objects: None,
            probe: None,
        };
        let p = defaults(SHAPE_META.controls)
            .with("background", "black")
            .with("color", "mono")
            .with("symbol", "●");
        let out = ShapeGrid.apply(&grad(320, 32), &ctx, &p);
        let ink = |x0: u32| {
            (x0..x0 + 32)
                .flat_map(|x| (0..32).map(move |y| (x, y)))
                .filter(|&(x, y)| out.get_pixel(x, y)[0] > 128)
                .count()
        };
        assert!(ink(288) > ink(32) * 2, "{} vs {}", ink(288), ink(32));
        // PNG stamp: a square with transparency.
        let dir = std::env::temp_dir().join(format!("gc-stamp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = dir.join("sq.png");
        Image::from_fn(16, 16, |x, y| {
            let inside = (4..12).contains(&x) && (4..12).contains(&y);
            image::Rgba([0, 0, 0, if inside { 255 } else { 0 }])
        })
        .save(&png)
        .unwrap();
        let p2 = p
            .clone()
            .with("source", "image")
            .with("image", png.display().to_string().as_str());
        let out2 = ShapeGrid.apply(&grad(320, 32), &ctx, &p2);
        assert_ne!(out2, out);
        // An SVG stamp: the same square drawn as a vector.
        let svg = dir.join("sq.svg");
        std::fs::write(
            &svg,
            r#"<svg viewBox="0 0 16 16"><rect x="4" y="4" width="8" height="8"/></svg>"#,
        )
        .unwrap();
        let p3 = p2.clone().with("image", svg.display().to_string().as_str());
        let out3 = ShapeGrid.apply(&grad(320, 32), &ctx, &p3);
        assert_ne!(out3, out);
        let diff = out3
            .pixels()
            .zip(out2.pixels())
            .filter(|(a, b)| a[0].abs_diff(b[0]) > 64)
            .count();
        assert!(
            diff < 320 * 32 / 20,
            "the SVG square looks like the PNG one: {diff}"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn ascii_draws_own_svg_shapes_as_its_characters() {
        let _one = crate::motion::shapes::TEST_USER_DIR
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("gc-ascii-own-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("full.svg"),
            r#"<svg viewBox="0 0 2 2"><rect width="2" height="2"/></svg>"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("dot.svg"),
            r#"<svg viewBox="0 0 8 8"><circle cx="4" cy="4" r="2.5"/></svg>"#,
        )
        .unwrap();
        crate::motion::shapes::set_user_dir(Some(dir.clone()));
        let pal = pal();
        let p = defaults(ASCII_META.controls).with("charset", "my-shapes");
        let g = ascii_grid(&grad(240, 48), &p, &pal);
        let own: Vec<char> = (0..2)
            .filter_map(|i| char::from_u32(OWN_GLYPH + i))
            .collect();
        assert!(g.cells.iter().all(|c| c.ch == ' ' || own.contains(&c.ch)));
        let used: Vec<char> = g.cells.iter().map(|c| c.ch).collect();
        assert!(
            own.iter().all(|o| used.contains(o)),
            "both are used: {used:?}"
        );
        // The cell of the full square is all ink; the dot's is mostly empty.
        let font = builtin_mono().clone();
        let full = ascii_cell(&font, own[1], 10, 16);
        let dot = ascii_cell(&font, own[0], 10, 16);
        let ink = |b: &Bitmap| b.data.iter().sum::<f32>();
        assert!(
            ink(&full) > 80.0 && ink(&dot) < 50.0,
            "{} {}",
            ink(&full),
            ink(&dot)
        );
        // Without own shapes the set falls back to the standard characters.
        crate::motion::shapes::set_user_dir(None);
        let g = ascii_grid(&grad(240, 48), &p, &pal);
        assert!(g.cells.iter().all(|c| CHARSETS[0].1.contains(c.ch)));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn tone_bands_pick_shapes_and_feathering_mixes_the_boundary() {
        let pal = pal();
        let ctx = EffectCtx {
            palette: &pal,
            seed: 5,
            phase: 0.0,
            accel: None,
            scale: 1.0,
            objects: None,
            probe: None,
        };
        // Dark on the left, light on the right; the dark band is empty, the light one squares.
        let img = Image::from_fn(160, 40, |x, _| {
            let v = if x < 80 { 30 } else { 220 };
            image::Rgba([v, v, v, 255])
        });
        let p = defaults(TONE_META.controls)
            .with("bands", "0:none;128:square")
            .with("background", "black")
            .with("color", "mono")
            .with("cellSize", 10.0)
            .with("feather", 0.0);
        let out = ToneShapes.apply(&img, &ctx, &p);
        let lit = |x0: u32, x1: u32| {
            (x0..x1)
                .flat_map(|x| (0..40).map(move |y| (x, y)))
                .filter(|&(x, y)| out.get_pixel(x, y)[0] > 128)
                .count()
        };
        assert_eq!(lit(0, 80), 0, "the dark band stays empty");
        assert_eq!(lit(80, 160), 80 * 40, "full squares tile the light half");
        // Inverted tones swap the halves.
        let inv = ToneShapes.apply(&img, &ctx, &p.clone().with("invert", true));
        assert_eq!(inv.get_pixel(10, 10)[0], 255);
        assert_eq!(inv.get_pixel(150, 10)[0], 0);
        // A mid grey near the boundary: without feathering one band, with it both.
        let grey = Image::from_pixel(160, 40, image::Rgba([120, 120, 120, 255]));
        let filled = |p: &ParamMap| {
            let o = ToneShapes.apply(&grey, &ctx, p);
            o.pixels().filter(|px| px[0] > 128).count()
        };
        assert_eq!(filled(&p), 0);
        let mixed = filled(&p.clone().with("feather", 100.0));
        assert!(mixed > 0 && mixed < 160 * 40, "{mixed}");
        // A shape set replaces the shapes but keeps empty bands empty.
        let b = gc_core::bands::parse("0:none;50:circle;150:circle;200:circle");
        assert_eq!(
            band_shapes(&b, "stars"),
            ["none", "sparkle", "star4", "star"]
        );
        assert_eq!(
            band_shapes(&b, "custom"),
            ["none", "circle", "circle", "circle"]
        );
        assert!(
            TONE_SETS[1..]
                .iter()
                .flat_map(|s| tone_set(s).unwrap())
                .all(|s| crate::motion::shapes::SHAPES.contains(s))
        );
    }
}
