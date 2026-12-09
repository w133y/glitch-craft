//! Special: threshold fields — waves, radial rings, spirals, moiré, noise.
use crate::ordered::threshold;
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
    ],
);
effect!(DottedLines, DOTTED_META, |img, ctx, p| {
    let ld = p.num("lineDensity") as f32;
    let dot = p.num("dotting") as f32 / 100.0;
    let (s, c) = (p.num("lineAngle") as f32).to_radians().sin_cos();
    threshold(img, ctx, |x, y| {
        let (x, y) = (x as f32, y as f32);
        let f =
            (x * c + y * s) * ld / 256.0 + dot * 0.8 * (TAU * (-x * s + y * c) * ld / 512.0).sin();
        unit(fract(f))
    })
});

static NOISE_META: EffectMeta = meta(
    "noise",
    "Noise",
    "Pure random-noise stochastic dithering.",
    Features::ALL,
    &[],
);
effect!(Noise, NOISE_META, |img, ctx, _p| {
    let seed = ctx.seed;
    util::map_palette(img, ctx.palette, |x, y, c| {
        let n = (util::hash2(x, y, seed) - 0.5) * 0.5;
        [c[0] + n, c[1] + n, c[2] + n]
    })
});

static BURST_META: EffectMeta = meta(
    "radial-burst",
    "Radial Burst",
    "Concentric circular waves from the image centre.",
    Features::ALL,
    &[slider("divisor", "Divisor", 1.0, 20.0, 1.0, 5.0).px()],
);
effect!(RadialBurst, BURST_META, |img, ctx, p| {
    let period = 4.0 * p.num("divisor") as f32;
    let (cx, cy) = (img.width() as f32 / 2.0, img.height() as f32 / 2.0);
    threshold(img, ctx, |x, y| {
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

static PEAKS_META: EffectMeta = meta(
    "radial-peaks",
    "Radial Peaks",
    "Concentric rings emanating from detected bright cores.",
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
    ],
);
effect!(RadialPeaks, PEAKS_META, |img, ctx, p| {
    let peaks = find_peaks(
        img,
        0.5 + p.num("peakThreshold") as f32 / 100.0,
        p.num("minPeakDistance") as f32,
        p.num("maxPeaks") as usize,
    );
    let period = 4.0 * p.num("divisor") as f32;
    let interference = p.flag("interference");
    threshold(img, ctx, |x, y| {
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

static SINE_DISTORT_META: EffectMeta = meta(
    "sine-distort",
    "Sine Distort",
    "Two superposed sine gratings: moiré interference.",
    NO_LUM,
    &[
        slider("freqA", "Frequency A", 1.0, 30.0, 1.0, 8.0).per_px(),
        slider("freqB", "Frequency B", 1.0, 30.0, 1.0, 12.0).per_px(),
        dial("angle", "Angle", 45.0),
    ],
);
effect!(SineDistort, SINE_DISTORT_META, |img, ctx, p| {
    let (fa, fb) = (p.num("freqA") as f32, p.num("freqB") as f32);
    let (s, c) = (p.num("angle") as f32).to_radians().sin_cos();
    threshold(img, ctx, |x, y| {
        let (x, y) = (x as f32, y as f32);
        unit(
            0.5 + 0.25
                * ((TAU * x * fa / 256.0).sin() + (TAU * (x * c + y * s) * fb / 256.0).sin()),
        )
    })
});

static SWM_META: EffectMeta = meta(
    "sine-wave-modulation",
    "Sine Wave Modulation",
    "Dual sine modulation bent by image brightness.",
    NO_LUM,
    &[
        slider("waveFrequency", "Wave Frequency", 1.0, 20.0, 1.0, 5.0).per_px(),
        slider("waveThreshold", "Wave Threshold", 1.0, 30.0, 1.0, 10.0),
    ],
);
effect!(SineWaveModulation, SWM_META, |img, ctx, p| {
    let (wf, wt) = (p.num("waveFrequency") as f32, p.num("waveThreshold") as f32);
    let l = util::luma_buf(img);
    let w = img.width();
    threshold(img, ctx, |x, y| {
        let (xf, yf) = (x as f32, y as f32);
        let ph = yf * wf * 0.1 + (xf * wf * 0.05).sin() * wt * 0.3 + l[(y * w + x) as usize] * PI;
        unit(0.5 + 0.5 * ph.sin())
    })
});

static THRESHOLDER_META: EffectMeta = meta(
    "thresholder",
    "Thresholder",
    "Multi-sine threshold field shifted by image content.",
    Features::ALL,
    &[slider(
        "modulationFrequency",
        "Modulation Frequency",
        1.0,
        20.0,
        1.0,
        1.0,
    )
    .per_px()],
);
effect!(Thresholder, THRESHOLDER_META, |img, ctx, p| {
    let m = p.num("modulationFrequency") as f32;
    let l = util::luma_buf(img);
    let w = img.width();
    threshold(img, ctx, |x, y| {
        let (xf, yf) = (x as f32, y as f32);
        let s = (xf * m * 0.11).sin()
            + (yf * m * 0.13).sin()
            + ((xf + yf) * m * 0.07 + l[(y * w + x) as usize] * 4.0).sin();
        unit(0.5 + s / 6.0)
    })
});

static VORTEX_META: EffectMeta = meta(
    "vortex",
    "Vortex",
    "Spiral pattern from polar sine waves around the centre.",
    Features::ALL,
    &[slider("swirl", "Swirl", 1.0, 20.0, 1.0, 5.0).per_px()],
);
effect!(Vortex, VORTEX_META, |img, ctx, p| {
    let sw = p.num("swirl") as f32;
    let (cx, cy) = (img.width() as f32 / 2.0, img.height() as f32 / 2.0);
    threshold(img, ctx, |x, y| {
        let (dx, dy) = (x as f32 - cx, y as f32 - cy);
        unit(0.5 + 0.5 * (dy.atan2(dx) * 6.0 + dx.hypot(dy) * sw * 0.08).sin())
    })
});

static WAVE_META: EffectMeta = meta(
    "wave",
    "Wave",
    "Horizontal sine-wave line pattern.",
    Features::ALL,
    &[slider("frequency", "Frequency", 1.0, 20.0, 1.0, 5.0)],
);
effect!(Wave, WAVE_META, |img, ctx, p| {
    let period = 64.0 / p.num("frequency") as f32 + 2.0;
    let k = ctx.scale;
    threshold(img, ctx, |x, y| {
        let (x, y) = (x as f32 / k, y as f32 / k);
        let yy = y + 6.0 * (TAU * x / 80.0).sin();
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
