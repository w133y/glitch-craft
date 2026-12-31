use crate::{Category, Effect, EffectCtx, EffectMeta, Features, tune, util};
use gc_core::params::{slider, toggle};
use gc_core::{ControlDef, Image, ParamMap};
use gc_palette::Palette;
use image::Rgba;

/// (dx, dy, weight). dx is mirrored on the reverse serpentine rows.
pub type Tap = (i32, i32, f32);

pub trait KernelSource: Sync {
    /// Writes the weights for pixel (x, y) with luminance `lum` (0..1) into `out` (empty on input).
    fn taps(&self, x: u32, y: u32, lum: f32, out: &mut Vec<Tap>);

    /// The weights depend only on the position (not on `lum`) and are costly to compute:
    /// [`diffuse`] computes them ahead, several rows at a time in parallel.
    fn by_position(&self) -> bool {
        false
    }
}

pub struct Fixed(pub Vec<Tap>);

impl Fixed {
    pub fn from_table(t: &[(i32, i32, u32)], divisor: f32) -> Self {
        Fixed(
            t.iter()
                .map(|&(dx, dy, w)| (dx, dy, w as f32 / divisor))
                .collect(),
        )
    }
}

impl KernelSource for Fixed {
    fn taps(&self, _x: u32, _y: u32, _lum: f32, out: &mut Vec<Tap>) {
        out.extend_from_slice(&self.0);
    }
}

pub const FS_TAPS: [Tap; 4] = [
    (1, 0, 7.0 / 16.0),
    (-1, 1, 3.0 / 16.0),
    (0, 1, 5.0 / 16.0),
    (1, 1, 1.0 / 16.0),
];

/// How [`diffuse_with`] spreads the error.
#[derive(Clone, Copy, Debug)]
pub struct Spread {
    pub serpentine: bool,
    /// The share of the error passed on (below zero — with the opposite sign).
    pub strength: f32,
    /// Random noise in the choice of a colour (0 — none, 1 — the whole tone range).
    pub noise: f32,
    pub seed: u64,
    /// How many pixels a step of the kernel is.
    pub step: i32,
}

impl Spread {
    pub fn plain(serpentine: bool, strength: f32) -> Self {
        Self {
            serpentine,
            strength,
            noise: 0.0,
            seed: 0,
            step: 1,
        }
    }

    /// From the settings every error diffusion has: [`tune::NOISE`], [`tune::KERNEL_SPREAD`].
    pub(crate) fn of(ctx: &EffectCtx, p: &ParamMap, strength: f32) -> Self {
        let n = p.num(tune::KERNEL_SPREAD.id) as f32;
        Self {
            serpentine: p.flag("serpentine"),
            strength,
            noise: (p.num(tune::NOISE.id) / 100.0) as f32,
            seed: ctx.seed,
            step: if n > 1.0 {
                (n * ctx.scale).round() as i32
            } else {
                1
            },
        }
    }
}

pub fn diffuse(
    img: &Image,
    pal: &Palette,
    serpentine: bool,
    strength: f32,
    k: &dyn KernelSource,
) -> Image {
    diffuse_with(img, pal, &Spread::plain(serpentine, strength), k)
}

