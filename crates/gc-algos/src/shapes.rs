//! Shape grids: each cell gets the average colour (the nearest in the palette),
//! and the shape is drawn in that colour on the background.
use crate::{Category, Effect, EffectCtx, EffectMeta, Features, util};
use gc_core::params::slider;
use gc_core::{ControlDef, Image, ParamMap};
use gc_palette::Rgb;

const SHAPE_FEATURES: Features = Features {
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
        category: Category::Patterned,
        description,
        features: SHAPE_FEATURES,
        controls,
    }
}

/// Draws a shape grid. `cell` — cell size in pixels, `angle_deg` — grid rotation,
/// `inside(u, v, tone)` — whether the local point (u, v ∈ [−0.5, 0.5)) belongs to the shape
/// for a cell with brightness `tone` (0..1).
pub fn shape_grid(
    img: &Image,
    ctx: &EffectCtx,
    cell: f32,
    angle_deg: f32,
    bg: Rgb,
    inside: impl Fn(f32, f32, f32) -> bool + Sync,
) -> Image {
    let cell = ctx.px(cell);
    let block = (cell.round() as u32).max(1);
    let avg = util::downscale_box(img, block);
    let (s, c) = angle_deg.to_radians().sin_cos();
    let (bw, bh) = (avg.width() as i64, avg.height() as i64);
    // The shape over pixel (x, y): its grid cell and colour, if the pixel is inside it.
    let shape = |x: u32, y: u32| {
        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
        let (u, v) = (px * c + py * s, -px * s + py * c);
        let (i, j) = ((u / cell).floor(), (v / cell).floor());
        let (fu, fv) = (u / cell - i - 0.5, v / cell - j - 0.5);
        let (uc, vc) = ((i + 0.5) * cell, (j + 0.5) * cell);
        let (cx, cy) = (uc * c - vc * s, uc * s + vc * c);
        let bx = ((cx / block as f32).floor() as i64).clamp(0, bw - 1) as u32;
        let by = ((cy / block as f32).floor() as i64).clamp(0, bh - 1) as u32;
        let col = util::px_f32(avg.get_pixel(bx, by));
        inside(fu, fv, util::luma(col)).then_some((i as i64, j as i64, col))
    };
    let base = util::map_pixels(img, |x, y, _| match shape(x, y) {
        Some((_, _, col)) => ctx.palette.nearest(col),
        None => bg,
    });
    // Each shape can be taken apart into an object; where one left, the background shows.
    let hole = image::Rgba([bg.0, bg.1, bg.2, 255]);
    crate::pieces::finish_with(
        base,
        ctx,
        |x, y| shape(x, y).map(|(i, j, _)| crate::pieces::pack(i, j, 0)),
        |x, y| image::Rgba([hole[0], hole[1], hole[2], img.get_pixel(x, y)[3]]),
    )
}

