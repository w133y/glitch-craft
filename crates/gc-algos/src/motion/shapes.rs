//! A library of vector shapes for the cell effects: distance to the border of a shape
//! inscribed in the [-1, 1]² square (y — up; negative — inside).
//!
//! Plain geometry is computed here; the pictures (a star, a ghost, a cat…) are distance
//! fields from `assets/shapes/shapes-sdf.png`, made by `scripts/shapes_sdf.py` from the
//! Phosphor icons (MIT) and two drawn in their style, so they all share one look.
use std::collections::HashMap;
use std::f32::consts::PI;
use std::sync::{Arc, OnceLock, RwLock};

/// All shapes with a "none" option first, in the order shown in the picker (`symbol` — a font
/// symbol, drawn separately, is last).
pub const SHAPES_OR_NONE: &[&str] = &[
    "none",
    // Geometry.
    "circle",
    "ring",
    "square",
    "rounded",
    "diamond",
    "triangle",
    "pentagon",
    "hexagon",
    "octagon",
    "pill",
    "half-circle",
    "quarter",
    "star",
    "star4",
    "star6",
    "sparkle",
    "plus",
    "cross",
    "heart",
    "target",
    // Lines.
    "line-h",
    "line-v",
    "slash",
    "backslash",
    "hash",
    "chevron",
    "wave",
    // Nature.
    "moon",
    "sun",
    "cloud",
    "lightning",
    "fire",
    "drop",
    "leaf",
    "flower",
    "lotus",
    "clover",
    "spiral",
    "comet",
    // Creatures and things.
    "cat",
    "paw",
    "bird",
    "fish",
    "butterfly",
    "bat",
    "ghost",
    "skull",
    "bone",
    "pumpkin",
    "smiley",
    "eye",
    "crown",
    "note",
    "spade",
    "club",
    "arrow",
    "pixel-heart",
    "symbol",
];

/// All shapes (without "none").
pub const SHAPES: &[&str] = SHAPES_OR_NONE.split_first().unwrap().1;

/// Vector shapes only (without the font symbol).
pub const VECTOR_SHAPES: &[&str] = SHAPES.split_last().unwrap().1;

/// Ready-made sets for the shape mix.
pub fn shape_set(set: &str) -> Option<&'static [&'static str]> {
    Some(match set {
        "halloween" => &["pumpkin", "bat", "ghost", "skull"],
        "love" => &["heart", "sparkle", "circle"],
        "geometric" => &["triangle", "square", "hexagon", "circle"],
        "cosmic" => &["star", "sparkle", "moon", "comet"],
        "nature" => &["flower", "leaf", "drop", "clover"],
        "pixel" => &["square", "plus", "pixel-heart"],
        _ => return None,
    })
}

// ---------- Pictures from the distance-field atlas ----------

/// Atlas order (as in `scripts/shapes_sdf.py`).
const ICONS: &[&str] = &[
    "star",
    "sparkle",
    "heart",
    "moon",
    "drop",
    "flower",
    "arrow",
    "ghost",
    "skull",
    "cat",
    "smiley",
    "leaf",
    "clover",
    "star4",
    "triangle",
    "diamond",
    "hexagon",
    "octagon",
    "pentagon",
    "bat",
    "pumpkin",
    "lightning",
    "fire",
    "sun",
    "cloud",
    "note",
    "crown",
    "butterfly",
    "paw",
    "spade",
    "club",
    "lotus",
    "eye",
    "spiral",
    "bone",
    "bird",
    "fish",
    "comet",
];
/// Samples per field side, fields per atlas row, the half-side the field covers.
const GRID: usize = 128;
const COLS: usize = 8;
const EXTENT: f32 = 1.25;

struct Atlas {
    width: usize,
    px: Vec<u16>,
}

fn atlas() -> &'static Atlas {
    static A: OnceLock<Atlas> = OnceLock::new();
    A.get_or_init(|| {
        let img = image::load_from_memory(include_bytes!("../../assets/shapes/shapes-sdf.png"))
            .expect("the shape atlas is a PNG")
            .to_luma16();
        Atlas {
            width: img.width() as usize,
            px: img.into_raw(),
        }
    })
}