pub fn diffuse_with(img: &Image, pal: &Palette, o: &Spread, k: &dyn KernelSource) -> Image {
    use rayon::prelude::*;
    let (serpentine, strength, step) = (o.serpentine, o.strength, o.step.max(1));
    let (w, h) = img.dimensions();
    let (wi, hi) = (w as i32, h as i32);
    let mut buf = util::to_f32_buf(img);
    let mut out = Image::new(w, h);
    let mut taps = Vec::with_capacity(16);
    let lk = pal.lookup();
    // Weights computed ahead for a block of rows: (taps, offsets per pixel) of each row.
    const BLOCK: u32 = 32;
    let ahead = k.by_position();
    let mut block: Vec<(Vec<Tap>, Vec<u32>)> = Vec::new();
    for y in 0..h {
        if ahead && y % BLOCK == 0 {
            block = (y..(y + BLOCK).min(h))
                .into_par_iter()
                .map(|yy| {
                    let mut t = Vec::with_capacity(w as usize * 4);
                    let mut off = Vec::with_capacity(w as usize + 1);
                    off.push(0u32);
                    for x in 0..w {
                        k.taps(x, yy, 0.0, &mut t);
                        off.push(t.len() as u32);
                    }
                    (t, off)
                })
                .collect();
        }
        let rev = serpentine && y % 2 == 1;
        for i in 0..w {
            let x = if rev { w - 1 - i } else { i };
            let idx = (y * w + x) as usize;
            let old = buf[idx].map(|v| v.clamp(-1.0, 2.0));
            let ci = if o.noise == 0.0 {
                lk.index(old)
            } else {
                // Only the choice is noisy; the error is the true one, so the tone holds.
                let n = (util::hash2(x, y, o.seed ^ 0xD17E) - 0.5) * o.noise;
                lk.index(old.map(|v| v + n))
            };
            let (c, new) = (lk.color(ci), lk.color_f32(ci));
            out.put_pixel(x, y, Rgba([c.0, c.1, c.2, img.get_pixel(x, y)[3]]));
            let err = [
                (old[0] - new[0]) * strength,
                (old[1] - new[1]) * strength,
                (old[2] - new[2]) * strength,
            ];
            let taps: &[Tap] = if ahead {
                let (t, off) = &block[(y % BLOCK) as usize];
                &t[off[x as usize] as usize..off[x as usize + 1] as usize]
            } else {
                taps.clear();
                k.taps(x, y, util::luma(old).clamp(0.0, 1.0), &mut taps);
                &taps
            };
            for &(dx, dy, wt) in taps {
                let dx = if rev { -dx } else { dx };
                let (nx, ny) = (x as i32 + dx * step, y as i32 + dy * step);
                if nx >= 0 && nx < wi && ny < hi {
                    let j = (ny * wi + nx) as usize;
                    for ch in 0..3 {
                        buf[j][ch] += err[ch] * wt;
                    }
                }
            }
        }
    }
    out
}

const SERP_F: ControlDef = tune::SERPENTINE;
const SERP_T: ControlDef = toggle("serpentine", "Serpentine Scan", true);
const STRENGTH: ControlDef = tune::ERROR;
const NOISE: ControlDef = tune::NOISE;
const STEP: ControlDef = tune::KERNEL_SPREAD;

/// Classic kernel with a fixed table.
pub struct Classic {
    pub meta: EffectMeta,
    pub table: &'static [(i32, i32, u32)],
    pub divisor: f32,
    /// Strength parameter key ("" — strength 1.0) and multiplier.
    pub strength_key: &'static str,
    pub strength_scale: f32,
}

impl Effect for Classic {
    fn meta(&self) -> &EffectMeta {
        &self.meta
    }
    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let strength = if self.strength_key.is_empty() {
            1.0
        } else {
            p.num(self.strength_key) as f32 * self.strength_scale
        };
        diffuse_with(
            img,
            ctx.palette,
            &Spread::of(ctx, p, strength),
            &Fixed::from_table(self.table, self.divisor),
        )
    }
}

const fn meta(
    id: &'static str,
    name: &'static str,
    description: &'static str,
    controls: &'static [ControlDef],
) -> EffectMeta {
    EffectMeta {
        id,
        name,
        category: Category::Dither,
        description,
        features: Features::ALL,
        controls,
    }
}

