//! Line dithering (1D diffusion, modulated kernels, tape bands, wave lines) and data corruption.
use crate::diffusion::{ATKINSON, FS_TAPS, Fixed, KernelSource, STUCKI, Spread, Tap, diffuse_with};
use crate::line::{LineOpts, contrast_k, line_diffuse};
use crate::tune::{self, ERROR, INFLUENCE, KERNEL_SPREAD, NOISE, SERPENTINE, SHIFT, STRENGTH};
use crate::{Category, Effect, EffectCtx, EffectMeta, Features, util};
use gc_core::params::{dial, dropdown, slider, toggle};
use gc_core::{ControlDef, Image, ParamMap};
use std::f32::consts::TAU;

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
        category: Category::Dither,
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

const LS10: ControlDef = slider("lineScale", "Line Scale", 1.0, 10.0, 1.0, 5.0);
const LS20: ControlDef = slider("lineScale", "Line Scale", 1.0, 20.0, 1.0, 1.0);
/// Which way the lines run: along rows or down columns.
pub(crate) const DIRECTION: ControlDef = dropdown(
    "direction",
    "Direction",
    &["horizontal", "vertical"],
    "horizontal",
);

/// Lines run down the columns.
pub(crate) fn vertical(p: &ParamMap) -> bool {
    p.text("direction") == "vertical"
}

const BLEED: ControlDef = slider("bleedFraction", "Bleed", 0.0, 100.0, 1.0, 0.0).tuning();
/// A share of the usual shift of the damaged rows; below zero they go the other way.
const ROW_SHIFT: ControlDef = slider("shift", "Shift", -300.0, 300.0, 5.0, 100.0).tuning();

fn no_bias(_: u32, _: u32) -> f32 {
    0.0
}

/// A percent setting as a share.
fn share(p: &ParamMap, id: &str) -> f32 {
    (p.num(id) / 100.0) as f32
}

/// The line options every effect here reads the same way (a setting it lacks is off).
fn line_opts(ctx: &EffectCtx, p: &ParamMap) -> LineOpts {
    LineOpts {
        vertical: vertical(p),
        serpentine: p.flag(SERPENTINE.id),
        noise: share(p, NOISE.id),
        seed: ctx.seed,
        ..Default::default()
    }
}

// ---------- Stream Tear ----------
static STREAM_TEAR_META: EffectMeta = meta(
    "stream-tear",
    "Stream Tear",
    "Diffusion along rows with sudden error surges on random rows, like a broken video stream.",
    Features::ALL,
    &[
        DIRECTION,
        LS10,
        slider("tearAmount", "Tear Amount", 0.0, 100.0, 1.0, 15.0),
        slider("tearStrength", "Tear Strength", -200.0, 300.0, 5.0, 140.0).tuning(),
        BLEED,
        NOISE,
    ],
);
effect!(StreamTear, STREAM_TEAR_META, |img, ctx, p| {
    let o = LineOpts {
        contrast: contrast_k(p.num("lineScale")),
        bleed: share(p, BLEED.id),
        ..line_opts(ctx, p)
    };
    let (seed, k) = (ctx.seed, ctx.scale);
    let (amount, strength) = (share(p, "tearAmount"), share(p, "tearStrength"));
    line_diffuse(
        img,
        ctx.palette,
        &o,
        |_, a, _| {
            if util::hash2(0, (a as f32 / k) as u32, seed) < amount {
                strength
            } else {
                1.0
            }
        },
        no_bias,
    )
});

