//! «Текст і символи»: ASCII (символи за яскравістю або фраза) і «Своя форма» (символ, емодзі
//! чи PNG у кожній клітинці). Гліфи — `ab_glyph`; вбудований моноширинний шрифт Hack і
//! Noto Emoji — зі шрифтів egui. `ascii_grid` спільна для рендера й експорту.
use crate::{Category, Effect, EffectCtx, EffectMeta, Features};
use ab_glyph::{Font, FontArc, PxScale, ScaleFont};
use gc_core::params::{dropdown, file, slider, text, toggle};
use gc_core::{FileKind, Image, ParamMap};
use gc_palette::{Palette, Rgb};
use rayon::prelude::*;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

// ---------- Шрифти ----------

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

/// Свій шрифт за шляхом (кеш; нечитабельний файл — `None`, тоді вбудований).
fn custom_font(path: &str) -> Option<FontArc> {
    if path.is_empty() {
        return None;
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

/// Шрифт для символу: свій → Hack → Noto Emoji → Ubuntu → іконки; `None` — гліфа ніде немає.
fn font_for(main: &FontArc, ch: char) -> Option<&FontArc> {
    let [ubuntu, icons] = builtin_extra();
    [main, builtin_mono(), builtin_emoji(), ubuntu, icons]
        .into_iter()
        .find(|f| f.glyph_id(ch).0 != 0)
}

/// Покриття 0–1 розміром `w × h`.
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

    /// Білінійна вибірка в координатах пікселів бітмапи.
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

/// Розмір клітинки моноширинного тексту для висоти `px`: (ширина, висота).
fn cell_metrics(font: &FontArc, px: u32) -> (u32, u32) {
    let sf = font.as_scaled(PxScale::from(px as f32));
    let adv = sf.h_advance(font.glyph_id('M'));
    ((adv.round() as u32).max(1), px.max(1))
}

/// Гліф у клітинці `w × h` (базова лінія — по висхідному виносу шрифту).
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

/// Символ, вписаний у квадрат `size × size` (для «Своєї форми»).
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

/// PNG як відбиток: прозорість, а без неї — темні ділянки (кеш за шляхом).
fn image_stamp(path: &str, size: u32) -> Option<Bitmap> {
    if path.is_empty() {
        return None;
    }
    static CACHE: OnceLock<Mutex<StampCache>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    let mut c = cache.lock().unwrap_or_else(|e| e.into_inner());
    c.entry((path.to_string(), size))
        .or_insert_with(|| {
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

// ---------- Спільне: клітинки, кольори, фон ----------

pub const CHARSETS: &[(&str, &str)] = &[
    ("standard", " .:-=+*#%@"),
    ("blocks", " ░▒▓█"),
    ("binary", " 01"),
    (
        "dense",
        " .'`^\",:;Il!i><~+_-?][}{1)(|/tfjrxnuvczXYUJCLQ0OZmwqpdbkhao*#MW&8%B@$",
    ),
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Background {
    Solid([u8; 3]),
    /// Приглушене фото під символами.
    Dimmed,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cell {
    pub ch: char,
    pub fg: [u8; 3],
    /// Щільність 0–1 (скільки «чорнила» в клітинці).
    pub density: f32,
}

/// Сітка символів (для рендера й експорту).
pub struct Grid {
    pub cols: u32,
    pub rows: u32,
    pub cell_w: u32,
    pub cell_h: u32,
    pub cells: Vec<Cell>,
    pub bg: Background,
}

impl Grid {
    pub fn at(&self, cx: u32, cy: u32) -> &Cell {
        &self.cells[(cy * self.cols + cx) as usize]
    }

    /// Рядки тексту (для `.txt`).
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

/// Фон і чи він світлий (тоді «чорнило» — темні ділянки).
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

/// Середній колір і яскравість кожної клітинки (рядок за рядком).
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

/// Щільність клітинки з урахуванням контрасту, інверсії й світлого фону.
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

/// Колір «чорнила» клітинки.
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

/// Сітка ASCII для картинки (після «перед ефектом»).
pub fn ascii_grid(img: &Image, p: &ParamMap, pal: &Palette) -> Grid {
    let font = custom_font(p.text("font")).unwrap_or_else(|| builtin_mono().clone());
    let (cw, ch) = cell_metrics(&font, p.num("cellSize").round().max(2.0) as u32);
    let (cols, rows, stats) = cell_stats(img, cw, ch);
    let (bg, bright_bg, bg_col) = background(p, pal);
    let set: Vec<char> = match p.text("charset") {
        "custom" if !p.text("chars").is_empty() => p.text("chars").chars().collect(),
        name => CHARSETS
            .iter()
            .find(|c| c.0 == name)
            .map_or(CHARSETS[0].1, |c| c.1)
            .chars()
            .collect(),
    };
    let phrase: Vec<char> = p.text("text").chars().collect();
    let text_mode = p.text("mode") == "text" && phrase.iter().any(|c| !c.is_whitespace());
    let threshold = (p.num("threshold") / 100.0) as f32;
    let repeat = p.flag("repeat");
    // Між повторами — пробіл, якщо фраза ним не закінчується.
    let gap_at_end = phrase.last().is_some_and(|c| c.is_whitespace());
    let mut cells = Vec::with_capacity(stats.len());
    let mut k = 0usize;
    let mut done = false;
    for cy in 0..rows {
        let mut skip_row = false;
        for cx in 0..cols {
            let c = stats[(cy * cols + cx) as usize];
            let d = density(p, c, bright_bg);
            let ch_ = if text_mode {
                // Фраза лягає по черзі на «темні» клітинки. Без повтору (вірш один раз) новий
                // рядок фрази — новий рядок сітки; з повтором текст суцільний, рядки — пробіли.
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
                let i = (d * (set.len() - 1) as f32).round() as usize;
                set[i.min(set.len() - 1)]
            };
            cells.push(Cell {
                ch: ch_,
                fg: ink(p, pal, c, bright_bg, bg_col),
                density: d,
            });
        }
    }
    Grid {
        cols,
        rows,
        cell_w: cw,
        cell_h: ch,
        cells,
        bg,
    }
}

/// Сітка ASCII-шару `id` для експорту: вхід — рендер шарів під ним (`render`) і «перед ефектом».
/// `None` — шару немає або це не ASCII.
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

/// Текст сітки (`.txt`).
pub fn to_txt(g: &Grid) -> String {
    let mut s = g.lines().join("\n");
    s.push('\n');
    s
}

fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

/// Кольоровий HTML (`<pre>` з відрізками однакового кольору).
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
                // Пробіли без кольору — приєднуємо до поточного відрізка.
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
         <pre style=\"margin:0;padding:16px;font:{}px/1 monospace\">{body}</pre>\n\
         </body></html>\n",
        esc(title),
        g.cell_h,
    )
}

/// Перетворення клітинки з тремтінням: поворот і зсув (детерміновано за seed).
struct Jitter {
    amount: f32,
    seed: u64,
}

impl Jitter {
    /// Координати в системі відбитка (центр клітинки — 0,0) для локальної точки клітинки.
    fn map(&self, cx: u32, cy: u32, x: f32, y: f32, cw: f32, ch: f32) -> (f32, f32) {
        if self.amount <= 0.0 {
            return (x, y);
        }
        let a = (hash(self.seed, cx, cy, 1) - 0.5) * 2.0 * self.amount * 0.7;
        let dx = (hash(self.seed, cx, cy, 2) - 0.5) * self.amount * 0.5 * cw;
        let dy = (hash(self.seed, cx, cy, 3) - 0.5) * self.amount * 0.5 * ch;
        let (s, c) = (-a).sin_cos();
        let (x, y) = (x - dx, y - dy);
        (x * c - y * s, x * s + y * c)
    }
}

/// Спільний рендер сітки: фон, потім «чорнило» за покриттям `cover(cell, x, y)` (x, y — від
/// центру клітинки в пікселях).
fn paint(
    img: &Image,
    grid: &Grid,
    smooth: bool,
    cover: &(dyn Fn(&Cell, u32, u32, f32, f32) -> f32 + Sync),
) -> Image {
    let (w, _) = img.dimensions();
    let mut out = img.clone();
    let (cw, ch) = (grid.cell_w, grid.cell_h);
    out.par_chunks_mut((w * 4) as usize)
        .enumerate()
        .for_each(|(y, row)| {
            let y = y as u32;
            let cy = y / ch;
            for x in 0..w {
                let cx = x / cw;
                let cell = grid.at(cx, cy);
                let px = &mut row[(x * 4) as usize..(x * 4 + 4) as usize];
                let bg = match grid.bg {
                    Background::Solid(c) => c.map(|v| v as f32),
                    Background::Dimmed => [px[0], px[1], px[2]].map(|v| v as f32 * 0.3),
                };
                let lx = (x - cx * cw) as f32 + 0.5 - cw as f32 / 2.0;
                let ly = (y - cy * ch) as f32 + 0.5 - ch as f32 / 2.0;
                let mut k = cover(cell, cx, cy, lx, ly).clamp(0.0, 1.0);
                if !smooth {
                    k = if k >= 0.5 { 1.0 } else { 0.0 };
                }
                for i in 0..3 {
                    px[i] = (bg[i] + (cell.fg[i] as f32 - bg[i]) * k).round() as u8;
                }
            }
        });
    out
}

/// Чи має контрол сенс за поточних параметрів (зайві ховаються у Властивостях).
pub fn control_shown(effect: &str, control: &str, p: &ParamMap) -> bool {
    let text = p.text("mode") == "text";
    match (effect, control) {
        ("ascii", "charset") => !text,
        ("ascii", "chars") => !text && p.text("charset") == "custom",
        ("ascii", "text" | "repeat" | "threshold") => text,
        ("shape-grid", "symbol") => p.text("source") != "image",
        ("shape-grid", "image") => p.text("source") == "image",
        ("shape-grid", "minSize") => p.flag("sizeByBrightness"),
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
            "charset",
            "Charset",
            &["standard", "blocks", "binary", "dense", "custom"],
            "standard",
        ),
        text("chars", "Custom Chars", " .:-=+*#%@", 96, false),
        text("text", "Text", "GLITCH CRAFT ", 2000, true),
        toggle("repeat", "Repeat Text", true),
        slider("threshold", "Text Threshold", 0.0, 100.0, 1.0, 25.0),
        slider("cellSize", "Cell Size", 4.0, 64.0, 1.0, 12.0),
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
        toggle("smooth", "Smooth Edges", false),
        file("font", "Font", FileKind::Font),
    ],
};

impl Effect for Ascii {
    fn meta(&self) -> &EffectMeta {
        &ASCII_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if img.width() == 0 || img.height() == 0 {
            return img.clone();
        }
        let grid = ascii_grid(img, p, ctx.palette);
        let font = custom_font(p.text("font")).unwrap_or_else(|| builtin_mono().clone());
        let mut glyphs: HashMap<char, Bitmap> = HashMap::new();
        for c in &grid.cells {
            glyphs
                .entry(c.ch)
                .or_insert_with(|| glyph_cell(&font, c.ch, grid.cell_w, grid.cell_h));
        }
        let jit = Jitter {
            amount: (p.num("jitter") / 100.0) as f32,
            seed: ctx.seed,
        };
        let (cw, ch) = (grid.cell_w as f32, grid.cell_h as f32);
        paint(img, &grid, p.flag("smooth"), &|cell, cx, cy, x, y| {
            let g = &glyphs[&cell.ch];
            let (u, v) = jit.map(cx, cy, x, y, cw, ch);
            g.sample(u + cw / 2.0, v + ch / 2.0)
        })
    }
}

// ---------- Своя форма ----------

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
        slider("cellSize", "Cell Size", 4.0, 96.0, 1.0, 16.0),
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
        toggle("smooth", "Smooth Edges", false),
    ],
};

const STAMP: u32 = 128;

impl Effect for ShapeGrid {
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
        let (cols, rows, stats) = cell_stats(img, cell, cell);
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
            cell_w: cell,
            cell_h: cell,
            cells,
            bg,
        };
        let by_size = p.flag("sizeByBrightness");
        let (lo, hi) = (
            (p.num("minSize") / 100.0) as f32,
            (p.num("maxSize") / 100.0) as f32,
        );
        let jit = Jitter {
            amount: (p.num("jitter") / 100.0) as f32,
            seed: ctx.seed,
        };
        let cf = cell as f32;
        paint(img, &grid, p.flag("smooth"), &|c, cx, cy, x, y| {
            let (size, alpha) = if by_size {
                (lo + (hi - lo.min(hi)) * c.density, 1.0)
            } else {
                (hi, c.density)
            };
            if size <= 0.001 || c.density <= 0.0 {
                return 0.0;
            }
            let (u, v) = jit.map(cx, cy, x, y, cf, cf);
            let k = STAMP as f32 / (size * cf);
            stamp.sample(u * k + STAMP as f32 / 2.0, v * k + STAMP as f32 / 2.0) * alpha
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
        // З повтором — суцільний текст: рядки фрази й повтори розділені пробілами.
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
        // Без пропусків: кожен рядок заповнений до краю (останній пробіл обрізає `lines`).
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
        // Текст HTML без тегів — ті самі рядки.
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
        // Не-ASCII шар — None.
        let id2 = doc.alloc_id();
        doc.layers.push(Layer::new(
            id2,
            "B",
            LayerKind::Effect(Box::new(EffectInstance::new("atkinson"))),
        ));
        assert!(layer_grid(&doc, id2, |d| (*d.source).clone()).is_none());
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
        // Усі названі контроли справді існують.
        for (m, ids) in [
            (
                &ASCII_META,
                &["charset", "chars", "text", "repeat", "threshold"][..],
            ),
            (&SHAPE_META, &["symbol", "image", "minSize"][..]),
        ] {
            for id in ids {
                assert!(m.controls.iter().any(|c| c.id == *id), "{id}");
            }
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
        // PNG-відбиток: квадрат із прозорістю.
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
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
