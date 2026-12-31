//! Threshold patterns: each effect sets a threshold `t(x, y)` ∈ [0, 1), and
//! `ordered::threshold` mixes palette colours (pattern dithering).
use crate::ordered::{bayer, blue_noise_32, cell_matrix};
use crate::tune::{self, ANGLE, SHIFT, STRENGTH, Turn, cell_of};
use crate::{Category, Effect, EffectCtx, EffectMeta, Features, util};
use gc_core::params::{dial, dropdown, slider};
use gc_core::{ControlDef, Image, ParamMap};
use std::f32::consts::{FRAC_1_SQRT_2, TAU};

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

static SQUARE_DOTS_META: EffectMeta = meta(
    "square-dots",
    "Square Dots",
    "Square clustered dots that grow with the tone.",
    &[
        slider("dotSize", "Dot Size", 4.0, 30.0, 1.0, 4.0).px(),
        ANGLE,
        STRENGTH,
        SHIFT,
    ],
);
effect!(SquareDots, SQUARE_DOTS_META, |img, ctx, p| {
    let s = (p.num("dotSize").round() as u32).max(1);
    let m = cell_matrix(s, |dx, dy| {
        dx.abs().max(dy.abs()) + 1e-3 * (dx * dx + dy * dy)
    });
    let turn = Turn::of(ctx, p);
    tune::threshold(img, ctx, p, |x, y| cell_of(&m, s as usize, turn.at(x, y)))
});

static CAMO_META: EffectMeta = meta(
    "camo",
    "Camouflage",
    "Organic camouflage blotches driven by fractal noise.",
    &[
        slider("density", "Density", 3.0, 100.0, 1.0, 30.0).px(),
        slider("detail", "Detail", 1.0, 6.0, 1.0, 3.0).within(1.0, 10.0),
        STRENGTH,
        SHIFT,
    ],
);
effect!(Camo, CAMO_META, |img, ctx, p| {
    let d = p.num("density") as f32;
    let seed = ctx.seed;
    let octaves = p.num("detail").round() as u32;
    tune::threshold(img, ctx, p, |x, y| {
        let n = util::fbm(x as f32 / d, y as f32 / d, seed, octaves);
        ((n - 0.5) * 1.5 + 0.5).clamp(0.0, 0.999)
    })
});

static CHECKERS_META: EffectMeta = meta(
    "checkers",
    "Checkerboard",
    "Checkerboard blocks at four tone levels.",
    &[
        dropdown(
            "checkersSize",
            "Pattern Size",
            &["small", "medium", "large"],
            "medium",
        ),
        ANGLE,
        STRENGTH,
        SHIFT,
    ],
);
effect!(Checkers, CHECKERS_META, |img, ctx, p| {
    let s = match p.text("checkersSize") {
        "small" => 2.0,
        "large" => 8.0,
        _ => 4.0,
    };
    let s = (ctx.px(s).round() as u32).max(1);
    let m = bayer(2);
    let turn = Turn::of(ctx, p);
    tune::threshold(img, ctx, p, |x, y| {
        let (x, y) = turn.at(x, y);
        cell_of(&m, 2, (x.div_euclid(s as i64), y.div_euclid(s as i64)))
    })
});

