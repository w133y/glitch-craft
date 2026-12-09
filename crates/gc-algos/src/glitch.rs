//! Glitch effects: 1D diffusion, modulated kernels, VHS bands, digital corruption, wave fields.
use crate::diffusion::{ATKINSON, FS_TAPS, Fixed, KernelSource, STUCKI, Tap, diffuse};
use crate::line::{LineOpts, contrast_k, line_diffuse};
use crate::ordered::threshold;
use crate::{Category, Effect, EffectCtx, EffectMeta, Features, util};
use gc_core::params::{slider, toggle};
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
        category: Category::Glitch,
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

fn no_bias(_: u32, _: u32) -> f32 {
    0.0
}

/// Simple 1D: contrast with lineScale, full error carry.
fn plain_line(img: &Image, ctx: &EffectCtx, p: &ParamMap, vertical: bool) -> Image {
    let o = LineOpts {
        vertical,
        contrast: contrast_k(p.num("lineScale")),
        ..Default::default()
    };
    line_diffuse(img, ctx.palette, &o, |_, _, _| 1.0, no_bias)
}

// ---------- Artifact Modulation (Glitch) ----------
static AMG_META: EffectMeta = meta(
    "artifact-modulation-glitch",
    "Artifact Modulation (Glitch)",
    "Horizontal-only diffusion with error surges on random rows: VHS streaming artifacts.",
    Features::ALL,
    &[LS10],
);
effect!(ArtifactModulationGlitch, AMG_META, |img, ctx, p| {
    let o = LineOpts {
        contrast: contrast_k(p.num("lineScale")),
        ..Default::default()
    };
    let (seed, k) = (ctx.seed, ctx.scale);
    line_diffuse(
        img,
        ctx.palette,
        &o,
        |_, a, _| {
            if util::hash2(0, (a as f32 / k) as u32, seed) < 0.15 {
                1.4
            } else {
                1.0
            }
        },
        no_bias,
    )
});

// ---------- Atkinson Line Modulation ----------
struct AtkModSource {
    ms: f32,
    hb: f32,
    k: f32,
}
impl KernelSource for AtkModSource {
    fn taps(&self, _x: u32, y: u32, _lum: f32, out: &mut Vec<Tap>) {
        let s = 1.0 + 0.08 * self.ms * (y as f32 * 0.35 / self.k).sin();
        for &(dx, dy, w) in ATKINSON.table {
            let w = w as f32 / ATKINSON.divisor * if dy == 0 { self.hb / 5.0 } else { 1.0 };
            out.push((dx, dy, w * s));
        }
    }
}
static ALM_META: EffectMeta = meta(
    "atkinson-line-modulation",
    "Atkinson Line Modulation",
    "Atkinson diffusion with sine-modulated strength per scanline.",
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
    ],
);
effect!(AtkinsonLineModulation, ALM_META, |img, ctx, p| {
    let src = AtkModSource {
        ms: p.num("modulationStrength") as f32,
        hb: p.num("horizontalBias") as f32,
        k: ctx.scale,
    };
    diffuse(img, ctx.palette, false, 1.0, &src)
});