// ---------- Atkinson Scanlines ----------
struct AtkModSource {
    ms: f32,
    hb: f32,
    freq: f32,
    k: f32,
}
impl KernelSource for AtkModSource {
    fn taps(&self, _x: u32, y: u32, _lum: f32, out: &mut Vec<Tap>) {
        let s = 1.0 + 0.08 * self.ms * (y as f32 * self.freq / self.k).sin();
        for &(dx, dy, w) in ATKINSON.table {
            let w = w as f32 / ATKINSON.divisor * if dy == 0 { self.hb / 5.0 } else { 1.0 };
            out.push((dx, dy, w * s));
        }
    }
}
static SCANLINES_META: EffectMeta = meta(
    "atkinson-scanlines",
    "Atkinson Scanlines",
    "Atkinson diffusion whose strength rises and falls from one scanline to the next.",
    NO_LUM,
    &[
        slider(
            "modulationStrength",
            "Modulation Strength",
            1.0,
            10.0,
            1.0,
            5.0,
        ),
        slider("horizontalBias", "Horizontal Bias", 1.0, 10.0, 1.0, 5.0),
        slider("lineFrequency", "Line Frequency", 0.0, 300.0, 1.0, 35.0),
        ERROR,
        SERPENTINE,
        NOISE,
    ],
);
effect!(AtkinsonScanlines, SCANLINES_META, |img, ctx, p| {
    let src = AtkModSource {
        ms: p.num("modulationStrength") as f32,
        hb: p.num("horizontalBias") as f32,
        freq: share(p, "lineFrequency"),
        k: ctx.scale,
    };
    let o = Spread::of(ctx, p, share(p, ERROR.id));
    diffuse_with(img, ctx.palette, &o, &src)
});

// ---------- Tape Tracking ----------
struct VhsSource {
    glitch_rows: Vec<bool>,
}
impl KernelSource for VhsSource {
    fn taps(&self, _x: u32, y: u32, _lum: f32, out: &mut Vec<Tap>) {
        if self.glitch_rows[y as usize] {
            out.extend_from_slice(&[(1, 0, 0.66), (2, 0, 0.33)]);
        } else {
            out.extend(
                ATKINSON
                    .table
                    .iter()
                    .map(|&(dx, dy, w)| (dx, dy, w as f32 / 8.0)),
            );
        }
    }
}
static TAPE_META: EffectMeta = meta(
    "tape-tracking",
    "Tape Tracking",
    "Atkinson diffusion with tape tracking bands: shifted rows and horizontal streaks.",
    Features::ALL,
    &[
        slider("lineCount", "Line Count", 1.0, 20.0, 1.0, 1.0),
        slider("bandHeight", "Band Height", 10.0, 500.0, 5.0, 100.0).tuning(),
        ROW_SHIFT,
        NOISE,
    ],
);
effect!(TapeTracking, TAPE_META, |img, ctx, p| {
    let (w, h) = img.dimensions();
    let mut shift = vec![0i64; h as usize];
    let mut rows = vec![false; h as usize];
    let (tall, far) = (share(p, "bandHeight"), share(p, ROW_SHIFT.id));
    for i in 0..(p.num("lineCount") * 3.0).round() as u32 {
        let y0 = (util::hash2(i, 1, ctx.seed) * h as f32) as u32;
        let hgt = ctx
            .px((2.0 + (util::hash2(i, 2, ctx.seed) * 8.0).floor()) * tall)
            .round() as u32;
        let mag = ctx.px((4.0 + util::hash2(i, 3, ctx.seed) * 36.0) * far);
        let s = if util::hash2(i, 4, ctx.seed) < 0.5 {
            -mag
        } else {
            mag
        } as i64;
        for y in y0..y0.saturating_add(hgt).min(h) {
            shift[y as usize] = s;
            rows[y as usize] = true;
        }
    }
    let shifted = Image::from_fn(w, h, |x, y| {
        *img.get_pixel(
            ((x as i64 - shift[y as usize]).rem_euclid(w as i64)) as u32,
            y,
        )
    });
    let mut out = diffuse_with(
        &shifted,
        ctx.palette,
        &Spread::of(ctx, p, 1.0),
        &VhsSource { glitch_rows: rows },
    );
    for (o, s) in out.pixels_mut().zip(img.pixels()) {
        o[3] = s[3];
    }
    out
});

