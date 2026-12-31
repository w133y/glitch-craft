//! Polygon mosaics: each tessellation cell is filled with the average colour
//! (the nearest in the palette). The cell is defined by a key function `(x, y) -> Key`.
use crate::tune::{self, Turn};
use crate::{Category, Effect, EffectCtx, EffectMeta, Features, util};
use gc_core::params::{dropdown, slider, toggle};
use gc_core::{ControlDef, Image, ParamMap};
use gc_palette::Rgb;

pub type Key = (i64, i64, u8);

const POLY_FEATURES: Features = Features {
    palette: true,
    depth: true,
    dpi: true,
    lum: false,
};

const fn meta(
    id: &'static str,
    name: &'static str,
    description: &'static str,
    controls: &'static [ControlDef],
) -> EffectMeta {
    EffectMeta {
        id,
        name,
        category: Category::Polygon,
        description,
        features: POLY_FEATURES,
        controls,
    }
}

// The layouts take a point: the centre of pixel (x, y) is (x + 0.5, y + 0.5).

/// Triangle grid: base `s`, row height `h`, adjacent rows shifted by half a base.
pub fn tri_key(x: f32, y: f32, s: f32, h: f32) -> Key {
    let fy = y / h;
    let row = fy.floor();
    let fx = x / s - row * 0.5;
    let col = fx.floor();
    let upper = (fx - col) + (fy - row) > 1.0;
    (col as i64, row as i64, upper as u8)
}

/// Hexagonal grid (pointy-top), radius `r`.
pub fn hex_key(px: f32, py: f32, r: f32) -> Key {
    let q = (3f32.sqrt() / 3.0 * px - py / 3.0) / r;
    let rr = (2.0 / 3.0 * py) / r;
    let (cx, cz) = (q, rr);
    let cy = -cx - cz;
    let (mut rx, ry, mut rz) = (cx.round(), cy.round(), cz.round());
    let (dx, dy, dz) = ((rx - cx).abs(), (ry - cy).abs(), (rz - cz).abs());
    if dx > dy && dx > dz {
        rx = -ry - rz;
    } else if dy <= dz {
        rz = -rx - ry;
    }
    (rx as i64, rz as i64, 0)
}

/// A prismatic pentagonal "house" tiling: pairs of rows of height 2H, width W,
/// roof height A (all `k` times larger). The upper row — roofs down, the lower — roofs up.
pub fn penta_key(x: f32, y: f32, vertical: bool, k: f32) -> Key {
    let (w, h, a) = (14.0 * k, 9.0 * k, 3.0 * k);
    let (px, py) = if vertical { (y, x) } else { (x, y) };
    let band = (py / (2.0 * h)).floor();
    let ly = py - band * 2.0 * h;
    let f = px / w - (px / w).floor();
    let tri = 1.0 - (2.0 * f - 1.0).abs();
    let yb = h + a * (1.0 - 2.0 * tri);
    if ly < yb {
        (((px + w / 2.0) / w).floor() as i64, band as i64, 0)
    } else {
        ((px / w).floor() as i64, band as i64, 1)
    }
}

pub const LOW_POLY_KINDS: &[&str] = &[
    "isosceles",
    "pyramid",
    "sawtooth",
    "half-equilateral",
    "golden-triangle",
    "arrowhead",
];

/// Low-poly: regular triangle splits of cell `s` by type `kind`.
pub fn low_poly_key(kind: &str, x: f32, y: f32, s: f32) -> Key {
    match kind {
        "isosceles" => return tri_key(x, y, s, s),
        "golden-triangle" => return tri_key(x, y, s, s * 1.539),
        _ => {}
    }
    let (fx, fy) = (x / s, y / s);
    let (col, row) = (fx.floor(), fy.floor());
    let (u, v) = (fx - col, fy - row);
    let part = match kind {
        "pyramid" => {
            if v < u && v < 1.0 - u {
                0
            } else if v > u && v > 1.0 - u {
                1
            } else if u < 0.5 {
                2
            } else {
                3
            }
        }
        "half-equilateral" => {
            if (col as i64 + row as i64) % 2 == 0 {
                (v > u) as u8
            } else {
                (u + v > 1.0) as u8
            }
        }
        "arrowhead" => {
            let u = if row as i64 % 2 == 0 { u } else { 1.0 - u };
            if v < 0.5 * u {
                1
            } else if v > 1.0 - 0.5 * u {
                2
            } else {
                0
            }
        }
        _ => (v > u) as u8, // sawtooth
    };
    (col as i64, row as i64, part)
}

const fn cell_size(default: f64) -> ControlDef {
    slider("cellSize", "Cell Size", 4.0, 100.0, 1.0, default).within(1.0, 10_000.0)
}
/// Lines between the pieces, in pixels: dark above zero, light below.
pub(crate) const GAP: ControlDef = slider("gap", "Cell Gap", -10.0, 20.0, 1.0, 0.0).tuning();
/// How far each piece's brightness strays from the picture.
pub(crate) const VARIATION: ControlDef =
    slider("variation", "Tone Variation", 0.0, 100.0, 1.0, 0.0).tuning();

