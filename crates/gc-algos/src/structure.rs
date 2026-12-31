//! Special: structural effects — honeycomb, Sobel contours, offset contour lines, topography.
use crate::ordered::{PickPalette, bayer};
use crate::polygon::{self, hex_key};
use crate::tune;
use crate::{Category, Effect, EffectCtx, EffectMeta, Features, util};
use gc_core::params::slider;
use gc_core::{ControlDef, Image, ParamMap};

const fn meta(
    id: &'static str,
    name: &'static str,
    description: &'static str,
    controls: &'static [ControlDef],
) -> EffectMeta {
    EffectMeta {
        id,
        name,
        category: Category::Special,
        description,
        features: Features::ALL,
        controls,
    }
}

macro_rules! effect {
    ($ty:ident, $meta:ident, |$img:ident, $ctx:ident, $p:ident| $body:expr) => {
        pub struct $ty;
        impl Effect for $ty {
            fn meta(&self) -> &EffectMeta {
                &$meta
            }
            fn apply(&self, $img: &Image, $ctx: &EffectCtx, $p: &ParamMap) -> Image {
                $body
            }
        }
    };
}

// Hexagonal cells: listed with the polygon mosaics.
static HONEYCOMB_META: EffectMeta = EffectMeta {
    category: Category::Polygon,
    ..meta(
        "honeycomb",
        "Honeycomb Dither",
        "Hexagonal cells are averaged, then dithered with a Bayer pattern.",
        &[
            slider("cellSize", "Cell Size", 2.0, 40.0, 1.0, 8.0).within(0.0, 10_000.0),
            tune::ANGLE,
            polygon::GAP,
            polygon::VARIATION,
            tune::STRENGTH,
            tune::SHIFT,
        ],
    )
};
effect!(Honeycomb, HONEYCOMB_META, |img, ctx, p| {
    let r = ctx.px(p.num("cellSize") as f32 * 0.6 + 1.0);
    let turn = tune::Turn::of(ctx, p);
    let key = |x: f32, y: f32| {
        let (u, v) = turn.point(x, y);
        hex_key(u, v, r)
    };
    let means = util::mean_cells(img, |x, y| key(x as f32 + 0.5, y as f32 + 0.5));
    let means = polygon::varied(means, ctx, p, key);
    let m = bayer(4);
    let out = tune::threshold(&means, ctx, p, |x, y| {
        m[(y as usize % 4) * 4 + x as usize % 4]
    });
    polygon::with_gaps(out, ctx, p, key)
});

static EDGE_HATCH_META: EffectMeta = meta(
    "edge-hatch",
    "Edge Hatch",
    "Edge outlines drawn over diagonal hatching.",
    &[
        slider("edgeSensitivity", "Edge Sensitivity", 1.0, 20.0, 1.0, 1.0),
        slider("edgeThreshold", "Edge Threshold", 0.0, 100.0, 1.0, 25.0).tuning(),
        slider("lineSpacing", "Line Spacing", 2.0, 30.0, 1.0, 4.0).within(1.0, 10_000.0),
        slider("lineWidth", "Line Width", 0.0, 10.0, 1.0, 1.0).tuning(),
    ],
);
effect!(EdgeHatch, EDGE_HATCH_META, |img, ctx, p| {
    let (w, h) = img.dimensions();
    let g = util::sobel(&util::luma_buf(img), w, h);
    let es = p.num("edgeSensitivity") as f32;
    let bg = util::darkest_lightest(ctx.palette).0;
    let edge = (p.num("edgeThreshold") / 100.0) as f32;
    let (spacing, width) = (p.num("lineSpacing") as f32, p.num("lineWidth") as f32);
    let k = ctx.scale;
    let pp = PickPalette::new(ctx.palette);
    util::map_pixels(img, |x, y, c| {
        if g[(y * w + x) as usize] * es * 0.6 * k > edge {
            ctx.palette.nearest(c)
        } else if ((x + y) as f32 / k).floor().rem_euclid(spacing) < width {
            pp.color(&pp.candidates(c), 0.5)
        } else {
            bg
        }
    })
});