pub static FLOYD_STEINBERG: Classic = Classic {
    meta: meta(
        "floyd-steinberg",
        "Floyd-Steinberg",
        "Classic 4-neighbour error diffusion (1976).",
        &[SERP_F, STRENGTH, NOISE, STEP],
    ),
    table: &[(1, 0, 7), (-1, 1, 3), (0, 1, 5), (1, 1, 1)],
    divisor: 16.0,
    strength_key: "errorStrength",
    strength_scale: 0.01,
};
pub static ATKINSON: Classic = Classic {
    meta: meta(
        "atkinson",
        "Atkinson",
        "Diffuses 6/8 of the error; crisp, high-contrast look.",
        &[
            SERP_F,
            slider("errorReduction", "Error Reduction", 0.5, 2.0, 0.1, 1.0),
            NOISE,
            STEP,
        ],
    ),
    table: &[
        (1, 0, 1),
        (2, 0, 1),
        (-1, 1, 1),
        (0, 1, 1),
        (1, 1, 1),
        (0, 2, 1),
    ],
    divisor: 8.0,
    strength_key: "errorReduction",
    strength_scale: 1.0,
};
pub static BLOCK_DIFFUSION: Classic = Classic {
    meta: meta(
        "block-diffusion",
        "Block Diffusion",
        "Spreads the error in equal shares, which builds up blocky, stepped patterns.",
        &[SERP_F, STRENGTH, NOISE, STEP],
    ),
    table: &[
        (1, 0, 1),
        (2, 0, 1),
        (-2, 1, 1),
        (-1, 1, 1),
        (0, 1, 1),
        (1, 1, 1),
        (2, 1, 1),
        (0, 2, 1),
    ],
    divisor: 8.0,
    strength_key: "errorStrength",
    strength_scale: 0.01,
};
pub static BURKES: Classic = Classic {
    meta: meta(
        "burkes",
        "Burkes",
        "Two-row simplification of Stucki.",
        &[SERP_T, STRENGTH, NOISE, STEP],
    ),
    table: &[
        (1, 0, 8),
        (2, 0, 4),
        (-2, 1, 2),
        (-1, 1, 4),
        (0, 1, 8),
        (1, 1, 4),
        (2, 1, 2),
    ],
    divisor: 32.0,
    strength_key: "errorStrength",
    strength_scale: 0.01,
};
pub static JJN: Classic = Classic {
    meta: meta(
        "jarvis-judice-ninke",
        "Jarvis-Judice-Ninke",
        "Wide 12-neighbour kernel, smooth gradients.",
        &[SERP_T, STRENGTH, NOISE, STEP],
    ),
    table: &[
        (1, 0, 7),
        (2, 0, 5),
        (-2, 1, 3),
        (-1, 1, 5),
        (0, 1, 7),
        (1, 1, 5),
        (2, 1, 3),
        (-2, 2, 1),
        (-1, 2, 3),
        (0, 2, 5),
        (1, 2, 3),
        (2, 2, 1),
    ],
    divisor: 48.0,
    strength_key: "errorStrength",
    strength_scale: 0.01,
};
pub static SIERRA: Classic = Classic {
    meta: meta(
        "sierra",
        "Sierra",
        "Three-row Sierra kernel.",
        &[SERP_T, STRENGTH, NOISE, STEP],
    ),
    table: &[
        (1, 0, 5),
        (2, 0, 3),
        (-2, 1, 2),
        (-1, 1, 4),
        (0, 1, 5),
        (1, 1, 4),
        (2, 1, 2),
        (-1, 2, 2),
        (0, 2, 3),
        (1, 2, 2),
    ],
    divisor: 32.0,
    strength_key: "errorStrength",
    strength_scale: 0.01,
};
pub static SIERRA_LITE: Classic = Classic {
    meta: meta(
        "sierra-lite",
        "Sierra Lite",
        "Minimal 3-tap Sierra kernel.",
        &[SERP_T, STRENGTH, NOISE, STEP],
    ),
    table: &[(1, 0, 2), (-1, 1, 1), (0, 1, 1)],
    divisor: 4.0,
    strength_key: "errorStrength",
    strength_scale: 0.01,
};
pub static TWO_ROW_SIERRA: Classic = Classic {
    meta: meta(
        "two-row-sierra",
        "Two-Row Sierra",
        "Two-row Sierra kernel.",
        &[SERP_T, STRENGTH, NOISE, STEP],
    ),
    table: &[
        (1, 0, 4),
        (2, 0, 3),
        (-2, 1, 1),
        (-1, 1, 2),
        (0, 1, 3),
        (1, 1, 2),
        (2, 1, 1),
    ],
    divisor: 16.0,
    strength_key: "errorStrength",
    strength_scale: 0.01,
};
pub static STUCKI: Classic = Classic {
    meta: meta(
        "stucki",
        "Stucki",
        "12-neighbour kernel, sharper than JJN.",
        &[SERP_T, STRENGTH, NOISE, STEP],
    ),
    table: &[
        (1, 0, 8),
        (2, 0, 4),
        (-2, 1, 2),
        (-1, 1, 4),
        (0, 1, 8),
        (1, 1, 4),
        (2, 1, 2),
        (-2, 2, 1),
        (-1, 2, 2),
        (0, 2, 4),
        (1, 2, 2),
        (2, 2, 1),
    ],
    divisor: 42.0,
    strength_key: "errorStrength",
    strength_scale: 0.01,
};
pub static STEVENSON_ARCE: Classic = Classic {
    meta: meta(
        "stevenson-arce",
        "Stevenson-Arce",
        "Hexagonal-grid kernel mapped to a square grid.",
        &[SERP_T, STRENGTH, NOISE, STEP],
    ),
    table: &[
        (2, 0, 32),
        (-3, 1, 12),
        (-1, 1, 26),
        (1, 1, 30),
        (3, 1, 16),
        (-2, 2, 12),
        (0, 2, 26),
        (2, 2, 12),
        (-3, 3, 5),
        (-1, 3, 12),
        (1, 3, 12),
        (3, 3, 5),
    ],
    divisor: 200.0,
    strength_key: "errorStrength",
    strength_scale: 0.01,
};