// ---------- Edge-Stop Lines ----------
fn contrast_aware(img: &Image, ctx: &EffectCtx, p: &ParamMap, vertical: bool) -> Image {
    let (w, h) = img.dimensions();
    let ls = p.num("lineScale") as f32;
    let k = ctx.scale;
    let (wavy, edge) = (share(p, "waviness"), p.num("edgeSensitivity") as f32);
    // Light warp: lines are shifted by a sine across the diffusion direction.
    let warped = Image::from_fn(w, h, |x, y| {
        let (along, _) = if vertical { (y, x) } else { (x, y) };
        let off = (wavy * ls * k * (along as f32 * 0.05 / k).sin()).round() as i64;
        let (sx, sy) = if vertical {
            ((x as i64 + off).clamp(0, w as i64 - 1) as u32, y)
        } else {
            (x, (y as i64 + off).clamp(0, h as i64 - 1) as u32)
        };
        let mut px = *img.get_pixel(sx, sy);
        px[3] = img.get_pixel(x, y)[3];
        px
    });
    let g = util::sobel(&util::luma_buf(&warped), w, h);
    let o = LineOpts {
        vertical,
        contrast: contrast_k(ls as f64),
        ..line_opts(ctx, p)
    };
    line_diffuse(
        &warped,
        ctx.palette,
        &o,
        |along, across, _| {
            let (x, y) = if vertical {
                (across, along)
            } else {
                (along, across)
            };
            1.0 - (g[(y * w + x) as usize] * edge * k).min(1.0)
        },
        no_bias,
    )
}
static ESL_META: EffectMeta = meta(
    "edge-stop-lines",
    "Edge-Stop Lines",
    "Line-by-line diffusion whose error stops at strong edges, so outlines stay clean.",
    Features::ALL,
    &[
        DIRECTION,
        LS20,
        slider("edgeSensitivity", "Edge Sensitivity", 0.0, 20.0, 1.0, 4.0),
        slider("waviness", "Waviness", 0.0, 200.0, 5.0, 30.0),
        SERPENTINE,
        NOISE,
    ],
);
effect!(EdgeStopLines, ESL_META, |img, ctx, p| contrast_aware(
    img,
    ctx,
    p,
    vertical(p)
));

// ---------- Data Corruption ----------
/// Corrupts the image with `ops` deterministic operations: band shift, RGB split, block repeat.
/// `k` — how many times larger the image is than at 1× (sizes of the damage grow with it);
/// `far` and `size` — shares of the usual shifts and of the usual size of the damaged parts.
pub fn corrupt(img: &Image, ops: u32, seed: u64, k: f32, far: f32, size: f32) -> Image {
    let (w, h) = img.dimensions();
    let (wi, hi) = (w as i64, h as i64);
    let mut out = img.clone();
    let r = |i: u32, j: u32| util::hash2(i, j, seed);
    let px = |v: f32| (v * size * k).round().min(1e6) as i64;
    let shift = |v: f32| (v * far * k).round().clamp(-1e6, 1e6) as i64;
    let row_of = |img: &Image, y: i64| -> Vec<image::Rgba<u8>> {
        (0..w).map(|x| *img.get_pixel(x, y as u32)).collect()
    };
    for i in 0..ops {
        let y0 = (r(i, 1) * h as f32) as i64;
        match (r(i, 0) * 3.0) as u32 {
            0 => {
                let hgt = px(2.0 + (r(i, 2) * 18.0).floor());
                let s = shift(((r(i, 3) - 0.5) * 120.0).trunc());
                for y in y0..(y0 + hgt).min(hi) {
                    let src = row_of(&out, y);
                    for x in 0..wi {
                        let p = src[(x - s).rem_euclid(wi) as usize];
                        out.put_pixel(x as u32, y as u32, p);
                    }
                }
            }
            1 => {
                let hgt = px(4.0 + (r(i, 2) * 26.0).floor());
                let d = shift(2.0 + (r(i, 3) * 10.0).floor());
                for y in y0..(y0 + hgt).min(hi) {
                    let src = row_of(&out, y);
                    for x in 0..wi {
                        let rr = src[(x + d).clamp(0, wi - 1) as usize][0];
                        let bb = src[(x - d).clamp(0, wi - 1) as usize][2];
                        let p = out.get_pixel_mut(x as u32, y as u32);
                        p[0] = rr;
                        p[2] = bb;
                    }
                }
            }
            _ => {
                let (bw, bh) = (
                    px(16.0 + (r(i, 2) * 48.0).floor()),
                    px(4.0 + (r(i, 3) * 12.0).floor()),
                );
                let bx = (r(i, 4) * w as f32) as i64;
                // The rows copied lie above the block: they are not touched here.
                for y in y0..(y0 + bh).min(hi) {
                    for x in bx..(bx + bw).min(wi) {
                        let sy = (y - bh).max(0);
                        let c = *out.get_pixel(x as u32, sy as u32);
                        out.put_pixel(x as u32, y as u32, c);
                    }
                }
            }
        }
    }
    for (o, s) in out.pixels_mut().zip(img.pixels()) {
        o[3] = s[3];
    }
    out
}
// A real glitch, not a line dither: listed under Glitch.
static CORRUPTION_META: EffectMeta = EffectMeta {
    category: Category::Glitch,
    ..meta(
        "data-corruption",
        "Data Corruption",
        "Damaged data: shifted bands, split colour channels and repeated blocks, then Floyd-Steinberg.",
        Features::ALL,
        &[
            slider("glitchIntensity", "Damage", 1.0, 20.0, 1.0, 1.0),
            slider("damageSize", "Damage Size", 10.0, 500.0, 5.0, 100.0).tuning(),
            ROW_SHIFT,
            ERROR,
            SERPENTINE,
            NOISE,
        ],
    )
};
effect!(DataCorruption, CORRUPTION_META, |img, ctx, p| {
    let broken = corrupt(
        img,
        (p.num("glitchIntensity") * 3.0).round() as u32,
        ctx.seed,
        ctx.scale,
        share(p, ROW_SHIFT.id),
        share(p, "damageSize"),
    );
    let o = Spread::of(ctx, p, share(p, ERROR.id));
    diffuse_with(&broken, ctx.palette, &o, &Fixed(FS_TAPS.to_vec()))
});

