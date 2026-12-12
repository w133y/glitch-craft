//! Text layer shaping and raster: fonts (system ones via `fontdb`, the fallback is the built-in
//! Ubuntu), line layout (kerning, spacing, word wrap, alignment), glyph coverage
//! in the "text plane" and output pixels by inverse mapping: synthetic italic,
//! warp (arc, circle, wave, perspective), rotation; fill with a colour or a gradient.
use ab_glyph::{Font, FontArc, GlyphId, PxScale, ScaleFont};
use gc_core::Image;
use gc_core::text::{Fill, FontRef, TextAlign, TextLayer, Warp};
use gc_palette::Rgb;
use rayon::prelude::*;
use std::collections::HashMap;
use std::f32::consts::PI;
use std::sync::{Mutex, OnceLock};

/// The largest text plane in pixels (larger ones are rendered at a lower resolution).
const MAX_PLANE: f32 = 48_000_000.0;
/// The slant of the synthetic italic.
const ITALIC: f32 = 0.21;

// ---------- Fonts ----------

fn db() -> &'static fontdb::Database {
    static DB: OnceLock<fontdb::Database> = OnceLock::new();
    DB.get_or_init(|| {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        db
    })
}

/// System font families, alphabetically.
pub fn families() -> Vec<String> {
    let mut v: Vec<String> = db()
        .faces()
        .filter_map(|f| f.families.first().map(|(n, _)| n.clone()))
        .collect();
    v.sort_by_key(|s| s.to_lowercase());
    v.dedup();
    v
}

fn builtin() -> &'static FontArc {
    &crate::text::builtin_extra()[0]
}

/// The font and what to synthesise (if the family has no bold / italic).
struct Face {
    font: FontArc,
    bold: bool,
    italic: bool,
}

/// A font installed in the system by family name (regular face); `None` — not found.
pub fn system_font(family: &str) -> Option<FontArc> {
    if family.is_empty() {
        return None;
    }
    let q = fontdb::Query {
        families: &[fontdb::Family::Name(family)],
        ..Default::default()
    };
    load_face(db().query(&q)?)
}

/// A system font by id (cached).
fn load_face(id: fontdb::ID) -> Option<FontArc> {
    type Cache = HashMap<fontdb::ID, Option<FontArc>>;
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    CACHE
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entry(id)
        .or_insert_with(|| {
            db().with_face_data(id, |data, index| {
                ab_glyph::FontVec::try_from_vec_and_index(data.to_vec(), index)
                    .ok()
                    .map(FontArc::new)
            })
            .flatten()
        })
        .clone()
}

fn resolve(f: &FontRef) -> Face {
    let fallback = || Face {
        font: builtin().clone(),
        bold: f.bold,
        italic: f.italic,
    };
    if f.family.is_empty() {
        return fallback();
    }
    let q = fontdb::Query {
        families: &[fontdb::Family::Name(&f.family)],
        weight: if f.bold {
            fontdb::Weight::BOLD
        } else {
            fontdb::Weight::NORMAL
        },
        style: if f.italic {
            fontdb::Style::Italic
        } else {
            fontdb::Style::Normal
        },
        stretch: fontdb::Stretch::Normal,
    };
    let db = db();
    let Some(id) = db.query(&q) else {
        return fallback();
    };
    let Some(info) = db.face(id) else {
        return fallback();
    };
    match load_face(id) {
        Some(font) => Face {
            font,
            bold: f.bold && info.weight.0 < 600,
            italic: f.italic && info.style == fontdb::Style::Normal,
        },
        None => fallback(),
    }
}

/// The font for a symbol: selected → Ubuntu → Noto Emoji; `None` — the glyph is nowhere.
fn font_for(main: &FontArc, ch: char) -> Option<&FontArc> {
    [main, builtin(), crate::text::builtin_emoji()]
        .into_iter()
        .find(|f| f.glyph_id(ch).0 != 0)
}

/// The scale at which the font em = `size` pixels.
fn em_scale(font: &FontArc, size: f32) -> PxScale {
    let upm = font.units_per_em().unwrap_or(1000.0);
    PxScale::from(size * font.height_unscaled() / upm)
}