// ---------- Ostromoukhov: coefficients depend on luminance ----------
// Approximation of the Ostromoukhov (2001) table by key points over t = 2·min(l, 1−l);
// weights: right, down-left, down.
const OSTRO_KEYS: [(f32, [f32; 3]); 5] = [
    (0.0, [13.0, 0.0, 5.0]),
    (0.25, [9.0, 2.0, 5.0]),
    (0.5, [6.0, 3.0, 5.0]),
    (0.75, [5.0, 3.0, 4.0]),
    (1.0, [4.0, 3.0, 3.0]),
];

pub struct OstroSource;
pub static OSTRO_SOURCE: OstroSource = OstroSource;

impl KernelSource for OstroSource {
    fn taps(&self, _x: u32, _y: u32, lum: f32, out: &mut Vec<Tap>) {
        let t = (2.0 * lum.min(1.0 - lum)).clamp(0.0, 1.0);
        let i = OSTRO_KEYS.iter().position(|k| k.0 >= t).unwrap_or(4).max(1);
        let (t0, a) = OSTRO_KEYS[i - 1];
        let (t1, b) = OSTRO_KEYS[i];
        let f = ((t - t0) / (t1 - t0)).clamp(0.0, 1.0);
        let w: [f32; 3] = std::array::from_fn(|k| a[k] + (b[k] - a[k]) * f);
        let s = w[0] + w[1] + w[2];
        out.extend_from_slice(&[(1, 0, w[0] / s), (-1, 1, w[1] / s), (0, 1, w[2] / s)]);
    }
}

pub struct Ostromoukhov;
static OSTRO_META: EffectMeta = meta(
    "ostromoukhov",
    "Ostromoukhov",
    "The diffusion weights change with the tone (Ostromoukhov, 2001), so fewer worm-like artifacts appear.",
    &[SERP_T, STRENGTH, NOISE, STEP],
);
impl Effect for Ostromoukhov {
    fn meta(&self) -> &EffectMeta {
        &OSTRO_META
    }
    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        diffuse_with(
            img,
            ctx.palette,
            &Spread::of(ctx, p, p.num("errorStrength") as f32 * 0.01),
            &OSTRO_SOURCE,
        )
    }
}

// ---------- Gaussian ----------
pub fn gaussian_kernel(spread: f64) -> Fixed {
    let sigma = (spread as f32 * 0.5).max(0.5);
    let r = ((2.0 * sigma).ceil() as i32).clamp(1, 6);
    let g = |dx: i32, dy: i32| (-((dx * dx + dy * dy) as f32) / (2.0 * sigma * sigma)).exp();
    let mut taps = Vec::new();
    for dx in 1..=r {
        taps.push((dx, 0, g(dx, 0)));
    }
    for dy in 1..=r {
        for dx in -r..=r {
            taps.push((dx, dy, g(dx, dy)));
        }
    }
    let sum: f32 = taps.iter().map(|t| t.2).sum();
    Fixed(taps.into_iter().map(|(x, y, w)| (x, y, w / sum)).collect())
}

pub struct Gaussian;
static GAUSSIAN_META: EffectMeta = meta(
    "gaussian",
    "Gaussian Diffusion",
    "Error spread over a Gaussian-weighted neighbourhood.",
    &[
        slider(
            "distributionSpread",
            "Distribution Spread",
            1.0,
            20.0,
            1.0,
            1.0,
        ),
        STRENGTH,
        SERP_F,
        NOISE,
        STEP,
    ],
);
impl Effect for Gaussian {
    fn meta(&self) -> &EffectMeta {
        &GAUSSIAN_META
    }
    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        diffuse_with(
            img,
            ctx.palette,
            &Spread::of(ctx, p, p.num("errorStrength") as f32 * 0.01),
            &gaussian_kernel(p.num("distributionSpread")),
        )
    }
}