macro_rules! shape {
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

static CIRCLE_META: EffectMeta = meta(
    "circle-grid",
    "Circle Grid",
    "Flat solid-color circles on a regular grid.",
    &[],
);
shape!(CircleGrid, CIRCLE_META, |img, ctx, _p| {
    let bg = util::darkest_lightest(ctx.palette).0;
    shape_grid(img, ctx, 8.0, 0.0, bg, |u, v, _| {
        u * u + v * v < 0.45 * 0.45
    })
});

static DIAMOND_GRID_META: EffectMeta = meta(
    "diamond-grid",
    "Diamond Grid",
    "Flat solid-color diamonds on a regular grid.",
    &[],
);
shape!(DiamondGrid, DIAMOND_GRID_META, |img, ctx, _p| {
    let bg = util::darkest_lightest(ctx.palette).0;
    shape_grid(img, ctx, 8.0, 0.0, bg, |u, v, _| u.abs() + v.abs() < 0.5)
});

/// Heart: (X²+Y²−1)³ − X²Y³ < 0.
pub fn in_heart(u: f32, v: f32) -> bool {
    let (x, y) = (u * 2.7, -v * 2.7 + 0.15);
    let a = x * x + y * y - 1.0;
    a * a * a - x * x * y * y * y < 0.0
}

static HEART_META: EffectMeta = meta(
    "heart-grid",
    "Heart Grid",
    "Flat solid-color hearts on a regular grid.",
    &[],
);
shape!(HeartGrid, HEART_META, |img, ctx, _p| {
    let bg = util::darkest_lightest(ctx.palette).0;
    shape_grid(img, ctx, 12.0, 0.0, bg, |u, v, _| in_heart(u, v))
});

static GROUT_META: EffectMeta = meta(
    "grout-tiles",
    "Grout Tiles",
    "Square tiles with grout lines between them.",
    &[],
);
shape!(GroutTiles, GROUT_META, |img, ctx, _p| {
    let bg = util::darkest_lightest(ctx.palette).0;
    shape_grid(img, ctx, 8.0, 0.0, bg, |u, v, _| {
        // 0.375: the same pixels as before at 1× (6 of 8), and the same share at any scale.
        u.abs().max(v.abs()) < 0.375
    })
});

static BEN_DAY_META: EffectMeta = meta(
    "ben-day",
    "Ben-Day Dots",
    "Pop-art dots: coloured dots on a turned grid, larger where the picture is darker.",
    &[
        slider("density", "Density", 0.0, 100.0, 1.0, 20.0),
        slider("variation", "Variation", 0.0, 90.0, 1.0, 45.0),
    ],
);
shape!(BenDay, BEN_DAY_META, |img, ctx, p| {
    let cell = 4.0 + (100.0 - p.num("density") as f32) / 5.0;
    let bg = util::darkest_lightest(ctx.palette).1;
    shape_grid(
        img,
        ctx,
        cell,
        p.num("variation") as f32,
        bg,
        |u, v, tone| {
            let r = 0.72 * (1.0 - tone).max(0.0).sqrt();
            u * u + v * v < r * r
        },
    )
});

#[cfg(test)]
mod tests {
    use super::*;
    use crate::EffectSettings;
    use gc_core::params::defaults;
    use gc_palette::Palette;
    use image::Rgba;
    use std::collections::HashSet;

    fn settings() -> EffectSettings {
        EffectSettings {
            palette: Palette::from_hex_list("P", "T", "#000000 #ff0000 #ffffff"),
            ..Default::default()
        }
    }
    fn colors(img: &Image) -> HashSet<[u8; 3]> {
        img.pixels().map(|p| [p[0], p[1], p[2]]).collect()
    }

    #[test]
    fn uniform_input_gives_shape_and_background_only() {
        let img = Image::from_pixel(40, 40, Rgba([230, 20, 20, 255]));
        for e in [
            &CircleGrid as &dyn Effect,
            &DiamondGrid,
            &HeartGrid,
            &GroutTiles,
        ] {
            let out = crate::run(e, &img, &settings(), &defaults(e.meta().controls));
            assert_eq!(
                colors(&out),
                HashSet::from([[0, 0, 0], [255, 0, 0]]),
                "{}",
                e.meta().id
            );
        }
    }

    #[test]
    fn heart_is_mirror_symmetric() {
        let img = Image::from_pixel(48, 48, Rgba([230, 20, 20, 255]));
        let out = crate::run(&HeartGrid, &img, &settings(), &ParamMap::new());
        for y in 0..48 {
            for x in 0..48 {
                let mx = (x / 12) * 12 + 11 - x % 12;
                assert_eq!(out.get_pixel(x, y), out.get_pixel(mx, y));
            }
        }
        assert!(in_heart(0.0, 0.0) && !in_heart(0.49, -0.49));
    }

    #[test]
    fn pop_tone_on_white_is_paper_only() {
        let img = Image::from_pixel(40, 40, Rgba([255, 255, 255, 255]));
        let out = crate::run(
            &BenDay,
            &img,
            &settings(),
            &defaults(BenDay.meta().controls),
        );
        assert_eq!(colors(&out), HashSet::from([[255, 255, 255]]));
    }
}