// ---------- Line Diffusion ----------
static LD_META: EffectMeta = meta(
    "line-diffusion",
    "Line Diffusion",
    "The error travels only along each line: long streaks of dots, sharper with more contrast.",
    Features::ALL,
    &[
        DIRECTION,
        LS20,
        ERROR,
        slider("smoothness", "Smoothness", 0.0, 95.0, 1.0, 0.0)
            .within(-98.0, 98.0)
            .tuning(),
        BLEED,
        SERPENTINE,
        NOISE,
    ],
);
effect!(LineDiffusion, LD_META, |img, ctx, p| {
    let o = LineOpts {
        contrast: contrast_k(p.num("lineScale")),
        ema: share(p, "smoothness"),
        bleed: share(p, BLEED.id),
        ..line_opts(ctx, p)
    };
    let carry = share(p, ERROR.id);
    line_diffuse(img, ctx.palette, &o, |_, _, _| carry, no_bias)
});

// ---------- Bayer Lines ----------
const B8: [f32; 8] = [0.0, 4.0, 2.0, 6.0, 1.0, 5.0, 3.0, 7.0];
static BAYER_LINES_META: EffectMeta = meta(
    "bayer-lines",
    "Bayer Lines",
    "Back-and-forth line diffusion over a wavy one-row Bayer threshold.",
    NO_LUM,
    &[
        slider("lineScale", "Line Scale", 1.0, 20.0, 1.0, 5.0),
        slider("waveFrequency", "Wave Frequency", 0.0, 200.0, 1.0, 15.0),
        STRENGTH,
        NOISE,
    ],
);
effect!(BayerLines, BAYER_LINES_META, |img, ctx, p| {
    let ls = p.num("lineScale") as f32;
    let k = ctx.scale;
    let (freq, strength) = (share(p, "waveFrequency"), share(p, STRENGTH.id));
    let o = LineOpts {
        serpentine: true,
        ..line_opts(ctx, p)
    };
    line_diffuse(
        img,
        ctx.palette,
        &o,
        |_, _, _| 1.0,
        |x, y| {
            let i = (x as i64 + ((y as f32 * freq / k).sin() * ls * k).round() as i64).rem_euclid(8)
                as usize;
            ((B8[i] + 0.5) / 8.0 - 0.5) * (0.3 + 0.03 * ls) * strength
        },
    )
});

// ---------- Soft Lines ----------
static SOFT_LINES_META: EffectMeta = meta(
    "soft-lines",
    "Soft Lines",
    "Line diffusion with a smoothed, weakened error: soft streaks.",
    Features::ALL,
    &[
        DIRECTION,
        LS10,
        slider("smoothness", "Smoothness", 1.0, 10.0, 1.0, 5.0),
        SERPENTINE,
        NOISE,
    ],
);
effect!(SoftLines, SOFT_LINES_META, |img, ctx, p| {
    let sm = p.num("smoothness") as f32;
    let o = LineOpts {
        contrast: contrast_k(p.num("lineScale")),
        ema: sm / 11.0,
        ..line_opts(ctx, p)
    };
    line_diffuse(img, ctx.palette, &o, |_, _, _| 1.0 - sm * 0.03, no_bias)
});

