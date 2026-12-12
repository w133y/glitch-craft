//! Polygon mosaics: each tessellation cell is filled with the average colour
//! (the nearest in the palette). The cell is defined by a key function `(x, y) -> Key`.
use crate::{Category, Effect, EffectCtx, EffectMeta, Features, util};
use gc_core::params::{dropdown, toggle};
use gc_core::{ControlDef, Image, ParamMap};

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

/// Triangle grid: base `s`, row height `h`, adjacent rows shifted by half a base.
pub fn tri_key(x: u32, y: u32, s: f32, h: f32) -> Key {
    let fy = (y as f32 + 0.5) / h;
    let row = fy.floor();
    let fx = (x as f32 + 0.5) / s - row * 0.5;
    let col = fx.floor();
    let upper = (fx - col) + (fy - row) > 1.0;
    (col as i64, row as i64, upper as u8)
}

/// Hexagonal grid (pointy-top), radius `r`.
pub fn hex_key(x: u32, y: u32, r: f32) -> Key {
    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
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
pub fn penta_key(x: u32, y: u32, vertical: bool, k: f32) -> Key {
    let (w, h, a) = (14.0 * k, 9.0 * k, 3.0 * k);
    let (px, py) = if vertical {
        (y as f32 + 0.5, x as f32 + 0.5)
    } else {
        (x as f32 + 0.5, y as f32 + 0.5)
    };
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
pub fn low_poly_key(kind: &str, x: u32, y: u32, s: f32) -> Key {
    match kind {
        "isosceles" => return tri_key(x, y, s, s),
        "golden-triangle" => return tri_key(x, y, s, s * 1.539),
        _ => {}
    }
    let (fx, fy) = ((x as f32 + 0.5) / s, (y as f32 + 0.5) / s);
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

const CELL: f32 = 16.0;

/// A mosaic by `key`; its cells can be taken apart into objects.
fn mosaic(img: &Image, ctx: &EffectCtx, key: impl Fn(u32, u32) -> Key + Sync) -> Image {
    let base = util::fill_cells(img, ctx.palette, &key);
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
    &[],
);
impl Effect for TriangleMosaic {
    fn meta(&self) -> &EffectMeta {
        &TRIANGLE_META
    }
    fn apply(&self, img: &Image, ctx: &EffectCtx, _p: &ParamMap) -> Image {
        let s = ctx.px(CELL);
        mosaic(img, ctx, |x, y| tri_key(x, y, s, s * 0.866))
    }
}

pub struct HexMosaic;
static HEX_META: EffectMeta = meta("hex-mosaic", "Hex Mosaic", "A mosaic of hexagons.", &[]);
impl Effect for HexMosaic {
    fn meta(&self) -> &EffectMeta {
        &HEX_META
    }
    fn apply(&self, img: &Image, ctx: &EffectCtx, _p: &ParamMap) -> Image {
        let r = ctx.px(CELL * 0.6);
        mosaic(img, ctx, |x, y| hex_key(x, y, r))
    }
}

pub struct PentagonMosaic;
static PENTAGON_META: EffectMeta = meta(
    "pentagon-mosaic",
    "Pentagon Mosaic",
    "A mosaic of interlocking house-shaped pentagons.",
    &[toggle("vertical", "Vertical", false)],
);
impl Effect for PentagonMosaic {
    fn meta(&self) -> &EffectMeta {
        &PENTAGON_META
    }
    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let v = p.flag("vertical");
        let k = ctx.scale;
        mosaic(img, ctx, |x, y| penta_key(x, y, v, k))
    }
}

pub struct LowPoly;
static LOW_META: EffectMeta = meta(
    "low-poly",
    "Low-Poly",
    "Regular low-poly triangulation in several triangle layouts.",
    &[dropdown(
        "triangleType",
        "Triangle Type",
        LOW_POLY_KINDS,
        "isosceles",
    )],
);
impl Effect for LowPoly {
    fn meta(&self) -> &EffectMeta {
        &LOW_META
    }
    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let kind = p.text("triangleType").to_string();
        let s = ctx.px(CELL);
        mosaic(img, ctx, |x, y| low_poly_key(&kind, x, y, s))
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

    fn assert_cells_uniform(name: &str, key: impl Fn(u32, u32) -> Key + Sync) {
        let img = fixture();
        let pal = find_builtin("RGB 64").unwrap();
        let out = util::fill_cells(&img, pal, &key);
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
    fn hex_cell_count_matches_area() {
        let r = 9.6f32;
        let cells: HashSet<Key> = (0..256 * 256)
            .map(|i| hex_key(i % 256, i / 256, r))
            .collect();
        let expected = 256.0 * 256.0 / (1.5 * 3f32.sqrt() * r * r);
        let ratio = cells.len() as f32 / expected;
        assert!((0.8..1.3).contains(&ratio), "{} vs {expected}", cells.len());
    }

    #[test]
    fn layouts_split_cells_into_expected_parts() {
        let parts = |k: &str| -> HashSet<u8> {
            (0..16 * 16)
                .map(|i| low_poly_key(k, i % 16, i / 16, 16.0).2)
                .collect()
        };
        assert_eq!(parts("pyramid").len(), 4);
        assert_eq!(parts("sawtooth").len(), 2);
        assert_eq!(parts("arrowhead").len(), 3);
    }
}