// ---------- Atkinson-VHS ----------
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
static VHS_META: EffectMeta = meta(
    "atkinson-vhs",
    "Atkinson-VHS",
    "Atkinson diffusion with VHS tracking bands: shifted rows and horizontal streaks.",
    Features::ALL,
    &[slider("lineCount", "Line Count", 1.0, 20.0, 1.0, 1.0)],
);
effect!(AtkinsonVhs, VHS_META, |img, ctx, p| {
    let (w, h) = img.dimensions();
    let mut shift = vec![0i64; h as usize];
    let mut rows = vec![false; h as usize];
    for i in 0..(p.num("lineCount") as u32 * 3) {
        let y0 = (util::hash2(i, 1, ctx.seed) * h as f32) as u32;
        let hgt = ctx
            .px(2.0 + (util::hash2(i, 2, ctx.seed) * 8.0).floor())
            .round() as u32;
        let mag = ctx.px(4.0 + util::hash2(i, 3, ctx.seed) * 36.0);
        let s = if util::hash2(i, 4, ctx.seed) < 0.5 {
            -mag
        } else {
            mag
        } as i64;
        for y in y0..(y0 + hgt).min(h) {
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
    let mut out = diffuse(
        &shifted,
        ctx.palette,
        false,
        1.0,
        &VhsSource { glitch_rows: rows },
    );
    for (o, s) in out.pixels_mut().zip(img.pixels()) {
        o[3] = s[3];
    }
    out
});

// ---------- Contrast Aware X / Y ----------
fn contrast_aware(img: &Image, ctx: &EffectCtx, p: &ParamMap, vertical: bool) -> Image {
    let (w, h) = img.dimensions();
    let ls = p.num("lineScale") as f32;
    let k = ctx.scale;
    // Light warp: lines are shifted by a sine across the diffusion direction.
    let warped = Image::from_fn(w, h, |x, y| {
        let (along, _) = if vertical { (y, x) } else { (x, y) };
        let off = (0.3 * ls * k * (along as f32 * 0.05 / k).sin()).round() as i64;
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
        ..Default::default()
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
            1.0 - (g[(y * w + x) as usize] * 4.0 * k).min(1.0)
        },
        no_bias,
    )
}
static CAX_META: EffectMeta = meta(
    "contrast-aware-x",
    "Contrast Aware X",
    "Vertical 1D diffusion that resets error at edges.",
    Features::ALL,
    &[LS20],
);
effect!(ContrastAwareX, CAX_META, |img, ctx, p| contrast_aware(
    img, ctx, p, true
));
static CAY_META: EffectMeta = meta(
    "contrast-aware-y",
    "Contrast Aware Y",
    "Horizontal 1D diffusion that resets error at edges.",
    Features::ALL,
    &[LS20],
);
effect!(ContrastAwareY, CAY_META, |img, ctx, p| contrast_aware(
    img, ctx, p, false
));

// ---------- Glitch (digital corruption) ----------
/// Corrupts the image with `ops` deterministic operations: band shift, RGB split, block repeat.
/// `k` — how many times larger the image is than at 1× (sizes of the damage grow with it).
pub fn corrupt(img: &Image, ops: u32, seed: u64, k: f32) -> Image {
    let (w, h) = img.dimensions();
    let (wi, hi) = (w as i64, h as i64);
    let mut out = img.clone();
    let r = |i: u32, j: u32| util::hash2(i, j, seed);
    let px = |v: f32| (v * k).round() as i64;
    for i in 0..ops {
        let y0 = (r(i, 1) * h as f32) as i64;
        match (r(i, 0) * 3.0) as u32 {
            0 => {
                let hgt = px(2.0 + (r(i, 2) * 18.0).floor());
                let s = px(((r(i, 3) - 0.5) * 120.0).trunc());
                let src = out.clone();
                for y in y0..(y0 + hgt).min(hi) {
                    for x in 0..wi {
                        let p = *src.get_pixel((x - s).rem_euclid(wi) as u32, y as u32);
                        out.put_pixel(x as u32, y as u32, p);
                    }
                }
            }
            1 => {
                let hgt = px(4.0 + (r(i, 2) * 26.0).floor());
                let d = px(2.0 + (r(i, 3) * 10.0).floor());
                let src = out.clone();
                for y in y0..(y0 + hgt).min(hi) {
                    for x in 0..wi {
                        let rr = src.get_pixel((x + d).clamp(0, wi - 1) as u32, y as u32)[0];
                        let bb = src.get_pixel((x - d).clamp(0, wi - 1) as u32, y as u32)[2];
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
                let src = out.clone();
                for y in y0..(y0 + bh).min(hi) {
                    for x in bx..(bx + bw).min(wi) {
                        let sy = (y - bh).max(0);
                        out.put_pixel(x as u32, y as u32, *src.get_pixel(x as u32, sy as u32));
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
static GLITCH_META: EffectMeta = meta(
    "glitch",
    "Glitch",
    "Digital corruption (band shifts, RGB splits, repeated blocks) followed by Floyd-Steinberg.",
    Features::ALL,
    &[slider(
        "glitchIntensity",
        "Glitch Intensity",
        1.0,
        20.0,
        1.0,
        1.0,
    )],
);
effect!(Glitch, GLITCH_META, |img, ctx, p| {
    let broken = corrupt(
        img,
        p.num("glitchIntensity") as u32 * 3,
        ctx.seed,
        ctx.scale,
    );
    diffuse(&broken, ctx.palette, false, 1.0, &Fixed(FS_TAPS.to_vec()))
});

// ---------- Modulated Diffuse X / Y ----------
static MDX_META: EffectMeta = meta(
    "modulated-diffuse-x",
    "Modulated Diffuse X",
    "Vertical 1D error diffusion with contrast.",
    Features::ALL,
    &[LS20],
);
effect!(ModulatedDiffuseX, MDX_META, |img, ctx, p| plain_line(
    img, ctx, p, true
));
static MDY_META: EffectMeta = meta(
    "modulated-diffuse-y",
    "Modulated Diffuse Y",
    "Horizontal 1D error diffusion with contrast.",
    Features::ALL,
    &[LS20],
);
effect!(ModulatedDiffuseY, MDY_META, |img, ctx, p| plain_line(
    img, ctx, p, false
));

// ---------- Ordered Modulation ----------
const B8: [f32; 8] = [0.0, 4.0, 2.0, 6.0, 1.0, 5.0, 3.0, 7.0];
static OM_META: EffectMeta = meta(
    "ordered-modulation",
    "Ordered Modulation",
    "Serpentine 1D diffusion with a wavy 1D Bayer threshold.",
    NO_LUM,
    &[slider("lineScale", "Line Scale", 1.0, 20.0, 1.0, 5.0)],
);
effect!(OrderedModulation, OM_META, |img, ctx, p| {
    let ls = p.num("lineScale") as f32;
    let k = ctx.scale;
    let o = LineOpts {
        serpentine: true,
        ..Default::default()
    };
    line_diffuse(
        img,
        ctx.palette,
        &o,
        |_, _, _| 1.0,
        |x, y| {
            let i = (x as i64 + ((y as f32 * 0.15 / k).sin() * ls * k).round() as i64).rem_euclid(8)
                as usize;
            ((B8[i] + 0.5) / 8.0 - 0.5) * (0.3 + 0.03 * ls)
        },
    )
});

// ---------- Smooth Diffuse ----------
static SD_META: EffectMeta = meta(
    "smooth-diffuse",
    "Smooth Diffuse",
    "Horizontal 1D diffusion with smoothed, attenuated error.",
    Features::ALL,
    &[
        LS10,
        slider("smoothness", "Smoothness", 1.0, 10.0, 1.0, 5.0),
    ],
);
effect!(SmoothDiffuse, SD_META, |img, ctx, p| {
    let sm = p.num("smoothness") as f32;
    let o = LineOpts {
        contrast: contrast_k(p.num("lineScale")),
        ema: sm / 11.0,
        ..Default::default()
    };
    line_diffuse(img, ctx.palette, &o, |_, _, _| 1.0 - sm * 0.03, no_bias)
});

// ---------- Stucki Diffusion Lines ----------
pub fn stucki_lines_kernel(emphasis: f32) -> Fixed {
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
    Fixed(raw.into_iter().map(|(x, y, w)| (x, y, w / sum)).collect())
}
static SDL_META: EffectMeta = meta(
    "stucki-diffusion-lines",
    "Stucki Diffusion Lines",
    "Stucki kernel re-weighted toward horizontal diffusion: streaky lines.",
    Features::ALL,
    &[slider("lineEmphasis", "Line Emphasis", 1.0, 10.0, 1.0, 5.0)],
);
effect!(StuckiDiffusionLines, SDL_META, |img, ctx, p| {
    diffuse(
        img,
        ctx.palette,
        false,
        1.0,
        &stucki_lines_kernel(p.num("lineEmphasis") as f32),
    )
});

// ---------- Uniform Modulation X / Y ----------
const UM_CONTROLS: &[ControlDef] = &[
    LS20,
    toggle("smoothingFactor", "Smoothing Factor", false),
    slider("bleedFraction", "Bleed Fraction", 0.0, 100.0, 1.0, 0.0),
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
        ..Default::default()
    };
    line_diffuse(img, ctx.palette, &o, |_, _, _| 1.0, no_bias)
}
static UMX_META: EffectMeta = meta(
    "uniform-modulation-x",
    "Uniform Modulation X",
    "Vertical 1D diffusion with EMA smoothing and horizontal bleed.",
    Features::ALL,
    UM_CONTROLS,
);
effect!(UniformModulationX, UMX_META, |img, ctx, p| uniform_mod(
    img, ctx, p, true
));
static UMY_META: EffectMeta = meta(
    "uniform-modulation-y",
    "Uniform Modulation Y",
    "Horizontal 1D diffusion with EMA smoothing and vertical bleed.",
    Features::ALL,
    UM_CONTROLS,
);
effect!(UniformModulationY, UMY_META, |img, ctx, p| uniform_mod(
    img, ctx, p, false
));

// ---------- Wave Modulation X / Y ----------
const WM_CONTROLS: &[ControlDef] = &[
    slider("frequency", "Frequency", 1.0, 30.0, 1.0, 5.0),
    slider("amplitude", "Amplitude", 0.0, 100.0, 1.0, 50.0),
];
fn wave_mod(img: &Image, ctx: &EffectCtx, p: &ParamMap, vertical: bool) -> Image {
    let len = if vertical { img.height() } else { img.width() } as f32;
    let (f, a) = (p.num("frequency") as f32, p.num("amplitude") as f32 / 100.0);
    let o = LineOpts {
        vertical,
        ..Default::default()
    };
    line_diffuse(
        img,
        ctx.palette,
        &o,
        |along, _, _| 1.0 - a * (0.5 + 0.5 * (TAU * f * along as f32 / len).sin()),
        no_bias,
    )
}
static WMX_META: EffectMeta = meta(
    "wave-modulation-x",
    "Wave Modulation X",
    "Vertical error carry with sinusoidal weight: horizontal rhythmic bands.",
    Features::ALL,
    WM_CONTROLS,
);
effect!(WaveModulationX, WMX_META, |img, ctx, p| wave_mod(
    img, ctx, p, true
));
static WMY_META: EffectMeta = meta(
    "wave-modulation-y",
    "Wave Modulation Y",
    "Horizontal error carry with sinusoidal weight: vertical rhythmic bands.",
    Features::ALL,
    WM_CONTROLS,
);
effect!(WaveModulationY, WMY_META, |img, ctx, p| wave_mod(
    img, ctx, p, false
));

// ---------- Waveform / Waveform Alt ----------
/// Phase with frequency modulated by luminance: accumulates down each column.
fn fm_phase(l: &[f32], w: u32, h: u32, f: f32) -> Vec<f32> {
    let mut ph = vec![0f32; l.len()];
    for x in 0..w as usize {
        let mut acc = 0.0;
        for y in 0..h as usize {
            acc += f * (0.3 + l[y * w as usize + x]);
            ph[y * w as usize + x] = acc;
        }
    }
    ph
}
static WF_META: EffectMeta = meta(
    "waveform",
    "Waveform",
    "Frequency-modulated wave lines: brighter areas pack waves tighter.",
    Features::ALL,
    &[slider("waveDensity", "Wave Density", 1.0, 20.0, 1.0, 1.0)],
);
effect!(Waveform, WF_META, |img, ctx, p| {
    let (w, h) = img.dimensions();
    let ph = fm_phase(
        &util::luma_buf(img),
        w,
        h,
        (0.6 + 0.25 * p.num("waveDensity") as f32) / ctx.scale,
    );
    threshold(img, ctx, |x, y| {
        (0.5 + 0.5 * ph[(y * w + x) as usize].sin()).min(0.999)
    })
});
static WFA_META: EffectMeta = meta(
    "waveform-alt",
    "Waveform Alt",
    "Blend of frequency-modulated and gradient amplitude-modulated waves.",
    Features::ALL,
    &[slider(
        "modulationBlend",
        "Modulation Blend",
        1.0,
        20.0,
        1.0,
        1.0,
    )],
);
effect!(WaveformAlt, WFA_META, |img, ctx, p| {
    let (w, h) = img.dimensions();
    let b = p.num("modulationBlend") as f32 / 20.0;
    let l = util::luma_buf(img);
    let g = util::sobel(&l, w, h);
    let k = ctx.scale;
    let ph = fm_phase(&l, w, h, 0.85 / k);
    threshold(img, ctx, |x, y| {
        let i = (y * w + x) as usize;
        let phase = ph[i] * (1.0 - b) + 0.85 * y as f32 / k * b;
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
        assert!(corrupt(&img, 9, 1, 1.0) == corrupt(&img, 9, 1, 1.0));
        assert!(corrupt(&img, 9, 1, 1.0) != img);
        assert!(corrupt(&img, 0, 1, 1.0) == img);
    }
}
