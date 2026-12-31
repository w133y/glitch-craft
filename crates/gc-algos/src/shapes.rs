//! Shape grids: each cell gets the average colour (the nearest in the palette),
//! and the shape is drawn in that colour on the background.
use crate::{Category, Effect, EffectCtx, EffectMeta, Features, tune, util};
use gc_core::params::{dropdown, slider};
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

const fn cell_size(default: f64) -> ControlDef {
    slider("cellSize", "Cell Size", 2.0, 64.0, 1.0, default).within(1.0, 4000.0)
}
/// Of the size the effect draws it at.
const SHAPE_SIZE: ControlDef = slider("shapeSize", "Shape Size", 10.0, 200.0, 1.0, 100.0)
    .within(0.0, 1000.0)
    .tuning();
/// Above zero shapes shrink where the picture is light, below — where it is dark.
const BY_TONE: ControlDef =
    slider("sizeByTone", "Size by Brightness", -100.0, 100.0, 1.0, 0.0).tuning();
const fn paper(default: &'static str) -> ControlDef {
    dropdown(
        "background",
        "Background",
        &["dark", "light", "photo"],
        default,
    )
}

/// How a shape grid lies on the picture.
struct Grid {
    /// Cell size in pixels at 1×.
    cell: f32,
    angle: f32,
    /// The share of its usual size a shape is drawn at.
    size: f32,
    by_tone: f32,
    /// Behind the shapes; `None` — the picture itself.
    bg: Option<Rgb>,
}

impl Grid {
    /// From the effect's settings; `cell` and `angle` — the ones it computes on its own.
    fn of(ctx: &EffectCtx, p: &ParamMap, cell: f32, angle: f32) -> Self {
        let (dark, light) = util::darkest_lightest(ctx.palette);
        Self {
            cell,
            angle,
            size: (p.num(SHAPE_SIZE.id) / 100.0) as f32,
            by_tone: (p.num(BY_TONE.id) / 100.0) as f32,
            bg: match p.text("background") {
                "light" => Some(light),
                "photo" => None,
                _ => Some(dark),
            },
        }
    }

    /// The size of the shape in a cell with brightness `tone` (0..1).
    fn size_at(&self, tone: f32) -> f32 {
        if self.by_tone == 0.0 {
            return self.size;
        }
        let t = if self.by_tone > 0.0 { 1.0 - tone } else { tone };
        let shrink = self.by_tone.abs() * (1.0 - t.clamp(0.0, 1.0).sqrt());
        self.size * (1.0 - shrink).max(0.0)
    }
}