// ---------- Crackle: the error gets lost on noise isolines → "cracks" ----------
struct CrackSource {
    amount: f32,
    /// How far from the contour the crack reaches, in noise values.
    width: f32,
    seed: u64,
    /// Noise scale, px (24 at 1×).
    scale: f32,
}
impl KernelSource for CrackSource {
    fn by_position(&self) -> bool {
        true
    }
    fn taps(&self, x: u32, y: u32, _lum: f32, out: &mut Vec<Tap>) {
        let n = util::fbm(x as f32 / self.scale, y as f32 / self.scale, self.seed, 3);
        let k = if (n - 0.5).abs() < self.width {
            1.0 - self.amount
        } else {
            1.0
        };
        out.extend(FS_TAPS.iter().map(|&(dx, dy, w)| (dx, dy, w * k)));
    }
}

pub struct Crackle;
static CRACKLE_META: EffectMeta = meta(
    "crackle-diffusion",
    "Crackle Diffusion",
    "Floyd-Steinberg diffusion that breaks along noise contours into a web of cracks.",
    &[
        slider("cracked", "Crackle", 0.0, 100.0, 1.0, 100.0),
        slider("crackSize", "Crack Size", 4.0, 200.0, 1.0, 24.0).within(1.0, 20000.0),
        slider("crackWidth", "Crack Width", 0.0, 200.0, 1.0, 35.0),
        STRENGTH,
        SERP_F,
        NOISE,
    ],
);
impl Effect for Crackle {
    fn meta(&self) -> &EffectMeta {
        &CRACKLE_META
    }
    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        diffuse_with(
            img,
            ctx.palette,
            &Spread::of(ctx, p, p.num("errorStrength") as f32 * 0.01),
            &CrackSource {
                amount: p.num("cracked") as f32 / 100.0,
                width: (p.num("crackWidth") / 1000.0) as f32,
                seed: ctx.seed,
                scale: ctx.px(p.num("crackSize") as f32),
            },
        )
    }
}

// ---------- FractalDiffusion: FS weights modulated by fBm noise ----------
struct FractalSource {
    strength: f32,
    octaves: u32,
    seed: u64,
    /// Noise scale, px (16 at 1×).
    scale: f32,
}
impl KernelSource for FractalSource {
    fn by_position(&self) -> bool {
        true
    }
    fn taps(&self, x: u32, y: u32, _lum: f32, out: &mut Vec<Tap>) {
        if self.strength == 0.0 {
            out.extend_from_slice(&FS_TAPS);
            return;
        }
        let start = out.len();
        for (i, &(dx, dy, w)) in FS_TAPS.iter().enumerate() {
            let n = util::fbm(
                x as f32 / self.scale,
                y as f32 / self.scale,
                self.seed.wrapping_add(i as u64 * 7919),
                self.octaves,
            );
            out.push((dx, dy, w * (1.0 + self.strength * (n - 0.5) * 4.0).max(0.0)));
        }
        let sum: f32 = out[start..].iter().map(|t| t.2).sum();
        if sum > 0.0 {
            for t in &mut out[start..] {
                t.2 /= sum;
            }
        }
    }
}

pub struct FractalDiffusion;
static FRACTAL_META: EffectMeta = meta(
    "fractal-diffusion",
    "Fractal Diffusion",
    "Error diffusion whose weights follow fractal noise: cloudy, uneven grain.",
    &[
        slider("strength", "Strength", 0.0, 100.0, 1.0, 75.0),
        slider("scale", "Scale", 2.0, 100.0, 1.0, 16.0).within(1.0, 20000.0),
        slider("detail", "Detail", 1.0, 6.0, 1.0, 4.0).within(1.0, 10.0),
        STRENGTH,
        SERP_F,
        NOISE,
    ],
);
impl Effect for FractalDiffusion {
    fn meta(&self) -> &EffectMeta {
        &FRACTAL_META
    }
    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        diffuse_with(
            img,
            ctx.palette,
            &Spread::of(ctx, p, p.num("errorStrength") as f32 * 0.01),
            &FractalSource {
                strength: p.num("strength") as f32 / 100.0,
                octaves: p.num("detail").round() as u32,
                seed: ctx.seed,
                scale: ctx.px(p.num("scale") as f32),
            },
        )
    }
}