static CROSSHATCH_META: EffectMeta = meta(
    "crosshatch",
    "Crosshatch",
    "Engraving-style hatching: darker tones add more line directions.",
    &[
        slider("lineSpacing", "Line Spacing", 1.0, 20.0, 1.0, 1.0),
        slider("lineWidth", "Line Width", 1.0, 10.0, 1.0, 1.0).tuning(),
        slider("directions", "Directions", 1.0, 4.0, 1.0, 4.0),
        ANGLE,
        STRENGTH,
        SHIFT,
    ],
);
effect!(Crosshatch, CROSSHATCH_META, |img, ctx, p| {
    // Spacing and line width (1 px at 1×) grow with the resolution.
    let s = (ctx.px(p.num("lineSpacing") as f32 + 3.0).round() as i64).max(2);
    let th = (ctx.px(p.num("lineWidth") as f32).round() as i64).clamp(1, s - 1);
    let on = |v: i64| v.rem_euclid(s) < th;
    // How many of the four line directions are drawn, the darkest tones' first.
    let ways = p.num("directions").round() as i64;
    let turn = Turn::of(ctx, p);
    tune::threshold(img, ctx, p, |x, y| {
        let (x, y) = turn.at(x, y);
        let mut t: f32 = 0.999;
        if on(x + y) {
            t = t.min(0.19);
        }
        if ways > 1 && on(x - y) {
            t = t.min(0.39);
        }
        if ways > 2 && on(y - s / 2) {
            t = t.min(0.59);
        }
        if ways > 3 && on(x - s / 2) {
            t = t.min(0.79);
        }
        t
    })
});

static DIAMOND_META: EffectMeta = meta(
    "diamond",
    "Diamond Dots",
    "Diamond-shaped clustered dots.",
    &[
        slider("period", "Pattern Period", 1.0, 20.0, 1.0, 8.0).within(0.0, 300.0),
        ANGLE,
        STRENGTH,
        SHIFT,
    ],
);
effect!(Diamond, DIAMOND_META, |img, ctx, p| {
    let c = (ctx.px(2.0 * p.num("period") as f32 + 2.0).round() as u32).max(1);
    let m = cell_matrix(c, |dx, dy| dx.abs() + dy.abs() + 1e-3 * (dx * dx + dy * dy));
    let turn = Turn::of(ctx, p);
    tune::threshold(img, ctx, p, |x, y| cell_of(&m, c as usize, turn.at(x, y)))
});

static STREET_META: EffectMeta = meta(
    "street-grid",
    "Street Grid",
    "Horizontal and vertical ramps woven together like a street map.",
    &[
        slider("cellSize", "Cell Size", 2.0, 64.0, 1.0, 8.0),
        ANGLE,
        STRENGTH,
        SHIFT,
    ],
);
effect!(StreetGrid, STREET_META, |img, ctx, p| {
    let s = (ctx.px(p.num("cellSize") as f32).round() as i64).max(1);
    let turn = Turn::of(ctx, p);
    tune::threshold(img, ctx, p, |x, y| {
        let (x, y) = turn.at(x, y);
        let across = (x.div_euclid(s) + y.div_euclid(s)).rem_euclid(2) == 0;
        let along = if across { x } else { y };
        (along.rem_euclid(s) as f32 + 0.5) / s as f32
    })
});

static OFFSET_META: EffectMeta = meta(
    "offset-screen",
    "Offset Screen",
    "A 45° screen of dots, as in offset printing.",
    &[
        slider("dotScale", "Dot Scale", 3.0, 20.0, 1.0, 8.0).px(),
        dial("angle", "Angle", 45.0),
        STRENGTH,
        SHIFT,
    ],
);
effect!(OffsetScreen, OFFSET_META, |img, ctx, p| {
    let s = p.num("dotScale") as f32;
    let turn = (p.num("angle") != 45.0).then(|| Turn::of(ctx, p));
    tune::threshold(img, ctx, p, |x, y| {
        let (x, y) = (x as f32, y as f32);
        let (u, v) = match &turn {
            Some(t) => t.point(x, y),
            None => ((x + y) * FRAC_1_SQRT_2, (y - x) * FRAC_1_SQRT_2),
        };
        (0.5 + 0.25 * ((TAU * u / s).cos() + (TAU * v / s).cos())).clamp(0.0, 0.999)
    })
});