static RIDGE_META: EffectMeta = meta(
    "ridge-lines",
    "Ridge Lines",
    "Horizontal lines pushed up by brightness, like a ridgeline plot.",
    &[
        slider(
            "contourThreshold",
            "Contour Threshold",
            0.0,
            100.0,
            5.0,
            50.0,
        ),
        slider("lineMode", "Line Mode", 1.0, 3.0, 1.0, 1.0),
        slider("smoothing", "Smoothing", 0.0, 5.0, 1.0, 0.0),
        slider("lineSpacing", "Line Spacing", 1.0, 5.0, 1.0, 1.0),
    ],
);
effect!(RidgeLines, RIDGE_META, |img, ctx, p| {
    let (w, h) = img.dimensions();
    let k = ctx.scale;
    let radius = (p.num("smoothing") as f32 * k).round() as u32;
    let l = util::box_blur(&util::luma_buf(img), w, h, radius);
    let disp = p.num("contourThreshold") as f32 / 100.0 * 12.0;
    let period = 4.0 * p.num("lineSpacing") as f32 + 3.0;
    let thick = p.num("lineMode") as f32;
    let bg = util::darkest_lightest(ctx.palette).0;
    util::map_pixels(img, |x, y, c| {
        let yy = y as f32 / k + l[(y * w + x) as usize] * disp;
        if yy.rem_euclid(period) < thick {
            ctx.palette
                .nearest([c[0] * 0.65 + 0.35, c[1] * 0.65 + 0.35, c[2] * 0.65 + 0.35])
        } else {
            bg
        }
    })
});

static TOPO_META: EffectMeta = meta(
    "topography",
    "Topography",
    "Contour-map lines over posterized tones, with analog noise warping.",
    &[
        slider("warpIntensity", "Warp Intensity", 1.0, 20.0, 1.0, 1.0),
        slider("scale", "Scale", 5.0, 200.0, 1.0, 40.0).within(1.0, 10_000.0),
        slider("levels", "Levels", 2.0, 40.0, 1.0, 12.0),
        slider("lineWidth", "Line Width", 0.0, 100.0, 1.0, 12.0).tuning(),
        slider("smoothing", "Smoothing", 0.0, 10.0, 1.0, 2.0).within(0.0, 100.0),
    ],
);
effect!(Topography, TOPO_META, |img, ctx, p| {
    let (w, h) = img.dimensions();
    let k = ctx.scale;
    let blur = (p.num("smoothing") as f32 * k).round() as u32;
    let l = util::box_blur(&util::luma_buf(img), w, h, blur);
    let (size, levels) = (p.num("scale") as f32, p.num("levels") as f32);
    let line = (p.num("lineWidth") / 100.0) as f32;
    let warp = p.num("warpIntensity") as f32 * 0.03;
    let (dark, light) = util::darkest_lightest(ctx.palette);
    let m = bayer(4);
    let seed = ctx.seed;
    let pp = PickPalette::new(ctx.palette);
    util::map_pixels(img, |x, y, c| {
        let base = l[(y * w + x) as usize];
        let lw = base + (util::fbm(x as f32 / size / k, y as f32 / size / k, seed, 3) - 0.5) * warp;
        if (lw * levels).rem_euclid(1.0) < line {
            if base < 0.35 { light } else { dark }
        } else {
            pp.color(&pp.candidates(c), m[(y as usize % 4) * 4 + x as usize % 4])
        }
    })
});

#[cfg(test)]
mod tests {
    use super::*;
    use crate::EffectSettings;
    use gc_core::params::defaults;
    use gc_palette::Palette;
    use image::Rgba;

    #[test]
    fn diagonal_draws_edges_on_step() {
        let img = Image::from_fn(40, 40, |x, _| {
            if x < 20 {
                Rgba([0, 0, 0, 255])
            } else {
                Rgba([255, 255, 255, 255])
            }
        });
        let s = EffectSettings {
            palette: Palette::from_hex_list("BW", "T", "#000000 #ffffff"),
            ..Default::default()
        };
        let out = crate::run(&EdgeHatch, &img, &s, &defaults(EdgeHatch.meta().controls));
        // the edge near x=19/20 is white (the source colour on the right), far from the edge on the left — background
        assert_eq!(out.get_pixel(20, 10)[0], 255);
        assert_eq!(out.get_pixel(5, 10)[0], 0);
    }

    #[test]
    fn contour_on_flat_image_gives_regular_lines() {
        let img = Image::from_pixel(30, 30, Rgba([128, 128, 128, 255]));
        let s = EffectSettings {
            palette: Palette::from_hex_list("BW", "T", "#000000 #ffffff"),
            ..Default::default()
        };
        let p = defaults(RidgeLines.meta().controls).with("contourThreshold", 0.0);
        let out = crate::run(&RidgeLines, &img, &s, &p);
        // period 7, thickness 1 px → exactly 1 row in 7 is white
        let white_rows: Vec<u32> = (0..30).filter(|&y| out.get_pixel(0, y)[0] == 255).collect();
        assert_eq!(white_rows, vec![0, 7, 14, 21, 28]);
    }
}