fn icon_index(name: &str) -> Option<usize> {
    ICONS.iter().position(|n| *n == name)
}

/// The distance to picture `i`: a bilinear sample of its field; past the field's edge, the
/// distance to the edge is added.
fn icon_sd(i: usize, x: f32, y: f32) -> f32 {
    let a = atlas();
    let g = GRID as f32;
    let unit = 2.0 * EXTENT / g;
    let gx = (x + EXTENT) / unit - 0.5;
    let gy = (EXTENT - y) / unit - 0.5;
    let (qx, qy) = (gx.clamp(0.0, g - 1.0), gy.clamp(0.0, g - 1.0));
    let (x0, y0) = (qx.floor().min(g - 2.0), qy.floor().min(g - 2.0));
    let (fx, fy) = (qx - x0, qy - y0);
    let (ox, oy) = ((i % COLS) * GRID, (i / COLS) * GRID);
    let (x0, y0) = (x0 as usize, y0 as usize);
    let at =
        |cx: usize, cy: usize| (a.px[(oy + cy) * a.width + ox + cx] as f32 - 32768.0) / 16384.0;
    let top = at(x0, y0) + (at(x0 + 1, y0) - at(x0, y0)) * fx;
    let bot = at(x0, y0 + 1) + (at(x0 + 1, y0 + 1) - at(x0, y0 + 1)) * fx;
    top + (bot - top) * fy + len(gx - qx, gy - qy) * unit
}

// ---------- The user's own shapes (SVG files) ----------

/// Tests that point the shapes at a folder take turns (the folder is one for the process).
#[cfg(test)]
pub(crate) static TEST_USER_DIR: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The prefix of a user shape's name: `svg:<file name without .svg>`.
pub const USER_PREFIX: &str = "svg:";
/// Samples per side of a user shape's field and of the picture inside it.
const USER_GRID: usize = 160;
const USER_PIC: u32 = 128;
/// SVG files larger than this are not read.
const USER_MAX_BYTES: u64 = 8 << 20;

struct UserShapes {
    dir: Option<std::path::PathBuf>,
    names: Vec<String>,
    fields: HashMap<String, Option<Arc<Vec<f32>>>>,
    generation: u64,
}

fn user() -> &'static RwLock<UserShapes> {
    static U: OnceLock<RwLock<UserShapes>> = OnceLock::new();
    U.get_or_init(|| {
        RwLock::new(UserShapes {
            dir: None,
            names: Vec::new(),
            fields: HashMap::new(),
            generation: 0,
        })
    })
}

/// Where the user's SVG shapes are (the app's resources folder); `None` — no own shapes.
/// Reads the list again and forgets the shapes read before.
pub fn set_user_dir(dir: Option<std::path::PathBuf>) {
    let mut u = user().write().unwrap_or_else(|e| e.into_inner());
    u.dir = dir;
    reload(&mut u);
}

/// Grows each time the own shapes are read again: renders keyed by a shape's name are stale.
pub fn user_generation() -> u64 {
    user().read().unwrap_or_else(|e| e.into_inner()).generation
}

/// Read the folder of own shapes again (after a shape was added or removed).
pub fn reload_user_shapes() {
    let mut u = user().write().unwrap_or_else(|e| e.into_inner());
    reload(&mut u);
}

fn reload(u: &mut UserShapes) {
    u.fields.clear();
    u.generation += 1;
    u.names = u
        .dir
        .as_ref()
        .and_then(|d| std::fs::read_dir(d).ok())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let svg = p.extension().is_some_and(|x| x.eq_ignore_ascii_case("svg"));
            let stem = p.file_stem()?.to_str()?;
            (svg && valid_stem(stem)).then(|| format!("{USER_PREFIX}{stem}"))
        })
        .collect();
    u.names.sort_by_key(|n| n.to_lowercase());
}

/// The folder of own shapes, if there is one.
pub fn user_dir() -> Option<std::path::PathBuf> {
    user().read().unwrap_or_else(|e| e.into_inner()).dir.clone()
}