/// `means` (pieces filled with their average colours) with the brightness of each piece moved
/// at random, as set by [`VARIATION`].
pub(crate) fn varied(
    means: Image,
    ctx: &EffectCtx,
    p: &ParamMap,
    key: impl Fn(f32, f32) -> Key + Sync,
) -> Image {
    let v = (p.num(VARIATION.id) / 100.0) as f32;
    if v == 0.0 {
        return means;
    }
    util::map_pixels(&means, |x, y, c| {
        let k = key(x as f32 + 0.5, y as f32 + 0.5);
        let row = (k.1 as u32).wrapping_mul(8).wrapping_add(k.2 as u32);
        let n = (util::hash2(k.0 as u32, row, ctx.seed ^ 0x5EED) - 0.5) * v;
        let [r, g, b] = c.map(|c| ((c + n).clamp(0.0, 1.0) * 255.0).round() as u8);
        Rgb(r, g, b)
    })
}

/// Lines drawn over `out` between the pieces of `key`, as set by [`GAP`].
pub(crate) fn with_gaps(
    out: Image,
    ctx: &EffectCtx,
    p: &ParamMap,
    key: impl Fn(f32, f32) -> Key + Sync,
) -> Image {
    let gap = ctx.px(p.num(GAP.id) as f32);
    if gap == 0.0 {
        return out;
    }
    let (dark, light) = util::darkest_lightest(ctx.palette);
    let line = if gap > 0.0 { dark } else { light };
    let d = gap.abs() / 2.0;
    let o = d * std::f32::consts::FRAC_1_SQRT_2;
    let around = [
        (d, 0.0),
        (-d, 0.0),
        (0.0, d),
        (0.0, -d),
        (o, o),
        (-o, o),
        (o, -o),
        (-o, -o),
    ];
    util::map_pixels(&out, |x, y, c| {
        let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
        let k = key(x, y);
        if around.iter().any(|(dx, dy)| key(x + dx, y + dy) != k) {
            return line;
        }
        let [r, g, b] = c.map(|v| (v * 255.0).round() as u8);
        Rgb(r, g, b)
    })
}

/// A mosaic by `key`; its cells can be taken apart into objects.
fn mosaic(
    img: &Image,
    ctx: &EffectCtx,
    p: &ParamMap,
    key: impl Fn(f32, f32) -> Key + Sync,
) -> Image {
    let turn = Turn::of(ctx, p);
    let at = |x: f32, y: f32| {
        let (u, v) = turn.point(x, y);
        key(u, v)
    };
    let key = |x: u32, y: u32| at(x as f32 + 0.5, y as f32 + 0.5);
    let base = if p.num(VARIATION.id) == 0.0 {
        util::fill_cells(img, ctx.palette, key)
    } else {
        let means = varied(util::mean_cells(img, key), ctx, p, at);
        util::map_palette(&means, ctx.palette, |_, _, c| c)
    };
    let base = with_gaps(base, ctx, p, at);
    crate::pieces::finish(img, base, ctx, |x, y| {
        let k = key(x, y);
        Some(crate::pieces::pack(k.0, k.1, k.2))
    })
}

pub struct TriangleMosaic;
static TRIANGLE_META: EffectMeta = meta(
    "triangle-mosaic",
    "Triangle Mosaic",
    "A mosaic of equilateral triangles.",
    &[cell_size(16.0), tune::ANGLE, GAP, VARIATION],
);
impl Effect for TriangleMosaic {
    fn meta(&self) -> &EffectMeta {
        &TRIANGLE_META
    }
    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let s = ctx.px(p.num("cellSize") as f32);
        mosaic(img, ctx, p, |x, y| tri_key(x, y, s, s * 0.866))
    }
}

pub struct HexMosaic;
static HEX_META: EffectMeta = meta(
    "hex-mosaic",
    "Hex Mosaic",
    "A mosaic of hexagons.",
    &[cell_size(16.0), tune::ANGLE, GAP, VARIATION],
);
impl Effect for HexMosaic {
    fn meta(&self) -> &EffectMeta {
        &HEX_META
    }
    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let r = ctx.px(p.num("cellSize") as f32 * 0.6);
        mosaic(img, ctx, p, |x, y| hex_key(x, y, r))
    }
}

pub struct PentagonMosaic;
static PENTAGON_META: EffectMeta = meta(
    "pentagon-mosaic",
    "Pentagon Mosaic",
    "A mosaic of interlocking house-shaped pentagons.",
    &[
        toggle("vertical", "Vertical", false),
        cell_size(14.0),
        tune::ANGLE,
        GAP,
        VARIATION,
    ],
);
impl Effect for PentagonMosaic {
    fn meta(&self) -> &EffectMeta {
        &PENTAGON_META
    }
    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let v = p.flag("vertical");
        let k = ctx.px(p.num("cellSize") as f32 / 14.0);
        mosaic(img, ctx, p, |x, y| penta_key(x, y, v, k))
    }
}