static STIPPLING_META: EffectMeta = meta(
    "stippling",
    "Stippling",
    "Blue-noise stipple dots; higher density gives more dots overall.",
    &[
        slider("dotDensity", "Dot Density", 1.0, 20.0, 1.0, 1.0),
        tune::SCALE,
        STRENGTH,
        SHIFT,
    ],
);
effect!(Stippling, STIPPLING_META, |img, ctx, p| {
    // Threshold gamma: higher density → lower thresholds → more dark dots.
    let g = 0.5 + p.num("dotDensity") as f32 * 0.1;
    let m = blue_noise_32();
    let turn = Turn::of(ctx, p);
    tune::threshold(img, ctx, p, |x, y| {
        cell_of(m, 32, turn.at(x, y)).powf(g).min(0.999)
    })
});

#[cfg(test)]
mod tests {
    use super::*;
    use crate::EffectSettings;
    use gc_core::params::defaults;
    use gc_palette::Palette;
    use image::Rgba;

    fn gray(v: u8) -> Image {
        Image::from_pixel(48, 48, Rgba([v, v, v, 255]))
    }
    fn run_bw(e: &dyn Effect, img: &Image, p: &ParamMap) -> Image {
        let s = EffectSettings {
            palette: Palette::from_hex_list("BW", "T", "#000000 #ffffff"),
            ..Default::default()
        };
        crate::run(e, img, &s, p)
    }
    fn white_ratio(img: &Image) -> f32 {
        img.pixels().filter(|p| p[0] == 255).count() as f32 / (img.width() * img.height()) as f32
    }

    #[test]
    fn crosshatch_extremes() {
        let p = defaults(Crosshatch.meta().controls);
        assert_eq!(white_ratio(&run_bw(&Crosshatch, &gray(255), &p)), 1.0);
        assert_eq!(white_ratio(&run_bw(&Crosshatch, &gray(0), &p)), 0.0);
        let mid = white_ratio(&run_bw(&Crosshatch, &gray(128), &p));
        assert!(mid > 0.3 && mid < 0.95, "{mid}");
    }

    #[test]
    fn a_pattern_turned_inside_out_or_shifted() {
        let p = ParamMap::new().with("dotSize", 8.0);
        let at = |v: u8, k: &str, x: f64| {
            white_ratio(&run_bw(&SquareDots, &gray(v), &p.clone().with(k, x)))
        };
        // Inside out: the same tone, the dots in the other places.
        let a = run_bw(&SquareDots, &gray(100), &p);
        let b = run_bw(
            &SquareDots,
            &gray(100),
            &p.clone().with("patternStrength", -100.0),
        );
        assert!(a != b);
        assert!((white_ratio(&a) - white_ratio(&b)).abs() < 0.1);
        // No pattern at all: a flat colour.
        assert_eq!(at(100, "patternStrength", 0.0), 0.0);
        assert!(at(100, "toneShift", 40.0) > at(100, "toneShift", 0.0));
        assert!(at(100, "toneShift", -40.0) < at(100, "toneShift", 0.0));
        // Turned: the tone holds.
        assert!((at(100, "angle", 30.0) - 100.0 / 255.0).abs() < 0.12);
        assert_eq!(at(100, "angle", 360.0), at(100, "angle", 0.0));
    }

    #[test]
    fn block_tone_reproduces_tone() {
        let p = ParamMap::new().with("dotSize", 8.0);
        for v in [64u8, 128, 192] {
            let r = white_ratio(&run_bw(&SquareDots, &gray(v), &p));
            assert!((r - v as f32 / 255.0).abs() < 0.12, "v={v} r={r}");
        }
    }

    #[test]
    fn checkers_medium_blocks_are_4px() {
        let out = run_bw(&Checkers, &gray(128), &defaults(Checkers.meta().controls));
        for by in 0..12 {
            for bx in 0..12 {
                let first = out.get_pixel(bx * 4, by * 4);
                for i in 0..16 {
                    assert_eq!(out.get_pixel(bx * 4 + i % 4, by * 4 + i / 4), first);
                }
            }
        }
    }
}