/// Draws a shape grid. `inside(u, v, tone)` — whether the local point (u, v ∈ [−0.5, 0.5))
/// belongs to the shape for a cell with brightness `tone` (0..1).
fn shape_grid(
    img: &Image,
    ctx: &EffectCtx,
    g: &Grid,
    inside: impl Fn(f32, f32, f32) -> bool + Sync,
) -> Image {
    let cell = ctx.px(g.cell);
    let block = (cell.round() as u32).max(1);
    let avg = util::downscale_box(img, block);
    let (s, c) = g.angle.to_radians().sin_cos();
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
        let tone = util::luma(col);
        let k = g.size_at(tone);
        (k > 0.0 && inside(fu / k, fv / k, tone)).then_some((i as i64, j as i64, col))
    };
    let own = |c: [f32; 3]| {
        let [r, g, b] = c.map(|v| (v * 255.0).round() as u8);
        Rgb(r, g, b)
    };
    let base = util::map_pixels(img, |x, y, c| match shape(x, y) {
        Some((_, _, col)) => ctx.palette.nearest(col),
        None => g.bg.unwrap_or_else(|| own(c)),
    });
    // Each shape can be taken apart into an object; where one left, the background shows.
    crate::pieces::finish_with(
        base,
        ctx,
        |x, y| shape(x, y).map(|(i, j, _)| crate::pieces::pack(i, j, 0)),
        |x, y| {
            let p = img.get_pixel(x, y);
            g.bg.map_or(*p, |b| image::Rgba([b.0, b.1, b.2, p[3]]))
        },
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

const GRID_8: &[ControlDef] = &[
    cell_size(8.0),
    SHAPE_SIZE,
    BY_TONE,
    tune::ANGLE,
    paper("dark"),
];

/// The grid of the plain shapes: size and angle as set.
fn regular(ctx: &EffectCtx, p: &ParamMap) -> Grid {
    let angle = p.num(tune::ANGLE.id) as f32;
    Grid::of(ctx, p, p.num("cellSize") as f32, angle)
}

static CIRCLE_META: EffectMeta = meta(
    "circle-grid",
    "Circle Grid",
    "Flat solid-color circles on a regular grid.",
    GRID_8,
);
shape!(CircleGrid, CIRCLE_META, |img, ctx, p| {
    shape_grid(img, ctx, &regular(ctx, p), |u, v, _| {
        u * u + v * v < 0.45 * 0.45
    })
});

static DIAMOND_GRID_META: EffectMeta = meta(
    "diamond-grid",
    "Diamond Grid",
    "Flat solid-color diamonds on a regular grid.",
    GRID_8,
);
shape!(DiamondGrid, DIAMOND_GRID_META, |img, ctx, p| {
    shape_grid(img, ctx, &regular(ctx, p), |u, v, _| {
        u.abs() + v.abs() < 0.5
    })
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
    &[
        cell_size(12.0),
        SHAPE_SIZE,
        BY_TONE,
        tune::ANGLE,
        paper("dark"),
    ],
);
shape!(HeartGrid, HEART_META, |img, ctx, p| {
    shape_grid(img, ctx, &regular(ctx, p), |u, v, _| in_heart(u, v))
});

static GROUT_META: EffectMeta = meta(
    "grout-tiles",
    "Grout Tiles",
    "Square tiles with grout lines between them.",
    GRID_8,
);
shape!(GroutTiles, GROUT_META, |img, ctx, p| {
    shape_grid(img, ctx, &regular(ctx, p), |u, v, _| {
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
        SHAPE_SIZE,
        paper("light"),
    ],
);
shape!(BenDay, BEN_DAY_META, |img, ctx, p| {
    let cell = (4.0 + (100.0 - p.num("density") as f32) / 5.0).max(1.0);
    let g = Grid::of(ctx, p, cell, p.num("variation") as f32);
    shape_grid(img, ctx, &g, |u, v, tone| {
        let r = 0.72 * (1.0 - tone).max(0.0).sqrt();
        u * u + v * v < r * r
    })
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
        let out = crate::run(
            &HeartGrid,
            &img,
            &settings(),
            &defaults(HeartGrid.meta().controls),
        );
        for y in 0..48 {
            for x in 0..48 {
                let mx = (x / 12) * 12 + 11 - x % 12;
                assert_eq!(out.get_pixel(x, y), out.get_pixel(mx, y));
            }
        }
        assert!(in_heart(0.0, 0.0) && !in_heart(0.49, -0.49));
    }

    #[test]
    fn shapes_change_size_with_tone_and_lie_on_any_background() {
        let img = Image::from_fn(80, 40, |x, _| {
            let v = if x < 40 { 40 } else { 220 };
            Rgba([v, v, v, 255])
        });
        let base = defaults(CircleGrid.meta().controls);
        let run = |k: &str, v: gc_core::params::ParamValue| {
            let mut p = base.clone();
            p.set(k, v);
            crate::run(&CircleGrid, &img, &settings(), &p)
        };
        // The background is black, the light half has white circles.
        let white = |i: &Image| i.pixels().filter(|p| p[0] == 255 && p[1] == 255).count();
        let plain = white(&run("shapeSize", 100.0.into()));
        assert!(white(&run("shapeSize", 60.0.into())) < plain);
        assert!(
            white(&run("sizeByTone", 100.0.into())) < white(&run("sizeByTone", (-100.0).into()))
        );
        assert_eq!(white(&run("shapeSize", 0.0.into())), 0);
        assert!(white(&run("background", "light".into())) > plain);
        // On the picture itself its own grey shows between the circles.
        assert!(colors(&run("background", "photo".into())).contains(&[220, 220, 220]));
        assert!(run("angle", (-30.0).into()) != run("angle", 0.0.into()));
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
