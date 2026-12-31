use crate::tune::{self, Turn, cell_of};
use crate::{Category, Effect, EffectCtx, EffectMeta, Features, util};
use gc_core::params::{dropdown, slider};
use gc_core::{ControlDef, Image, ParamMap};
use gc_palette::{Palette, Rgb};
use rayon::prelude::*;
use std::sync::OnceLock;

/// An n×n Bayer matrix (n — a power of two), values (rank + 0.5) / n².
pub fn bayer(n: usize) -> Vec<f32> {
    let mut m = vec![0u32];
    let mut size = 1;
    while size < n {
        let next = size * 2;
        let mut nm = vec![0u32; next * next];
        for y in 0..next {
            for x in 0..next {
                let q = [0, 2, 3, 1][(y / size) * 2 + x / size];
                nm[y * next + x] = 4 * m[(y % size) * size + x % size] + q;
            }
        }
        m = nm;
        size = next;
    }
    let total = (n * n) as f32;
    m.into_iter().map(|r| (r as f32 + 0.5) / total).collect()
}

/// An s×s clustered-dot matrix: cell pixels are ranked by `f(dx, dy)` (distance from the centre
/// in any metric; smaller — "lights up" earlier), values (rank + 0.5)/s². Ranking
/// gives an even threshold distribution, so the tone is reproduced exactly for any dot shape.
pub fn cell_matrix(s: u32, f: impl Fn(f32, f32) -> f32) -> Vec<f32> {
    let h = s as f32 / 2.0;
    let n = (s * s) as usize;
    let mut idx: Vec<usize> = (0..n).collect();
    let key = |i: usize| {
        let (x, y) = (
            (i as u32 % s) as f32 + 0.5 - h,
            (i as u32 / s) as f32 + 0.5 - h,
        );
        f(x, y)
    };
    idx.sort_by(|&a, &b| key(a).total_cmp(&key(b)).then(a.cmp(&b)));
    let mut m = vec![0f32; n];
    for (rank, &i) in idx.iter().enumerate() {
        m[i] = (rank as f32 + 0.5) / n as f32;
    }
    m
}

/// 32×32 blue noise (the "void" part of the void-and-cluster algorithm, toroidal Gaussian energy).
pub fn blue_noise_32() -> &'static [f32] {
    static M: OnceLock<Vec<f32>> = OnceLock::new();
    M.get_or_init(|| {
        const N: usize = 32;
        let two_sigma2 = 2.0 * 1.9f32 * 1.9;
        let mut lut = vec![0f32; N * N];
        for dy in 0..N {
            for dx in 0..N {
                let (fx, fy) = (dx.min(N - dx) as f32, dy.min(N - dy) as f32);
                lut[dy * N + dx] = (-(fx * fx + fy * fy) / two_sigma2).exp();
            }
        }
        // Tiny deterministic noise breaks "ties", otherwise a regular lattice comes out.
        let mut energy: Vec<f32> = (0..N * N)
            .map(|i| util::hash2(i as u32, 0, 0x5EED) * 1e-3)
            .collect();
        let mut rank = vec![usize::MAX; N * N];
        for r in 0..N * N {
            let mut best = (f32::MAX, 0);
            for i in 0..N * N {
                if rank[i] == usize::MAX && energy[i] < best.0 {
                    best = (energy[i], i);
                }
            }
            let i = best.1;
            rank[i] = r;
            let (px, py) = (i % N, i / N);
            for (j, e) in energy.iter_mut().enumerate() {
                let (dx, dy) = ((j % N + N - px) % N, (j / N + N - py) % N);
                *e += lut[dy * N + dx];
            }
        }
        rank.iter()
            .map(|&r| (r as f32 + 0.5) / (N * N) as f32)
            .collect()
    })
}

/// Number of pattern dithering candidates (mixing levels per pixel).
pub const PATTERN_N: usize = 16;