pub struct LowPoly;
static LOW_META: EffectMeta = meta(
    "low-poly",
    "Low-Poly",
    "Regular low-poly triangulation in several triangle layouts.",
    &[
        dropdown("triangleType", "Triangle Type", LOW_POLY_KINDS, "isosceles"),
        cell_size(16.0),
        tune::ANGLE,
        GAP,
        VARIATION,
    ],
);
impl Effect for LowPoly {
    fn meta(&self) -> &EffectMeta {
        &LOW_META
    }
    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let kind = p.text("triangleType").to_string();
        let s = ctx.px(p.num("cellSize") as f32);
        mosaic(img, ctx, p, |x, y| low_poly_key(&kind, x, y, s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gc_palette::find_builtin;
    use image::Rgba;
    use std::collections::{HashMap, HashSet};

    fn fixture() -> Image {
        Image::from_fn(96, 80, |x, y| {
            Rgba([(x * 2) as u8, (y * 3) as u8, ((x + y) * 2) as u8, 255])
        })
    }

    fn assert_cells_uniform(name: &str, key: impl Fn(f32, f32) -> Key + Sync) {
        let key = |x: u32, y: u32| key(x as f32 + 0.5, y as f32 + 0.5);
        let img = fixture();
        let pal = find_builtin("RGB 64").unwrap();
        let out = util::fill_cells(&img, pal, key);
        let mut seen: HashMap<Key, [u8; 3]> = HashMap::new();
        for (x, y, p) in out.enumerate_pixels() {
            let c = [p[0], p[1], p[2]];
            assert_eq!(
                *seen.entry(key(x, y)).or_insert(c),
                c,
                "{name} cell not uniform"
            );
        }
        assert!(seen.len() > 4, "{name}: only {} cells", seen.len());
    }

    #[test]
    fn every_layout_fills_cells_uniformly() {
        assert_cells_uniform("tri", |x, y| tri_key(x, y, 16.0, 13.9));
        assert_cells_uniform("hex", |x, y| hex_key(x, y, 9.6));
        assert_cells_uniform("penta", |x, y| penta_key(x, y, false, 1.0));
        assert_cells_uniform("penta-v", |x, y| penta_key(x, y, true, 1.0));
        for k in LOW_POLY_KINDS {
            assert_cells_uniform(k, |x, y| low_poly_key(k, x, y, 16.0));
        }
    }

    #[test]
    fn gaps_are_dark_above_zero_and_light_below() {
        let img = Image::from_pixel(64, 64, Rgba([128, 128, 128, 255]));
        let s = crate::EffectSettings {
            palette: gc_palette::Palette::from_hex_list("P", "T", "#000000 #808080 #ffffff"),
            ..Default::default()
        };
        let base = gc_core::params::defaults(HexMosaic.meta().controls);
        let count = |k: &str, x: f64, v: u8| {
            let out = crate::run(&HexMosaic, &img, &s, &base.clone().with(k, x));
            out.pixels().filter(|p| p[0] == v).count()
        };
        assert_eq!(count("gap", 0.0, 128), 64 * 64);
        assert!(count("gap", 2.0, 0) > 300 && count("gap", 2.0, 255) == 0);
        assert!(count("gap", -2.0, 255) > 300 && count("gap", -2.0, 0) == 0);
        assert!(count("gap", 4.0, 0) > count("gap", 2.0, 0));
        // Pieces of other tones, without lines.
        assert!(count("variation", 100.0, 128) < 64 * 64);
    }

    #[test]
    fn hex_cell_count_matches_area() {
        let r = 9.6f32;
        let cells: HashSet<Key> = (0..256 * 256)
            .map(|i| hex_key((i % 256) as f32 + 0.5, (i / 256) as f32 + 0.5, r))
            .collect();
        let expected = 256.0 * 256.0 / (1.5 * 3f32.sqrt() * r * r);
        let ratio = cells.len() as f32 / expected;
        assert!((0.8..1.3).contains(&ratio), "{} vs {expected}", cells.len());
    }

    #[test]
    fn layouts_split_cells_into_expected_parts() {
        let parts = |k: &str| -> HashSet<u8> {
            (0..16 * 16)
                .map(|i| low_poly_key(k, (i % 16) as f32 + 0.5, (i / 16) as f32 + 0.5, 16.0).2)
                .collect()
        };
        assert_eq!(parts("pyramid").len(), 4);
        assert_eq!(parts("sawtooth").len(), 2);
        assert_eq!(parts("arrowhead").len(), 3);
    }
}