// ---------- Layout ----------

struct Glyph {
    font: FontArc,
    id: GlyphId,
    /// The pen: x from the left edge of the block, y — the baseline.
    x: f32,
    y: f32,
}

/// A laid-out text block.
struct Block {
    glyphs: Vec<Glyph>,
    w: f32,
    h: f32,
    /// How many plane pixels per document pixel (below 1 — for very large ones).
    scale: f32,
    bold: bool,
    italic: bool,
}

struct Word {
    chars: Vec<char>,
}

fn layout(t: &TextLayer, scale: f32) -> Block {
    let face = resolve(&t.font);
    let size = t.size * scale;
    let main = face.font.clone();
    let sm = main.as_scaled(em_scale(&main, size));
    let ascent = sm.ascent();
    let line_h = size * t.line_height;
    let spacing = t.letter_spacing * size;
    let bold_extra = if face.bold { size * 0.04 } else { 0.0 };
    // A glyph, kerning after `prev` (only within the main font) and the character width.
    let advance = |prev: Option<char>, ch: char| -> (FontArc, GlyphId, f32, f32) {
        let f = font_for(&main, ch).unwrap_or(&main);
        let sf = f.as_scaled(em_scale(f, size));
        let id = sf.glyph_id(ch);
        let kern = match prev {
            Some(p) if main.glyph_id(p).0 != 0 && main.glyph_id(ch).0 != 0 => {
                sm.kern(main.glyph_id(p), main.glyph_id(ch))
            }
            _ => 0.0,
        };
        (f.clone(), id, kern, sf.h_advance(id) + spacing + bold_extra)
    };
    let width_of = |s: &[char]| -> f32 {
        let mut w = 0.0;
        let mut prev = None;
        for &c in s {
            let (_, _, kern, adv) = advance(prev, c);
            w += kern + adv;
            prev = Some(c);
        }
        w
    };
    // Lines: (characters, whether it is the last in the paragraph).
    let mut lines: Vec<(Vec<char>, bool)> = Vec::new();
    let max_w = t.box_width.map(|b| b * scale);
    for para in t.text.split('\n') {
        let para = para.trim_end_matches('\r');
        let Some(max_w) = max_w else {
            lines.push((para.chars().collect(), true));
            continue;
        };
        let words: Vec<Word> = para
            .split(' ')
            .map(|w| Word {
                chars: w.chars().collect(),
            })
            .collect();
        let space = width_of(&[' ']);
        let mut cur: Vec<char> = Vec::new();
        let mut cur_w = 0.0;
        for w in words {
            let ww = width_of(&w.chars);
            if !cur.is_empty() && cur_w + space + ww > max_w {
                lines.push((std::mem::take(&mut cur), false));
                cur_w = 0.0;
            }
            if !cur.is_empty() {
                cur.push(' ');
                cur_w += space;
            }
            cur.extend(&w.chars);
            cur_w += ww;
        }
        lines.push((cur, true));
    }
    // Line and block widths.
    let widths: Vec<f32> = lines.iter().map(|(l, _)| width_of(l) - spacing).collect();
    let w = max_w.unwrap_or_else(|| widths.iter().copied().fold(0.0, f32::max));
    let n = lines.len().max(1) as f32;
    let h = sm.ascent() - sm.descent() + (n - 1.0) * line_h;
    let mut glyphs = Vec::new();
    for (i, ((line, last), lw)) in lines.iter().zip(&widths).enumerate() {
        let spaces = line.iter().filter(|c| **c == ' ').count();
        let (mut x, extra) = match t.align {
            TextAlign::Left => (0.0, 0.0),
            TextAlign::Center => ((w - lw) / 2.0, 0.0),
            TextAlign::Right => (w - lw, 0.0),
            TextAlign::Justify if !last && spaces > 0 => (0.0, (w - lw) / spaces as f32),
            TextAlign::Justify => (0.0, 0.0),
        };
        let y = ascent + i as f32 * line_h;
        let mut prev = None;
        for &c in line {
            let (font, id, kern, adv) = advance(prev, c);
            x += kern;
            glyphs.push(Glyph { font, id, x, y });
            x += adv + if c == ' ' { extra } else { 0.0 };
            prev = Some(c);
        }
    }
    Block {
        glyphs,
        w: w.max(1.0),
        h: h.max(1.0),
        scale,
        bold: face.bold,
        italic: face.italic,
    }
}