// ---------- Vortex: FS directions rotate around the centre ----------
const FORWARD: [(i32, i32); 7] = [(1, 0), (2, 0), (-2, 1), (-1, 1), (0, 1), (1, 1), (2, 1)];

struct VortexSource {
    w: f32,
    h: f32,
    centre: (f32, f32),
    twist: f32,
    freq: f32,
}
impl KernelSource for VortexSource {
    fn by_position(&self) -> bool {
        true
    }
    fn taps(&self, x: u32, y: u32, _lum: f32, out: &mut Vec<Tap>) {
        if self.twist == 0.0 {
            out.extend_from_slice(&FS_TAPS);
            return;
        }
        let (cx, cy) = (self.w / 2.0, self.h / 2.0);
        let (dx, dy) = (x as f32 - self.centre.0, y as f32 - self.centre.1);
        let r = (dx * dx + dy * dy).sqrt() / (cx * cx + cy * cy).sqrt().max(1.0);
        let th = self.twist * std::f32::consts::PI * (r * self.freq * std::f32::consts::PI).sin();
        let (s, c) = th.sin_cos();
        for &(tx, ty, w) in &FS_TAPS {
            let (vx, vy) = (tx as f32 * c - ty as f32 * s, tx as f32 * s + ty as f32 * c);
            let score = |f: &(i32, i32)| {
                (f.0 as f32 * vx + f.1 as f32 * vy) / ((f.0 * f.0 + f.1 * f.1) as f32).sqrt()
            };
            let best = FORWARD
                .iter()
                .max_by(|a, b| score(a).total_cmp(&score(b)))
                .expect("non-empty");
            out.push((best.0, best.1, w));
        }
    }
}

pub struct SpiralDiffusion;
static SPIRAL_META: EffectMeta = meta(
    "spiral-diffusion",
    "Spiral Diffusion",
    "The error flows round a spiral centred on the picture.",
    &[
        slider("twistStrength", "Twist Strength", -100.0, 100.0, 5.0, 0.0),
        slider("spiralFrequency", "Spiral Frequency", 1.0, 10.0, 1.0, 5.0),
        tune::CENTER_X,
        tune::CENTER_Y,
        STRENGTH,
        SERP_F,
        NOISE,
    ],
);
impl Effect for SpiralDiffusion {
    fn meta(&self) -> &EffectMeta {
        &SPIRAL_META
    }
    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let src = VortexSource {
            w: img.width() as f32,
            h: img.height() as f32,
            centre: tune::centre(p, img.width(), img.height()),
            twist: p.num("twistStrength") as f32 / 100.0,
            freq: p.num("spiralFrequency") as f32,
        };
        let o = Spread::of(ctx, p, p.num("errorStrength") as f32 * 0.01);
        diffuse_with(img, ctx.palette, &o, &src)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn gray(v: u8, w: u32, h: u32) -> Image {
        Image::from_pixel(w, h, Rgba([v, v, v, 255]))
    }
    fn bw() -> Palette {
        Palette::from_hex_list("BW", "T", "#000000 #ffffff")
    }
    fn white_ratio(img: &Image) -> f32 {
        img.pixels().filter(|p| p[0] == 255).count() as f32 / (img.width() * img.height()) as f32
    }

    #[test]
    fn floyd_on_mid_gray_is_half_white() {
        let out = diffuse(
            &gray(128, 64, 64),
            &bw(),
            false,
            1.0,
            &Fixed(FS_TAPS.to_vec()),
        );
        let r = white_ratio(&out);
        assert!((0.45..0.56).contains(&r), "ratio {r}");
    }

    #[test]
    fn floyd_preserves_gray_level_proportionally() {
        let out = diffuse(
            &gray(64, 64, 64),
            &bw(),
            true,
            1.0,
            &Fixed(FS_TAPS.to_vec()),
        );
        let r = white_ratio(&out);
        assert!((0.20..0.30).contains(&r), "ratio {r}");
    }

    #[test]
    fn zero_strength_equals_plain_quantization() {
        let out = diffuse(
            &gray(100, 16, 16),
            &bw(),
            false,
            0.0,
            &Fixed(FS_TAPS.to_vec()),
        );
        assert!(out.pixels().all(|p| p[0] == 0));
    }

