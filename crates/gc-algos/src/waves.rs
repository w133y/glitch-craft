//! Special: threshold fields — waves, radial rings, spirals, moiré, noise.
use crate::tune::{self, CENTER_X, CENTER_Y, INFLUENCE, SHIFT, STRENGTH, Turn};
use crate::{Category, Effect, EffectCtx, EffectMeta, Features, util};
use gc_core::params::{dial, slider, toggle};
use gc_core::{ControlDef, Image, ParamMap};
use std::f32::consts::{PI, TAU};

const NO_LUM: Features = Features {
    palette: true,
    depth: true,
    dpi: true,
    lum: false,
};

const fn meta(
    id: &'static str,
    name: &'static str,
    description: &'static str,
    features: Features,
    controls: &'static [ControlDef],
) -> EffectMeta {
    EffectMeta {
        id,
        name,
        category: Category::Special,
        description,
        features,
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

fn unit(v: f32) -> f32 {
    v.clamp(0.0, 0.999)
}
fn fract(v: f32) -> f32 {
    v - v.floor()
}

static DOTTED_META: EffectMeta = meta(
    "dotted-lines",
    "Dotted Lines",
    "Flowing contour lines from a bent wave field; line thickness follows tone.",
    Features::ALL,
    &[
        slider("lineDensity", "Line Density", 1.0, 30.0, 1.0, 10.0).per_px(),
        slider("dotting", "Dotting", 0.0, 100.0, 1.0, 40.0),
        dial("lineAngle", "Line Angle", 45.0),
        STRENGTH,
        SHIFT,
    ],
);
effect!(DottedLines, DOTTED_META, |img, ctx, p| {
    let ld = p.num("lineDensity") as f32;
    let dot = p.num("dotting") as f32 / 100.0;
    let (s, c) = (p.num("lineAngle") as f32).to_radians().sin_cos();
    tune::threshold(img, ctx, p, |x, y| {
        let (x, y) = (x as f32, y as f32);
        let f =
            (x * c + y * s) * ld / 256.0 + dot * 0.8 * (TAU * (-x * s + y * c) * ld / 512.0).sin();
        unit(fract(f))
    })
});

// A dither, listed with the threshold-based ones.
static NOISE_META: EffectMeta = EffectMeta {
    category: Category::Dither,
    ..meta(
        "noise",
        "Noise Dither",
        "Random noise is added before each pixel snaps to the palette; Amount sets how much.",
        Features::ALL,
        // 50 — the strength this effect always had.
        &[
            slider("amount", "Amount", 0.0, 100.0, 1.0, 50.0),
            tune::SCALE,
            toggle("colorNoise", "Color Noise", false),
        ],
    )
};
effect!(Noise, NOISE_META, |img, ctx, p| {
    let seed = ctx.seed;
    let a = p.num("amount") as f32 / 100.0;
    let color = p.flag("colorNoise");
    let turn = Turn::of(ctx, p);
    util::map_palette(img, ctx.palette, |x, y, c| {
        let (x, y) = turn.at(x, y);
        let n = |s: u64| (util::hash2(x as u32, y as u32, seed ^ s) - 0.5) * a;
        let r = n(0);
        let (g, b) = if color {
            (n(0xC0101), n(0xC0102))
        } else {
            (r, r)
        };
        [c[0] + r, c[1] + g, c[2] + b]
    })
});

static RIPPLES_META: EffectMeta = meta(
    "ripples",
    "Ripples",
    "Rings of waves spreading from the middle of the picture.",
    Features::ALL,
    &[
        slider("divisor", "Divisor", 1.0, 20.0, 1.0, 5.0).px(),
        CENTER_X,
        CENTER_Y,
        STRENGTH,
        SHIFT,
    ],
);
effect!(Ripples, RIPPLES_META, |img, ctx, p| {
    let period = 4.0 * p.num("divisor") as f32;
    let (cx, cy) = tune::centre(p, img.width(), img.height());
    tune::threshold(img, ctx, p, |x, y| {
        unit(fract(((x as f32 - cx).hypot(y as f32 - cy)) / period))
    })
});

/// Bright "cores": a greedy search on a 4×4 grid (brightness ≥ `thr`, mutual distance ≥ `min_d`).
pub fn find_peaks(img: &Image, thr: f32, min_d: f32, max_n: usize) -> Vec<(f32, f32)> {
    let small = util::downscale_box(img, 4);
    let mut cand: Vec<(f32, f32, f32)> = small
        .enumerate_pixels()
        .map(|(x, y, p)| {
            (
                util::luma(util::px_f32(p)),
                x as f32 * 4.0 + 2.0,
                y as f32 * 4.0 + 2.0,
            )
        })
        .filter(|c| c.0 >= thr)
        .collect();
    cand.sort_by(|a, b| {
        b.0.total_cmp(&a.0)
            .then(a.1.total_cmp(&b.1))
            .then(a.2.total_cmp(&b.2))
    });
    let mut peaks: Vec<(f32, f32)> = Vec::new();
    for (_, x, y) in cand {
        if peaks.len() >= max_n {
            break;
        }
        if peaks
            .iter()
            .all(|&(px, py)| (px - x).hypot(py - y) >= min_d)
        {
            peaks.push((x, y));
        }
    }
    if peaks.is_empty() {
        peaks.push((img.width() as f32 / 2.0, img.height() as f32 / 2.0));
    }
    peaks
}

static HOTSPOT_META: EffectMeta = meta(
    "hotspot-rings",
    "Hotspot Rings",
    "Rings spreading from the brightest spots found in the picture.",
    Features::ALL,
    &[
        slider("peakThreshold", "Peak Threshold", 0.0, 50.0, 1.0, 50.0),
        slider(
            "minPeakDistance",
            "Min Peak Distance",
            10.0,
            400.0,
            10.0,
            60.0,
        )
        .px(),
        slider("maxPeaks", "Max Peaks", 1.0, 50.0, 1.0, 20.0),
        slider("divisor", "Divisor", 1.0, 20.0, 1.0, 5.0).px(),
        toggle("interference", "Interference", false),
        STRENGTH,
        SHIFT,
    ],
);
effect!(HotspotRings, HOTSPOT_META, |img, ctx, p| {
    let peaks = find_peaks(
        img,
        0.5 + p.num("peakThreshold") as f32 / 100.0,
        p.num("minPeakDistance") as f32,
        p.num("maxPeaks").round() as usize,
    );
    let period = 4.0 * p.num("divisor") as f32;
    let interference = p.flag("interference");
    tune::threshold(img, ctx, p, |x, y| {
        let (x, y) = (x as f32, y as f32);
        if interference {
            let s: f32 = peaks
                .iter()
                .map(|&(px, py)| (TAU * (px - x).hypot(py - y) / period).cos())
                .sum();
            unit(0.5 + 0.5 * s / peaks.len() as f32)
        } else {
            let d = peaks
                .iter()
                .map(|&(px, py)| (px - x).hypot(py - y))
                .fold(f32::MAX, f32::min);
            unit(fract(d / period))
        }
    })
});

static MOIRE_META: EffectMeta = meta(
    "moire",
    "Moiré",
    "Two sine gratings laid over each other: moiré interference.",
    NO_LUM,
    &[
        slider("freqA", "Frequency A", 1.0, 30.0, 1.0, 8.0).per_px(),
        slider("freqB", "Frequency B", 1.0, 30.0, 1.0, 12.0).per_px(),
        dial("angle", "Angle", 45.0),
        STRENGTH,
        SHIFT,
    ],
);
effect!(Moire, MOIRE_META, |img, ctx, p| {
    let (fa, fb) = (p.num("freqA") as f32, p.num("freqB") as f32);
    let (s, c) = (p.num("angle") as f32).to_radians().sin_cos();
    tune::threshold(img, ctx, p, |x, y| {
        let (x, y) = (x as f32, y as f32);
        unit(
            0.5 + 0.25
                * ((TAU * x * fa / 256.0).sin() + (TAU * (x * c + y * s) * fb / 256.0).sin()),
        )
    })
});

static BENT_SINES_META: EffectMeta = meta(
    "bent-sines",
    "Bent Sines",
    "Two sine waves bent by the brightness of the picture.",
    NO_LUM,
    &[
        slider("waveFrequency", "Wave Frequency", 1.0, 20.0, 1.0, 5.0).per_px(),
        slider("waveThreshold", "Wave Threshold", 1.0, 30.0, 1.0, 10.0),
        INFLUENCE,
        STRENGTH,
        SHIFT,
    ],
);
effect!(BentSines, BENT_SINES_META, |img, ctx, p| {
    let (wf, wt) = (p.num("waveFrequency") as f32, p.num("waveThreshold") as f32);
    let by = (p.num(INFLUENCE.id) / 100.0) as f32;
    let l = util::luma_buf(img);
    let w = img.width();
    tune::threshold(img, ctx, p, |x, y| {
        let (xf, yf) = (x as f32, y as f32);
        let tone = l[(y * w + x) as usize] * PI * by;
        let ph = yf * wf * 0.1 + (xf * wf * 0.05).sin() * wt * 0.3 + tone;
        unit(0.5 + 0.5 * ph.sin())
    })
});

static SINE_FIELD_META: EffectMeta = meta(
    "sine-field",
    "Sine Field",
    "A threshold built from several sine waves and shifted by the picture.",
    Features::ALL,
    &[
        slider(
            "modulationFrequency",
            "Modulation Frequency",
            1.0,
            20.0,
            1.0,
            1.0,
        )
        .per_px(),
        INFLUENCE,
        STRENGTH,
        SHIFT,
    ],
);
effect!(SineField, SINE_FIELD_META, |img, ctx, p| {
    let m = p.num("modulationFrequency") as f32;
    let by = (p.num(INFLUENCE.id) / 100.0) as f32;
    let l = util::luma_buf(img);
    let w = img.width();
    tune::threshold(img, ctx, p, |x, y| {
        let (xf, yf) = (x as f32, y as f32);
        let s = (xf * m * 0.11).sin()
            + (yf * m * 0.13).sin()
            + ((xf + yf) * m * 0.07 + l[(y * w + x) as usize] * 4.0 * by).sin();
        unit(0.5 + s / 6.0)
    })
});

static VORTEX_META: EffectMeta = meta(
    "vortex",
    "Spiral Waves",
    "Spiral pattern from polar sine waves around the centre.",
    Features::ALL,
    &[
        slider("swirl", "Swirl", 1.0, 20.0, 1.0, 5.0).per_px(),
        slider("arms", "Arms", 0.0, 24.0, 1.0, 6.0),
        CENTER_X,
        CENTER_Y,
        STRENGTH,
        SHIFT,
    ],
);
effect!(Vortex, VORTEX_META, |img, ctx, p| {
    let sw = p.num("swirl") as f32;
    // A whole number: a part of an arm would leave a seam.
    let arms = p.num("arms").round() as f32;
    let (cx, cy) = tune::centre(p, img.width(), img.height());
    tune::threshold(img, ctx, p, |x, y| {
        let (dx, dy) = (x as f32 - cx, y as f32 - cy);
        unit(0.5 + 0.5 * (dy.atan2(dx) * arms + dx.hypot(dy) * sw * 0.08).sin())
    })
});

static WAVE_META: EffectMeta = meta(
    "wave",
    "Sine Lines",
    "Horizontal sine-wave line pattern.",
    Features::ALL,
    &[
        slider("frequency", "Frequency", 1.0, 20.0, 1.0, 5.0),
        slider("amplitude", "Amplitude", 0.0, 60.0, 1.0, 6.0),
        slider("wavelength", "Wavelength", 10.0, 400.0, 5.0, 80.0),
        tune::ANGLE,
        STRENGTH,
        SHIFT,
    ],
);
effect!(Wave, WAVE_META, |img, ctx, p| {
    let period = 64.0 / p.num("frequency") as f32 + 2.0;
    let k = ctx.scale;
    let (amp, len) = (p.num("amplitude") as f32, p.num("wavelength") as f32);
    let turn = Turn::of(ctx, p);
    tune::threshold(img, ctx, p, |x, y| {
        let (x, y) = turn.point(x as f32 / k, y as f32 / k);
        let yy = y + amp * (TAU * x / len).sin();
        unit(0.5 + 0.5 * (TAU * yy / period).sin())
    })
});

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn peaks_respect_threshold_distance_and_limit() {
        let mut img = Image::from_pixel(128, 128, Rgba([20, 20, 20, 255]));
        for (cx, cy) in [(20u32, 20u32), (100, 30), (60, 100)] {
            for y in cy - 5..cy + 5 {
                for x in cx - 5..cx + 5 {
                    img.put_pixel(x, y, Rgba([255, 255, 255, 255]));
                }
            }
        }
        let p = find_peaks(&img, 0.8, 30.0, 10);
        assert_eq!(p.len(), 3, "{p:?}");
        assert_eq!(find_peaks(&img, 0.8, 30.0, 2).len(), 2);
        let none = find_peaks(
            &Image::from_pixel(64, 64, Rgba([0, 0, 0, 255])),
            0.8,
            30.0,
            10,
        );
        assert_eq!(none, vec![(32.0, 32.0)]);
    }
}