// ---------- Stucki Streaks ----------
pub fn stucki_lines_kernel(emphasis: f32) -> Fixed {
    let emphasis = if emphasis.abs() < 0.05 {
        0.05
    } else {
        emphasis
    };
    let raw: Vec<Tap> = STUCKI
        .table
        .iter()
        .map(|&(dx, dy, w)| {
            let k = if dy == 0 {
                (emphasis / 5.0).powi(2)
            } else {
                5.0 / emphasis
            };
            (dx, dy, w as f32 * k)
        })
        .collect();
    let sum: f32 = raw.iter().map(|t| t.2).sum();
    // Below zero the weights of two signs can cancel out.
    let sum = if sum.abs() < 0.05 { 0.05 } else { sum };
    Fixed(raw.into_iter().map(|(x, y, w)| (x, y, w / sum)).collect())
}
static STUCKI_STREAKS_META: EffectMeta = meta(
    "stucki-streaks",
    "Stucki Streaks",
    "The Stucki kernel leaned towards horizontal diffusion: streaky lines.",
    Features::ALL,
    &[
        slider("lineEmphasis", "Line Emphasis", 1.0, 10.0, 1.0, 5.0),
        ERROR,
        SERPENTINE,
        NOISE,
        KERNEL_SPREAD,
    ],
);
effect!(StuckiStreaks, STUCKI_STREAKS_META, |img, ctx, p| {
    diffuse_with(
        img,
        ctx.palette,
        &Spread::of(ctx, p, share(p, ERROR.id)),
        &stucki_lines_kernel(p.num("lineEmphasis") as f32),
    )
});

// ---------- Bleed Lines ----------
const UM_CONTROLS: &[ControlDef] = &[
    DIRECTION,
    LS20,
    toggle("smoothingFactor", "Full Bleed", false),
    BLEED,
    SERPENTINE,
    NOISE,
];
fn uniform_mod(img: &Image, ctx: &EffectCtx, p: &ParamMap, vertical: bool) -> Image {
    let bleed = if p.flag("smoothingFactor") {
        1.0
    } else {
        p.num("bleedFraction") as f32 / 100.0
    };
    let o = LineOpts {
        vertical,
        contrast: contrast_k(p.num("lineScale")),
        ema: 0.5,
        bleed: bleed.min(1.0) * 0.5,
        ..line_opts(ctx, p)
    };
    line_diffuse(img, ctx.palette, &o, |_, _, _| 1.0, no_bias)
}
static BL_META: EffectMeta = meta(
    "bleed-lines",
    "Bleed Lines",
    "Line diffusion with a smoothed error that bleeds into the neighbouring lines.",
    Features::ALL,
    UM_CONTROLS,
);
effect!(BleedLines, BL_META, |img, ctx, p| uniform_mod(
    img,
    ctx,
    p,
    vertical(p)
));

// ---------- Wave Bands ----------
const WM_CONTROLS: &[ControlDef] = &[
    DIRECTION,
    slider("frequency", "Frequency", 1.0, 30.0, 1.0, 5.0),
    slider("amplitude", "Amplitude", 0.0, 100.0, 1.0, 50.0),
    dial("phase", "Phase", 0.0),
    SERPENTINE,
    NOISE,
];
fn wave_mod(img: &Image, ctx: &EffectCtx, p: &ParamMap, vertical: bool) -> Image {
    let len = if vertical { img.height() } else { img.width() } as f32;
    let (f, a) = (p.num("frequency") as f32, p.num("amplitude") as f32 / 100.0);
    let phase = (p.num("phase") as f32).to_radians();
    let o = LineOpts {
        vertical,
        ..line_opts(ctx, p)
    };
    line_diffuse(
        img,
        ctx.palette,
        &o,
        |along, _, _| 1.0 - a * (0.5 + 0.5 * (TAU * f * along as f32 / len + phase).sin()),
        no_bias,
    )
}
static WB_META: EffectMeta = meta(
    "wave-bands",
    "Wave Bands",
    "How much error each line carries rises and falls in a sine wave, leaving rhythmic bands across the lines.",
    Features::ALL,
    WM_CONTROLS,
);
effect!(WaveBands, WB_META, |img, ctx, p| wave_mod(
    img,
    ctx,
    p,
    vertical(p)
));