/// The user's shapes (`svg:<name>`), by name.
pub fn user_shapes() -> Vec<String> {
    user()
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .names
        .clone()
}

/// A name a file of own shapes may have: no folders, not hidden, not too long.
pub fn valid_stem(stem: &str) -> bool {
    !stem.is_empty()
        && stem.len() <= 64
        && !stem.starts_with('.')
        && !stem.contains(['/', '\\', ':', '\0'])
}

/// The distance field of an SVG picture fitted into [-1, 1]² over a `USER_GRID`² square
/// that covers [-EXTENT, EXTENT]² (y — down, as in the atlas), in shape units.
pub fn svg_field(svg: &str) -> Result<Vec<f32>, String> {
    let cov = crate::svg::rasterize(svg, USER_PIC)?;
    let g = USER_GRID;
    let off = (g - USER_PIC as usize) / 2;
    let mut inside = vec![false; g * g];
    for y in 0..USER_PIC as usize {
        for x in 0..USER_PIC as usize {
            inside[(y + off) * g + x + off] = cov[y * USER_PIC as usize + x] >= 0.5;
        }
    }
    let to_in = edt(&inside, g, true);
    let to_out = edt(&inside, g, false);
    let unit = 2.0 / USER_PIC as f32;
    Ok((0..g * g)
        .map(|i| {
            if inside[i] {
                -(to_out[i].sqrt() - 0.5) * unit
            } else {
                (to_in[i].sqrt() - 0.5) * unit
            }
        })
        .collect())
}

/// Squared distances to the nearest cell where `inside == target` (Felzenszwalb–Huttenlocher).
fn edt(inside: &[bool], g: usize, target: bool) -> Vec<f32> {
    const FAR: f32 = 1e12;
    let mut d: Vec<f32> = inside
        .iter()
        .map(|&v| if v == target { 0.0 } else { FAR })
        .collect();
    let mut line = vec![0f32; g];
    let mut out = vec![0f32; g];
    let mut pass = |d: &mut [f32], at: &dyn Fn(usize, usize) -> usize| {
        for a in 0..g {
            for (b, l) in line.iter_mut().enumerate() {
                *l = d[at(a, b)];
            }
            edt_1d(&line, &mut out);
            for (b, o) in out.iter().enumerate() {
                d[at(a, b)] = *o;
            }
        }
    };
    pass(&mut d, &|row, col| row * g + col);
    pass(&mut d, &|col, row| row * g + col);
    d
}

fn edt_1d(f: &[f32], out: &mut [f32]) {
    let n = f.len();
    let mut v = vec![0usize; n];
    let mut z = vec![0f32; n + 1];
    let mut k = 0;
    z[0] = f32::NEG_INFINITY;
    z[1] = f32::INFINITY;
    let s = |q: usize, p: usize| {
        ((f[q] + (q * q) as f32) - (f[p] + (p * p) as f32)) / (2.0 * q as f32 - 2.0 * p as f32)
    };
    for q in 1..n {
        let mut x = s(q, v[k]);
        while x <= z[k] {
            k -= 1;
            x = s(q, v[k]);
        }
        k += 1;
        v[k] = q;
        z[k] = x;
        z[k + 1] = f32::INFINITY;
    }
    k = 0;
    for (q, o) in out.iter_mut().enumerate() {
        while z[k + 1] < q as f32 {
            k += 1;
        }
        let dq = q as f32 - v[k] as f32;
        *o = dq * dq + f[v[k]];
    }
}