/// Glyph coverage in the `pw × ph` plane (with a `pad` margin around the block).
fn coverage(b: &Block, size: f32, pad: f32) -> (Vec<f32>, usize, usize) {
    let pw = (b.w + 2.0 * pad).ceil() as usize;
    let ph = (b.h + 2.0 * pad).ceil() as usize;
    let mut cov = vec![0.0f32; pw * ph];
    // Synthetic bold — several passes with an offset.
    let offsets: Vec<f32> = if b.bold {
        let r = (size * 0.04).max(0.5);
        (0..=4).map(|i| r * i as f32 / 4.0).collect()
    } else {
        vec![0.0]
    };
    for g in &b.glyphs {
        let scale = em_scale(&g.font, size);
        for dx in &offsets {
            let glyph =
                g.id.with_scale_and_position(scale, ab_glyph::point(g.x + pad + dx, g.y + pad));
            let Some(o) = g.font.outline_glyph(glyph) else {
                continue;
            };
            let bb = o.px_bounds();
            o.draw(|x, y, c| {
                let px = bb.min.x as i64 + x as i64;
                let py = bb.min.y as i64 + y as i64;
                if px >= 0 && py >= 0 && (px as usize) < pw && (py as usize) < ph {
                    let i = py as usize * pw + px as usize;
                    cov[i] = cov[i].max(c);
                }
            });
        }
    }
    (cov, pw, ph)
}

// ---------- Geometry ----------

/// The mapping between the text plane (block centre — 0, 0) and the layer's local coordinates
/// (centre — the document's (x, y), before rotation).
struct Geo {
    w: f32,
    h: f32,
    italic: bool,
    warp: Warp,
}

impl Geo {
    /// Plane → local.
    fn forward(&self, u: f32, v: f32) -> (f32, f32) {
        let u = if self.italic { u - ITALIC * v } else { u };
        match self.warp {
            Warp::None => (u, v),
            Warp::Wave {
                amplitude,
                length,
                phase,
            } => (
                u,
                v + amplitude * (2.0 * PI * u / length + phase.to_radians()).sin(),
            ),
            Warp::Perspective { amount } => (u * self.persp(v, amount), v),
            Warp::Arc { bend } => {
                if bend.abs() < 1e-3 {
                    return (u, v);
                }
                let r0 = self.w / (bend.abs() * PI);
                let th = u / r0;
                if bend > 0.0 {
                    let r = r0 - v;
                    (r * th.sin(), r0 - r * th.cos())
                } else {
                    let r = r0 + v;
                    (r * th.sin(), -r0 + r * th.cos())
                }
            }
            Warp::Circle { radius, start } => {
                // The middle of the line is at angle `start` (0 — at the top), then clockwise.
                let th = start.to_radians() + u / radius;
                let r = radius - v;
                (r * th.sin(), -r * th.cos())
            }
        }
    }

    /// Local → plane (`None` — outside the text).
    fn inverse(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        let (u, v) = match self.warp {
            Warp::None => (x, y),
            Warp::Wave {
                amplitude,
                length,
                phase,
            } => (
                x,
                y - amplitude * (2.0 * PI * x / length + phase.to_radians()).sin(),
            ),
            Warp::Perspective { amount } => (x / self.persp(y, amount), y),
            Warp::Arc { bend } => {
                if bend.abs() < 1e-3 {
                    (x, y)
                } else {
                    let r0 = self.w / (bend.abs() * PI);
                    if bend > 0.0 {
                        let (dx, dy) = (x, r0 - y);
                        let th = dx.atan2(dy);
                        (th * r0, r0 - dx.hypot(dy))
                    } else {
                        let (dx, dy) = (x, y + r0);
                        let th = dx.atan2(dy);
                        (th * r0, dx.hypot(dy) - r0)
                    }
                }
            }
            Warp::Circle { radius, start } => {
                let th = (x.atan2(-y) - start.to_radians() + PI).rem_euclid(2.0 * PI) - PI;
                let u = th * radius;
                if u.abs() > self.w / 2.0 + 1.0 {
                    return None;
                }
                (u, radius - x.hypot(y))
            }
        };
        let u = if self.italic { u + ITALIC * v } else { u };
        Some((u, v))
    }