// ---------- FmLines / FmLines Alt ----------
/// Phase with frequency modulated by luminance (`by` — how much): accumulates down each column.
fn fm_phase(l: &[f32], w: u32, h: u32, f: f32, by: f32) -> Vec<f32> {
    let mut ph = vec![0f32; l.len()];
    for x in 0..w as usize {
        let mut acc = 0.0;
        for y in 0..h as usize {
            acc += f * (0.3 + l[y * w as usize + x] * by);
            ph[y * w as usize + x] = acc;
        }
    }
    ph
}
static FM_META: EffectMeta = meta(
    "fm-lines",
    "FM Lines",
    "Wave lines whose frequency follows brightness: light areas pack the waves tighter.",
    Features::ALL,
    &[
        slider("waveDensity", "Wave Density", 1.0, 20.0, 1.0, 1.0),
        INFLUENCE,
        STRENGTH,
        SHIFT,
    ],
);
effect!(FmLines, FM_META, |img, ctx, p| {
    let (w, h) = img.dimensions();
    let ph = fm_phase(
        &util::luma_buf(img),
        w,
        h,
        (0.6 + 0.25 * p.num("waveDensity") as f32) / ctx.scale,
        share(p, INFLUENCE.id),
    );
    tune::threshold(img, ctx, p, |x, y| {
        (0.5 + 0.5 * ph[(y * w + x) as usize].sin()).min(0.999)
    })
});
static FM_AM_META: EffectMeta = meta(
    "fm-am-lines",
    "FM/AM Lines",
    "A mix of frequency-modulated waves and waves whose height follows the edges.",
    Features::ALL,
    &[
        slider("modulationBlend", "Modulation Blend", 1.0, 20.0, 1.0, 1.0),
        slider("waveFrequency", "Wave Frequency", 5.0, 300.0, 1.0, 85.0),
        INFLUENCE,
        STRENGTH,
        SHIFT,
    ],
);
effect!(FmAmLines, FM_AM_META, |img, ctx, p| {
    let (w, h) = img.dimensions();
    let b = p.num("modulationBlend") as f32 / 20.0;
    let l = util::luma_buf(img);
    let g = util::sobel(&l, w, h);
    let k = ctx.scale;
    let f = share(p, "waveFrequency");
    let ph = fm_phase(&l, w, h, f / k, share(p, INFLUENCE.id));
    tune::threshold(img, ctx, p, |x, y| {
        let i = (y * w + x) as usize;
        let phase = ph[i] * (1.0 - b) + f * y as f32 / k * b;
        let amp = 1.0 - b + b * (0.4 + g[i] * 3.0 * k).min(1.0);
        (0.5 + 0.5 * amp * phase.sin()).clamp(0.0, 0.999)
    })
});

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn stucki_lines_kernel_normalized_and_biased() {
        for e in [1.0, 5.0, 10.0] {
            let k = stucki_lines_kernel(e);
            assert!((k.0.iter().map(|t| t.2).sum::<f32>() - 1.0).abs() < 1e-5);
        }
        let horiz = |k: &Fixed| k.0.iter().filter(|t| t.1 == 0).map(|t| t.2).sum::<f32>();
        assert!(horiz(&stucki_lines_kernel(10.0)) > horiz(&stucki_lines_kernel(1.0)));
    }

    #[test]
    fn corrupt_is_deterministic_and_changes_image() {
        let img = Image::from_fn(64, 64, |x, y| {
            Rgba([(x * 4) as u8, (y * 4) as u8, 128, 255])
        });
        let run = |ops, far, size| corrupt(&img, ops, 1, 1.0, far, size);
        assert!(run(9, 1.0, 1.0) == run(9, 1.0, 1.0));
        assert!(run(9, 1.0, 1.0) != img);
        assert!(run(0, 1.0, 1.0) == img);
        assert!(run(9, -1.0, 1.0) != run(9, 1.0, 1.0));
        assert!(run(9, 1.0, 0.0) == img, "no size, no damage");
    }
}