/// Pattern dithering (T. Knoll): build `PATTERN_N` candidates accumulating the error,
/// sort by luminance, threshold `t` (0..1) picks a candidate. For a b/w palette this is
/// classic ordered dithering; for colour ones — a correct mix of several colours.
pub fn ordered_pick(pal: &Palette, c: [f32; 3], t: f32) -> Rgb {
    let pp = PickPalette::new(pal);
    pp.color(&pp.candidates(c), t)
}

/// A palette prepared for many [`ordered_pick`]s: the colours as floats and their luminance,
/// computed once instead of in every comparison (the result is the same).
pub(crate) struct PickPalette {
    lk: gc_palette::Lookup,
    luma: Vec<f32>,
}

impl PickPalette {
    pub(crate) fn new(pal: &Palette) -> Self {
        Self {
            lk: pal.lookup(),
            luma: pal.colors.iter().map(|c| c.luma()).collect(),
        }
    }

    /// The `PATTERN_N` candidates of colour `c`, sorted by luminance (palette indices).
    pub(crate) fn candidates(&self, c: [f32; 3]) -> [u16; PATTERN_N] {
        let mut cand = [0u16; PATTERN_N];
        if self.lk.is_empty() {
            return cand;
        }
        let mut err = [0f32; 3];
        for slot in cand.iter_mut() {
            let attempt = [c[0] + err[0], c[1] + err[1], c[2] + err[2]];
            let i = self.lk.index(attempt);
            let q = self.lk.color_f32(i);
            for k in 0..3 {
                err[k] += c[k] - q[k];
            }
            *slot = i as u16;
        }
        // A stable sort on the same keys as before: equal colours keep their order.
        cand.sort_by(|&a, &b| self.luma[a as usize].total_cmp(&self.luma[b as usize]));
        cand
    }

    pub(crate) fn color(&self, cand: &[u16; PATTERN_N], t: f32) -> Rgb {
        let i = cand[((t * PATTERN_N as f32) as usize).min(PATTERN_N - 1)] as usize;
        if i < self.lk.len() {
            self.lk.color(i)
        } else {
            Rgb(0, 0, 0)
        }
    }
}

/// The threshold engine: the `t(x, y)` map is always computed here (on the CPU), and the colour pick —
/// on the accelerator if there is one, otherwise `ordered_pick`.
pub(crate) fn threshold(img: &Image, ctx: &EffectCtx, t: impl Fn(u32, u32) -> f32 + Sync) -> Image {
    if let Some(accel) = ctx.accel {
        let w = img.width();
        let map: Vec<f32> = (0..w * img.height())
            .into_par_iter()
            .map(|i| t(i % w, i / w))
            .collect();
        if let Some(out) = accel.pattern_dither(img, ctx.palette, &map) {
            return out;
        }
    }
    let pp = PickPalette::new(ctx.palette);
    let w = img.width() as usize;
    let mut out = img.clone();
    out.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
        // Neighbouring pixels are often the same colour: their candidates are reused.
        let mut last: Option<([u8; 3], [u16; PATTERN_N])> = None;
        for x in 0..w {
            let px = &mut row[x * 4..x * 4 + 4];
            let key = [px[0], px[1], px[2]];
            let cand = match last {
                Some((k, c)) if k == key => c,
                _ => {
                    let c = pp.candidates(key.map(|v| v as f32 / 255.0));
                    last = Some((key, c));
                    c
                }
            };
            let n = pp.color(&cand, t(x as u32, y as u32));
            px[0] = n.0;
            px[1] = n.1;
            px[2] = n.2;
        }
    });
    out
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

const MATRIX: ControlDef = dropdown(
    "matrixSize",
    "Matrix Size",
    &["2x2", "4x4", "8x8", "16x16"],
    "4x4",
);

/// The side of the Bayer matrix set by [`MATRIX`].
fn matrix_side(p: &ParamMap) -> usize {
    match p.text("matrixSize") {
        "2x2" => 2,
        "8x8" => 8,
        "16x16" => 16,
        _ => 4,
    }
}