fn load_user(u: &UserShapes, stem: &str) -> Option<Arc<Vec<f32>>> {
    let path = u.dir.as_ref()?.join(format!("{stem}.svg"));
    if std::fs::metadata(&path).ok()?.len() > USER_MAX_BYTES {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    svg_field(&text).ok().map(Arc::new)
}

/// The field of own shape `stem`; read once (per folder reading), then from memory. Each
/// thread keeps the last one it used, so the per-pixel calls take no lock.
fn user_field(stem: &str) -> Option<Arc<Vec<f32>>> {
    /// (folder reading, name, its field).
    type Last = Option<(u64, String, Option<Arc<Vec<f32>>>)>;
    thread_local! {
        static LAST: std::cell::RefCell<Last> = const { std::cell::RefCell::new(None) };
    }
    let generation = user().read().unwrap_or_else(|e| e.into_inner()).generation;
    if let Some(hit) = LAST.with_borrow(|l| {
        l.as_ref()
            .filter(|(g, n, _)| *g == generation && n == stem)
            .map(|(_, _, f)| f.clone())
    }) {
        return hit;
    }
    let field = {
        let read = user().read().unwrap_or_else(|e| e.into_inner());
        read.fields.get(stem).cloned()
    };
    let (generation, field) = match field {
        Some(f) => (generation, f),
        None => {
            let mut u = user().write().unwrap_or_else(|e| e.into_inner());
            let f = if valid_stem(stem) {
                load_user(&u, stem)
            } else {
                None
            };
            u.fields.insert(stem.to_string(), f.clone());
            (u.generation, f)
        }
    };
    LAST.with_borrow_mut(|l| *l = Some((generation, stem.to_string(), field.clone())));
    field
}

/// A bilinear sample of a `USER_GRID`² field; past its edge, the distance to the edge is added.
fn field_sd(f: &[f32], x: f32, y: f32) -> f32 {
    let g = USER_GRID as f32;
    let unit = 2.0 * EXTENT / g;
    let gx = (x + EXTENT) / unit - 0.5;
    let gy = (EXTENT - y) / unit - 0.5;
    let (qx, qy) = (gx.clamp(0.0, g - 1.0), gy.clamp(0.0, g - 1.0));
    let (x0, y0) = (qx.floor().min(g - 2.0), qy.floor().min(g - 2.0));
    let (fx, fy) = (qx - x0, qy - y0);
    let (x0, y0) = (x0 as usize, y0 as usize);
    let at = |cx: usize, cy: usize| f[cy * USER_GRID + cx];
    let top = at(x0, y0) + (at(x0 + 1, y0) - at(x0, y0)) * fx;
    let bot = at(x0, y0 + 1) + (at(x0 + 1, y0 + 1) - at(x0, y0 + 1)) * fx;
    top + (bot - top) * fy + len(gx - qx, gy - qy) * unit
}

// ---------- Geometry ----------

fn len(x: f32, y: f32) -> f32 {
    x.hypot(y)
}

fn bx(x: f32, y: f32, hx: f32, hy: f32) -> f32 {
    let (qx, qy) = (x.abs() - hx, y.abs() - hy);
    len(qx.max(0.0), qy.max(0.0)) + qx.max(qy).min(0.0)
}

/// A box with corners rounded by `r` (the same outer size).
fn rbox(x: f32, y: f32, hx: f32, hy: f32, r: f32) -> f32 {
    bx(x, y, hx - r, hy - r) - r
}

fn rot(x: f32, y: f32, a: f32) -> (f32, f32) {
    let (s, c) = a.sin_cos();
    (c * x - s * y, s * x + c * y)
}

/// An `n`-pointed star of radius `r`; `m` (2…n) — how sharp the points are.
fn star_n(x: f32, y: f32, r: f32, n: f32, m: f32) -> f32 {
    let (an, en) = (PI / n, PI / m);
    let (acx, acy) = (an.cos(), an.sin());
    let (ecx, ecy) = (en.cos(), en.sin());
    let bn = x.atan2(y).rem_euclid(2.0 * an) - an;
    let l = len(x, y);
    let (mut px, mut py) = (l * bn.cos() - r * acx, l * bn.sin().abs() - r * acy);
    let h = (-(px * ecx + py * ecy)).clamp(0.0, r * acy / ecy);
    px += ecx * h;
    py += ecy * h;
    len(px, py) * px.signum()
}

/// The distance to the segment a–b.
fn seg(x: f32, y: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let (pax, pay, bax, bay) = (x - a.0, y - a.1, b.0 - a.0, b.1 - a.1);
    let h = ((pax * bax + pay * bay) / (bax * bax + bay * bay)).clamp(0.0, 1.0);
    len(pax - bax * h, pay - bay * h)
}

/// A pixel heart (7×6 pixels), hard-edged like pixel art.
fn pixel_heart(x: f32, y: f32) -> f32 {
    const ROWS: [u8; 6] = [
        0b0110110, 0b1111111, 0b1111111, 0b0111110, 0b0011100, 0b0001000,
    ];
    let c = ((x + 1.0) * 3.5).floor();
    let r = ((6.0 / 7.0 - y) * 3.5).floor();
    let on = (0.0..7.0).contains(&c)
        && (0.0..6.0).contains(&r)
        && ROWS[r as usize] >> (6 - c as u32) & 1 == 1;
    if on { -1.0 } else { 1.0 }
}

/// The distance to shape `name` at point (x, y). Corners are softly rounded, as in the
/// pictures; the square stays sharp so that squares tile.
pub fn shape_sd(name: &str, x: f32, y: f32) -> f32 {
    if let Some(i) = icon_index(name) {
        return icon_sd(i, x, y);
    }
    if let Some(stem) = name.strip_prefix(USER_PREFIX) {
        // An own shape that cannot be read is drawn as a circle.
        return match user_field(stem) {
            Some(f) => field_sd(&f, x, y),
            None => len(x, y) - 1.0,
        };
    }
    let (ax, ay) = (x.abs(), y.abs());
    const R: f32 = 0.08;
    match name {
        "ring" => (len(x, y) - 0.72).abs() - 0.28,
        "square" => bx(x, y, 1.0, 1.0),
        "rounded" => bx(x, y, 0.55, 0.55) - 0.45,
        "plus" => rbox(x, y, 1.0, 0.34, R).min(rbox(x, y, 0.34, 1.0, R)),
        "cross" => {
            let (u, v) = rot(x, y, PI / 4.0);
            rbox(u, v, 1.2, 0.3, R).min(rbox(u, v, 0.3, 1.2, R))
        }
        "star6" => star_n(x, y, 1.0 - R, 6.0, 3.0) - R,
        "pill" => bx(x, y, 0.5, 0.0) - 0.5,
        "half-circle" => {
            let e = y + 0.5;
            (len(x, e) - (1.0 - R)).max(R - e) - R
        }
        "quarter" => {
            let (u, v) = (x + 1.0, y + 1.0);
            (len(u, v) - (1.95 - R)).max(R - u).max(R - v) - R
        }
        "chevron" => seg(ax, y, (0.0, 0.45), (0.8, -0.35)) - 0.22,
        "wave" => ((y - 0.4 * (x * PI * 1.25).sin()).abs() * 0.7 - 0.2).max(ax - 0.95),
        "target" => ((len(x, y) - 0.78).abs() - 0.2).min(len(x, y) - 0.3),
        "line-h" => bx(x, y, 0.78, 0.0) - 0.22,
        "line-v" => bx(x, y, 0.0, 0.78) - 0.22,
        "slash" => seg(x, y, (-0.72, -0.72), (0.72, 0.72)) - 0.22,
        "backslash" => seg(x, y, (-0.72, 0.72), (0.72, -0.72)) - 0.22,
        "hash" => rbox(ax - 0.36, y, 0.13, 0.95, 0.1).min(rbox(x, ay - 0.36, 0.95, 0.13, 0.1)),
        "pixel-heart" => pixel_heart(x, y),
        _ => len(x, y) - 1.0,
    }
}

/// A `px`×`px` shape icon (coverage 0…1 by rows) — for the shape picker in the UI.
pub fn shape_icon(name: &str, px: u32) -> Vec<f32> {
    let s = px as f32;
    let aa = 2.4 / s;
    (0..px * px)
        .map(|i| {
            let (x, y) = ((i % px) as f32, (i / px) as f32);
            let u = ((x + 0.5) / s * 2.0 - 1.0) / 0.86;
            let v = (1.0 - (y + 0.5) / s * 2.0) / 0.86;
            let d = if name == "symbol" {
                // An "A" of two strokes and a crossbar — the "font symbol" mark.
                let leg = |sx: f32| {
                    let (a, b) = rot(u - sx * 0.3, v, -sx * 0.33);
                    bx(a, b, 0.11, 0.95)
                };
                leg(-1.0)
                    .min(leg(1.0))
                    .min(bx(u, v + 0.2, 0.32, 0.1))
                    .max(v.abs() - 0.9)
            } else {
                shape_sd(name, u, v)
            };
            ((aa - d) / (2.0 * aa)).clamp(0.0, 1.0)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shape_covers_its_centre_area_and_fits_the_cell() {
        for &s in VECTOR_SHAPES {
            let icon = shape_icon(s, 48);
            let filled = icon.iter().filter(|&&c| c > 0.5).count();
            assert!(filled > 48 * 48 / 12, "{s}: too small ({filled})");
            assert!(filled < 48 * 48 * 95 / 100, "{s}: fills everything");
            // The cell corners are empty (except for the square).
            if s != "square" {
                assert!(icon[0] < 0.5 && icon[48 * 48 - 1] < 0.5, "{s}: corner");
            }
        }
        for set in [
            "halloween",
            "love",
            "geometric",
            "cosmic",
            "nature",
            "pixel",
        ] {
            assert!(shape_set(set).unwrap().iter().all(|s| SHAPES.contains(s)));
        }
    }

    #[test]
    fn every_shape_is_drawn_and_the_atlas_holds_every_picture() {
        let a = atlas();
        assert_eq!(a.width, COLS * GRID);
        assert_eq!(a.px.len() / a.width, ICONS.len().div_ceil(COLS) * GRID);
        // A name that no arm draws falls back to the circle: none but "circle" may.
        let circle = shape_icon("circle", 32);
        for &s in VECTOR_SHAPES.iter().filter(|s| **s != "circle") {
            assert_ne!(shape_icon(s, 32), circle, "{s} is not drawn");
        }
        assert!(ICONS.iter().all(|s| VECTOR_SHAPES.contains(s)));
        // Far from a picture the distance keeps growing (halos use it).
        assert!(shape_sd("heart", 3.0, 0.0) > 1.5);
        assert!(shape_sd("heart", 0.0, 0.0) < -0.3);
    }

    #[test]
    fn own_svg_shapes_come_from_their_folder() {
        let _one = TEST_USER_DIR.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("gc-user-shapes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // A square of 6 out of 10 units: ±0.6 in shape units.
        std::fs::write(
            dir.join("Box.svg"),
            r#"<svg viewBox="0 0 10 10"><rect x="2" y="2" width="6" height="6"/></svg>"#,
        )
        .unwrap();
        std::fs::write(dir.join("broken.svg"), "not a picture").unwrap();
        std::fs::write(dir.join("notes.txt"), "-").unwrap();
        set_user_dir(Some(dir.clone()));
        assert_eq!(user_shapes(), ["svg:Box", "svg:broken"]);
        let near = |a: f32, b: f32| (a - b).abs() < 0.05;
        assert!(near(shape_sd("svg:Box", 0.0, 0.0), -0.6));
        assert!(near(shape_sd("svg:Box", 0.9, 0.3), 0.3));
        assert!(near(shape_sd("svg:Box", 2.0, 0.0), 1.4), "past the field");
        // What cannot be read is a circle; names that leave the folder are not read.
        assert_eq!(shape_sd("svg:broken", 0.0, 0.0), -1.0);
        assert_eq!(shape_sd("svg:../Box", 0.0, 0.0), -1.0);
        assert!(!valid_stem("a/b") && !valid_stem("..") && valid_stem("my star"));
        set_user_dir(None);
        assert!(user_shapes().is_empty());
        assert_eq!(
            shape_sd("svg:Box", 0.0, 0.0),
            -1.0,
            "forgotten with the folder"
        );
        std::fs::remove_dir_all(dir).ok();
    }
}