    #[test]
    fn kernel_tables_are_normalized() {
        for c in [
            &FLOYD_STEINBERG,
            &BURKES,
            &JJN,
            &SIERRA,
            &SIERRA_LITE,
            &TWO_ROW_SIERRA,
            &STUCKI,
            &STEVENSON_ARCE,
            &BLOCK_DIFFUSION,
        ] {
            let k = Fixed::from_table(c.table, c.divisor);
            let sum: f32 = k.0.iter().map(|t| t.2).sum();
            assert!((sum - 1.0).abs() < 1e-5, "{} sums to {sum}", c.meta.id);
            assert!(
                k.0.iter().all(|t| t.1 > 0 || (t.1 == 0 && t.0 > 0)),
                "{} has a backward tap",
                c.meta.id
            );
        }
        let a = Fixed::from_table(ATKINSON.table, ATKINSON.divisor);
        assert!((a.0.iter().map(|t| t.2).sum::<f32>() - 0.75).abs() < 1e-5);
    }

    use crate::EffectSettings;
    use gc_core::params::defaults;

    fn run_id(e: &dyn Effect, img: &Image, p: &ParamMap) -> Image {
        crate::run(
            e,
            img,
            &EffectSettings {
                palette: bw(),
                ..Default::default()
            },
            p,
        )
    }

    #[test]
    fn gaussian_kernel_is_forward_and_normalized() {
        for s in [1.0, 5.0, 20.0] {
            let k = gaussian_kernel(s);
            let sum: f32 = k.0.iter().map(|t| t.2).sum();
            assert!((sum - 1.0).abs() < 1e-4);
            assert!(k.0.iter().all(|t| t.1 > 0 || (t.1 == 0 && t.0 > 0)));
            assert!(k.0.len() <= 6 + 13 * 6);
        }
    }

    #[test]
    fn vortex_without_twist_equals_floyd() {
        let img = gray(90, 40, 30);
        let v = run_id(
            &SpiralDiffusion,
            &img,
            &defaults(SpiralDiffusion.meta().controls),
        );
        let f = run_id(
            &FLOYD_STEINBERG,
            &img,
            &defaults(FLOYD_STEINBERG.meta().controls),
        );
        assert!(v == f);
        let twisted = run_id(
            &SpiralDiffusion,
            &img,
            &ParamMap::new().with("twistStrength", 80.0),
        );
        assert!(twisted != f);
    }

    #[test]
    fn noise_and_a_wider_kernel_keep_the_tone() {
        let img = gray(96, 96, 96);
        let plain = run_id(&FLOYD_STEINBERG, &img, &ParamMap::new());
        for (k, v) in [("noise", 60.0), ("kernelSpread", 3.0)] {
            let out = run_id(&FLOYD_STEINBERG, &img, &ParamMap::new().with(k, v));
            assert!(out != plain, "{k} changes the dots");
            assert!(
                (white_ratio(&out) - white_ratio(&plain)).abs() < 0.04,
                "{k}"
            );
        }
        // The error passed on with the opposite sign still draws a picture.
        run_id(
            &FLOYD_STEINBERG,
            &img,
            &ParamMap::new().with("errorStrength", -100.0),
        );
    }

    #[test]
    fn cracked_zero_equals_floyd_and_full_differs() {
        let img = gray(90, 64, 64);
        let f = run_id(&FLOYD_STEINBERG, &img, &ParamMap::new());
        assert!(run_id(&Crackle, &img, &ParamMap::new().with("cracked", 0.0)) == f);
        assert!(run_id(&Crackle, &img, &ParamMap::new().with("cracked", 100.0)) != f);
    }

    #[test]
    fn fractal_zero_equals_floyd() {
        let img = gray(90, 32, 32);
        assert!(
            run_id(
                &FractalDiffusion,
                &img,
                &ParamMap::new().with("strength", 0.0)
            ) == run_id(&FLOYD_STEINBERG, &img, &ParamMap::new())
        );
    }

    #[test]
    fn ostromoukhov_coefficients_sum_to_one() {
        let mut v = Vec::new();
        for l in [0.0, 0.1, 0.33, 0.5, 0.8, 1.0] {
            v.clear();
            OSTRO_SOURCE.taps(0, 0, l, &mut v);
            assert!((v.iter().map(|t| t.2).sum::<f32>() - 1.0).abs() < 1e-5);
        }
    }
}