    /// The line width scale at height `v` for perspective.
    fn persp(&self, v: f32, amount: f32) -> f32 {
        let vn = (v / self.h + 0.5).clamp(0.0, 1.0);
        if amount >= 0.0 {
            1.0 - amount * (1.0 - vn)
        } else {
            1.0 + amount * vn
        }
        .max(0.05)
    }
}

fn rotate(x: f32, y: f32, deg: f32) -> (f32, f32) {
    let (s, c) = deg.to_radians().sin_cos();
    (x * c - y * s, x * s + y * c)
}

/// The text block size (document px) without warp and rotation.
pub fn block_size(t: &TextLayer) -> (f32, f32) {
    let b = layout(t, 1.0);
    (b.w, b.h)
}

/// The text box in document px: the bounds of the warped block before rotation, rotated around
/// the centre (four corners clockwise from the top left).
pub fn corners(t: &TextLayer) -> [[f32; 2]; 4] {
    let b = layout(t, 1.0);
    let geo = Geo {
        w: b.w,
        h: b.h,
        italic: b.italic,
        warp: t.warp,
    };
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    let n = 48;
    for i in 0..=n {
        for j in 0..=4 {
            let u = b.w * (i as f32 / n as f32 - 0.5);
            let v = b.h * (j as f32 / 4.0 - 0.5);
            let (x, y) = geo.forward(u, v);
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
    }
    [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(|(x, y)| {
        let (x, y) = rotate(x, y, t.rotation);
        [t.x + x, t.y + y]
    })
}

// ---------- Raster ----------

/// The text raster: RGBA (straight alpha) and the top left corner in the document.
pub struct Raster {
    pub image: Image,
    pub x: i32,
    pub y: i32,
}

fn lerp(a: Rgb, b: Rgb, t: f32) -> [f32; 3] {
    let m = |x: u8, y: u8| x as f32 + (y as f32 - x as f32) * t;
    [m(a.0, b.0), m(a.1, b.1), m(a.2, b.2)]
}

fn gradient(stops: &[(f32, Rgb)], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    let Some(first) = stops.first() else {
        return [255.0; 3];
    };
    if t <= first.0 {
        return lerp(first.1, first.1, 0.0);
    }
    for w in stops.windows(2) {
        let ((a, ca), (b, cb)) = (w[0], w[1]);
        if t <= b {
            let k = if b > a { (t - a) / (b - a) } else { 1.0 };
            return lerp(ca, cb, k);
        }
    }
    let last = stops.last().expect("not empty").1;
    lerp(last, last, 0.0)
}

/// Rasterise the text for a `doc_w × doc_h` document (nothing is drawn outside the frame).
/// `None` — empty text or nothing is visible.
pub fn rasterize(t: &TextLayer, doc_w: u32, doc_h: u32) -> Option<Raster> {
    if t.text.trim().is_empty() {
        return None;
    }
    // Very large blocks — at a lower plane resolution.
    let b1 = layout(t, 1.0);
    let scale = (MAX_PLANE / (b1.w * b1.h).max(1.0)).sqrt().min(1.0);
    let b = if scale < 1.0 { layout(t, scale) } else { b1 };
    let size = t.size * b.scale;
    let pad = (size * 0.5).ceil();
    let (cov, pw, ph) = coverage(&b, size, pad);
    // Geometry — in document px.
    let (bw, bh) = (b.w / b.scale, b.h / b.scale);
    let geo = Geo {
        w: bw,
        h: bh,
        italic: b.italic,
        warp: t.warp,
    };
    // Result bounds: a forward pass over a grid of plane points.
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    let m = pad / b.scale;
    let (n, k) = (64, 16);
    for i in 0..=n {
        for j in 0..=k {
            let u = -bw / 2.0 - m + (bw + 2.0 * m) * i as f32 / n as f32;
            let v = -bh / 2.0 - m + (bh + 2.0 * m) * j as f32 / k as f32;
            let (lx, ly) = geo.forward(u, v);
            let (rx, ry) = rotate(lx, ly, t.rotation);
            x0 = x0.min(t.x + rx);
            y0 = y0.min(t.y + ry);
            x1 = x1.max(t.x + rx);
            y1 = y1.max(t.y + ry);
        }
    }
    let gx0 = (x0.floor() as i64 - 2).max(0);
    let gy0 = (y0.floor() as i64 - 2).max(0);
    let gx1 = (x1.ceil() as i64 + 2).min(doc_w as i64);
    let gy1 = (y1.ceil() as i64 + 2).min(doc_h as i64);
    if gx1 <= gx0 || gy1 <= gy0 {
        return None;
    }
    let (ow, oh) = ((gx1 - gx0) as u32, (gy1 - gy0) as u32);
    let sample = |u: f32, v: f32| -> f32 {
        // Plane: (0, 0) — the top left corner of the margin.
        let px = (u + bw / 2.0) * b.scale + pad - 0.5;
        let py = (v + bh / 2.0) * b.scale + pad - 0.5;
        if px < -1.0 || py < -1.0 || px > pw as f32 || py > ph as f32 {
            return 0.0;
        }
        let (fx, fy) = (px.floor(), py.floor());
        let (ax, ay) = (px - fx, py - fy);
        let at = |x: i64, y: i64| {
            if x < 0 || y < 0 || x >= pw as i64 || y >= ph as i64 {
                0.0
            } else {
                cov[y as usize * pw + x as usize]
            }
        };
        let (ix, iy) = (fx as i64, fy as i64);
        let top = at(ix, iy) * (1.0 - ax) + at(ix + 1, iy) * ax;
        let bot = at(ix, iy + 1) * (1.0 - ax) + at(ix + 1, iy + 1) * ax;
        top * (1.0 - ay) + bot * ay
    };
    let color = |u: f32, v: f32| -> [f32; 3] {
        match &t.fill {
            Fill::Solid { color } => [color.0 as f32, color.1 as f32, color.2 as f32],
            Fill::Gradient {
                stops,
                angle,
                radial,
            } => {
                let tt = if *radial {
                    (u / (bw / 2.0)).hypot(v / (bh / 2.0))
                } else {
                    let (s, c) = angle.to_radians().sin_cos();
                    let ext = (bw * c).abs() + (bh * s).abs();
                    (u * c + v * s) / ext.max(1.0) + 0.5
                };
                gradient(stops, tt)
            }
        }
    };
    let mut img = Image::new(ow, oh);
    img.par_chunks_mut((ow * 4) as usize)
        .enumerate()
        .for_each(|(row, px)| {
            let dy = gy0 as f32 + row as f32 + 0.5 - t.y;
            for col in 0..ow as usize {
                let dx = gx0 as f32 + col as f32 + 0.5 - t.x;
                let (lx, ly) = rotate(dx, dy, -t.rotation);
                let Some((u, v)) = geo.inverse(lx, ly) else {
                    continue;
                };
                let a = sample(u, v);
                if a <= 0.0 {
                    continue;
                }
                let c = color(u, v);
                let o = col * 4;
                px[o] = c[0].round() as u8;
                px[o + 1] = c[1].round() as u8;
                px[o + 2] = c[2].round() as u8;
                px[o + 3] = (a.min(1.0) * 255.0).round() as u8;
            }
        });
    Some(Raster {
        image: img,
        x: gx0 as i32,
        y: gy0 as i32,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str) -> TextLayer {
        TextLayer {
            text: s.into(),
            size: 48.0,
            x: 200.0,
            y: 100.0,
            ..Default::default()
        }
    }

    fn alpha_sum(r: &Raster) -> u64 {
        r.image.pixels().map(|p| p.0[3] as u64).sum()
    }

    #[test]
    fn deterministic_and_bounded() {
        let t = text("Glitch Ґлітч");
        let a = rasterize(&t, 400, 200).unwrap();
        let b = rasterize(&t, 400, 200).unwrap();
        assert_eq!(a.image, b.image);
        assert!(alpha_sum(&a) > 0);
        // Transparent corners, bounds — in the document.
        assert_eq!(a.image.get_pixel(0, 0).0[3], 0);
        assert!(a.x >= 0 && a.y >= 0);
        assert!(a.x as u32 + a.image.width() <= 400);
        // A larger font size — a larger box.
        let mut big = t.clone();
        big.size = 72.0;
        let (w1, h1) = block_size(&t);
        let (w2, h2) = block_size(&big);
        assert!(w2 > w1 * 1.3 && h2 > h1 * 1.3);
        assert!(rasterize(&text("  "), 400, 200).is_none());
    }

    #[test]
    fn centre_alignment_is_symmetric_and_wrap_adds_lines() {
        let mut t = text("ab\nabcdef");
        t.align = TextAlign::Center;
        let (w, h) = block_size(&t);
        let r = rasterize(&t, 400, 200).unwrap();
        // The x centre of mass is near the block centre.
        let (mut sx, mut s) = (0.0, 0.0);
        for (x, _, p) in r.image.enumerate_pixels() {
            let a = p.0[3] as f64;
            sx += (r.x as f64 + x as f64) * a;
            s += a;
        }
        assert!((sx / s - 200.0).abs() < w as f64 * 0.08, "{}", sx / s);
        t.text = "one two three four five six".into();
        t.box_width = Some(120.0);
        let (_, h2) = block_size(&t);
        assert!(h2 > h * 1.5);
    }

    #[test]
    fn warps_change_pixels_and_gradient_varies() {
        let t = text("WAVE WAVE");
        let plain = rasterize(&t, 400, 200).unwrap();
        for warp in [
            Warp::Wave {
                amplitude: 10.0,
                length: 80.0,
                phase: 0.0,
            },
            Warp::Arc { bend: 0.5 },
            Warp::Arc { bend: -0.5 },
            Warp::Perspective { amount: 0.5 },
            Warp::Circle {
                radius: 80.0,
                start: 0.0,
            },
        ] {
            let mut w = t.clone();
            w.warp = warp;
            let r = rasterize(&w, 400, 200).unwrap();
            assert!(alpha_sum(&r) > alpha_sum(&plain) / 4, "{warp:?}");
            assert!(
                r.image != plain.image || (r.x, r.y) != (plain.x, plain.y),
                "{warp:?}"
            );
        }
        let mut g = t.clone();
        g.fill = Fill::gradient();
        let r = rasterize(&g, 400, 200).unwrap();
        let opaque: Vec<_> = r.image.pixels().filter(|p| p.0[3] > 200).collect();
        let first = opaque.first().unwrap().0;
        assert!(
            opaque
                .iter()
                .any(|p| (p.0[0] as i32 - first[0] as i32).abs() > 60)
        );
        // A 90° rotation swaps the box width and height (approximately).
        let mut rot = t.clone();
        rot.rotation = 90.0;
        let rr = rasterize(&rot, 400, 400).unwrap();
        assert!(rr.image.height() > rr.image.width());
    }

    #[test]
    fn synthetic_bold_adds_ink() {
        let t = text("Bold");
        let mut b = t.clone();
        b.font.bold = true;
        let (a, bb) = (
            rasterize(&t, 400, 200).unwrap(),
            rasterize(&b, 400, 200).unwrap(),
        );
        assert!(alpha_sum(&bb) as f64 > alpha_sum(&a) as f64 * 1.15);
    }
}