pub struct BayerMatrix;
static BAYER_META: EffectMeta = meta(
    "bayer-matrix",
    "Bayer Matrix",
    "Ordered dithering with a recursive Bayer threshold matrix.",
    &[
        MATRIX,
        tune::SCALE,
        tune::ANGLE,
        tune::STRENGTH,
        tune::SHIFT,
    ],
);
impl Effect for BayerMatrix {
    fn meta(&self) -> &EffectMeta {
        &BAYER_META
    }
    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let n = matrix_side(p);
        let m = bayer(n);
        let turn = Turn::of(ctx, p);
        tune::threshold(img, ctx, p, |x, y| cell_of(&m, n, turn.at(x, y)))
    }
}

pub struct CrtBlueNoise;
static CRT_NOISE_META: EffectMeta = meta(
    "crt-blue-noise",
    "CRT Blue Noise",
    "A blue-noise threshold map bent by a horizontal, tube-screen-like warp.",
    &[
        slider("warpIntensity", "Warp Intensity", 1.0, 200.0, 1.0, 10.0),
        slider("warpFrequency", "Warp Frequency", 0.0, 100.0, 1.0, 10.0),
        tune::SCALE,
        tune::STRENGTH,
        tune::SHIFT,
    ],
);
impl Effect for CrtBlueNoise {
    fn meta(&self) -> &EffectMeta {
        &CRT_NOISE_META
    }
    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let m = blue_noise_32();
        let warp = p.num("warpIntensity") as f32 * 0.05;
        let freq = (p.num("warpFrequency") / 100.0) as f32;
        let turn = Turn::of(ctx, p);
        tune::threshold(img, ctx, p, |x, y| {
            let (x, y) = turn.at(x, y);
            let wx = (x as f32 + warp * (y as f32 * freq).sin()).round() as i64;
            cell_of(m, 32, (wx, y))
        })
    }
}

pub struct RoundDots;
static ROUND_DOTS_META: EffectMeta = meta(
    "round-dots",
    "Round Dots",
    "Round clustered dots that grow with the tone.",
    &[
        slider("dotSize", "Dot Size", 1.0, 20.0, 1.0, 1.0).within(0.0, 300.0),
        tune::ANGLE,
        tune::STRENGTH,
        tune::SHIFT,
    ],
);
impl Effect for RoundDots {
    fn meta(&self) -> &EffectMeta {
        &ROUND_DOTS_META
    }
    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let cell = (ctx.px(2.0 * p.num("dotSize") as f32 + 2.0).round() as u32).max(1);
        let m = cell_matrix(cell, |dx, dy| dx * dx + dy * dy);
        let turn = Turn::of(ctx, p);
        tune::threshold(img, ctx, p, |x, y| {
            cell_of(&m, cell as usize, turn.at(x, y))
        })
    }
}

pub struct Mosaic;
static MOSAIC_META: EffectMeta = meta(
    "mosaic",
    "Tile Mosaic",
    "Block-averaged tiles dithered with a Bayer pattern per tile.",
    &[
        slider("blockSize", "Block Size", 1.0, 50.0, 1.0, 10.0).px(),
        MATRIX,
        tune::STRENGTH,
        tune::SHIFT,
    ],
);
impl Effect for Mosaic {
    fn meta(&self) -> &EffectMeta {
        &MOSAIC_META
    }
    fn cell(&self, p: &ParamMap) -> Option<(u32, u32)> {
        let bs = (p.num("blockSize").round() as u32).max(1);
        Some((bs, bs))
    }
    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let bs = (p.num("blockSize").round() as u32).max(1);
        let blocks =
            util::upscale_nearest(&util::downscale_box(img, bs), img.width(), img.height(), bs);
        let blocks = Image::from_fn(img.width(), img.height(), |x, y| {
            let mut px = *blocks.get_pixel(x, y);
            px[3] = img.get_pixel(x, y)[3];
            px
        });
        let n = matrix_side(p);
        let m = bayer(n);
        tune::threshold(&blocks, ctx, p, |x, y| {
            cell_of(&m, n, ((x / bs) as i64, (y / bs) as i64))
        })
    }
}

pub struct WhiteNoise;
static WHITE_NOISE_META: EffectMeta = meta(
    "white-noise",
    "White Noise Threshold",
    "Every pixel is compared with its own random threshold.",
    &[tune::SCALE, tune::STRENGTH, tune::SHIFT],
);
impl Effect for WhiteNoise {
    fn meta(&self) -> &EffectMeta {
        &WHITE_NOISE_META
    }
    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let seed = ctx.seed;
        let turn = Turn::of(ctx, p);
        tune::threshold(img, ctx, p, |x, y| {
            let (x, y) = turn.at(x, y);
            util::hash2(x as u32, y as u32, seed)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bayer_2_and_4_match_reference() {
        let r2: Vec<u32> = bayer(2)
            .iter()
            .map(|v| (v * 4.0 - 0.5).round() as u32)
            .collect();
        assert_eq!(r2, vec![0, 2, 3, 1]);
        let r4: Vec<u32> = bayer(4)
            .iter()
            .map(|v| (v * 16.0 - 0.5).round() as u32)
            .collect();
        assert_eq!(
            r4,
            vec![0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5]
        );
    }

    #[test]
    fn bayer_16_is_a_permutation() {
        let mut r: Vec<u32> = bayer(16)
            .iter()
            .map(|v| (v * 256.0 - 0.5).round() as u32)
            .collect();
        r.sort();
        assert_eq!(r, (0..256).collect::<Vec<_>>());
    }

    #[test]
    fn blue_noise_is_a_permutation_without_clumps() {
        let m = blue_noise_32();
        let mut r: Vec<u32> = m
            .iter()
            .map(|v| (v * 1024.0 - 0.5).round() as u32)
            .collect();
        r.sort();
        assert_eq!(r, (0..1024).collect::<Vec<_>>());
        // the first 64 points are not next to each other (minimum distance > 1 on the torus)
        let first: Vec<(i32, i32)> = (0..1024)
            .filter(|&i| m[i] < 64.0 / 1024.0)
            .map(|i| ((i % 32) as i32, (i / 32) as i32))
            .collect();
        for a in &first {
            for b in &first {
                if a == b {
                    continue;
                }
                let dx = (a.0 - b.0).abs().min(32 - (a.0 - b.0).abs());
                let dy = (a.1 - b.1).abs().min(32 - (a.1 - b.1).abs());
                assert!(dx * dx + dy * dy > 2, "{a:?} {b:?} too close");
            }
        }
    }

    #[test]
    fn bayer_reproduces_gray_level() {
        let bw = Palette::from_hex_list("BW", "T", "#000000 #ffffff");
        let m = bayer(8);
        for v in [0.25f32, 0.5, 0.8] {
            let mut white = 0;
            for y in 0..8 {
                for x in 0..8 {
                    if ordered_pick(&bw, [v, v, v], m[y * 8 + x]) == Rgb(255, 255, 255) {
                        white += 1;
                    }
                }
            }
            assert!(
                ((white as f32 / 64.0) - v).abs() <= 1.0 / PATTERN_N as f32 + 1e-6,
                "v={v} white={white}"
            );
        }
    }

    #[test]
    fn color_mix_uses_both_neighbours() {
        let pal = Palette::from_hex_list("RB", "T", "#ff0000 #0000ff");
        let m = bayer(4);
        let picks: std::collections::HashSet<Rgb> = (0..16)
            .map(|i| ordered_pick(&pal, [0.5, 0.0, 0.5], m[i]))
            .collect();
        assert_eq!(picks.len(), 2);
        // a colour inside the cube mixes more than two "8 Primaries" colours
        let prim = Palette::from_hex_list(
            "P",
            "T",
            "#000000 #ff0000 #00ff00 #0000ff #ffff00 #00ffff #ff00ff #ffffff",
        );
        let picks: std::collections::HashSet<Rgb> = (0..16)
            .map(|i| ordered_pick(&prim, [0.4, 0.1, 0.8], m[i]))
            .collect();
        assert!(picks.len() >= 3, "{picks:?}");
    }
}
