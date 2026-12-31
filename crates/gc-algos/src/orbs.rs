//! Light orbs: soft glowing spots over the image, then one of three dithering methods.
use crate::diffusion::{FS_TAPS, Fixed, diffuse};
use crate::line::{LineOpts, contrast_k, line_diffuse};
use crate::ordered::{bayer, threshold};
use crate::{Category, Effect, EffectCtx, EffectMeta, Features, util};
use gc_core::params::{dropdown, slider, toggle};
use gc_core::{ControlDef, Image, ParamMap};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Orb {
    pub x: f32,
    pub y: f32,
    pub r: f32,
}

/// Orb placement: evenly along X with a "wave" in Y; `random` (0..1) mixes with
/// hashed positions; `offset` (−1..1) shifts all orbs along the axis (with wrapping).
/// Orb layout parameters (values already normalised).
#[derive(Clone, Copy, Debug)]
pub struct OrbLayout {
    pub count: u32,
    pub size: f32,
    /// 0..1
    pub random: f32,
    /// −1..1
    pub offset: f32,
    pub vertical: bool,
}

pub fn place_orbs(w: u32, h: u32, l: OrbLayout, seed: u64) -> Vec<Orb> {
    let OrbLayout {
        count: n,
        size,
        random,
        offset,
        vertical,
    } = l;
    let (wf, hf) = (w as f32, h as f32);
    (0..n)
        .map(|i| {
            let bx = (i as f32 + 0.5) / n as f32 * wf;
            let by = hf / 2.0 + (i as f32 * 2.4).sin() * 0.3 * hf;
            let (rx, ry) = (util::hash2(i, 11, seed) * wf, util::hash2(i, 12, seed) * hf);
            let mut x = bx + (rx - bx) * random;
            let mut y = by + (ry - by) * random;
            if vertical {
                y = (y + offset * hf).rem_euclid(hf);
            } else {
                x = (x + offset * wf).rem_euclid(wf);
            }
            Orb {
                x,
                y,
                r: size * (0.6 + 0.8 * util::hash2(i, 13, seed)),
            }
        })
        .collect()
}

/// Lightens the image towards white: `c + (1 − c)·intensity·Σ exp(−d²/r²)` (the sum is capped at 1).
pub fn apply_orbs(img: &Image, orbs: &[Orb], intensity: f32) -> Image {
    use rayon::prelude::*;
    let mut out = img.clone();
    let w = img.width() as usize;
    out.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
        for (x, p) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let g: f32 = orbs
                .iter()
                .map(|o| {
                    let d2 = (x as f32 - o.x).powi(2) + (y as f32 - o.y).powi(2);
                    (-d2 / (o.r * o.r)).exp()
                })
                .sum::<f32>()
                .min(1.0);
            let k = intensity * g;
            for v in p.iter_mut().take(3) {
                *v = (*v as f32 + (255.0 - *v as f32) * k).round() as u8;
            }
        }
    });
    out
}

fn orb_layer(img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
    let layout = OrbLayout {
        count: p.num("orbCount").round() as u32,
        size: p.num("orbSize") as f32,
        random: p.num("orbRandom") as f32 / 100.0,
        offset: p.num("orbOffset") as f32 / 100.0,
        vertical: p.flag("orbVertical"),
    };
    let orbs = place_orbs(img.width(), img.height(), layout, ctx.seed);
    // Taken apart into objects: each orb moved, resized or hidden on its own.
    let (wf, hf) = (img.width() as f32, img.height() as f32);
    let orbs: Vec<Orb> = orbs
        .into_iter()
        .enumerate()
        .filter_map(|(i, o)| {
            let m = ctx.object(i as u32, wf, hf)?;
            let o = Orb {
                x: o.x + m.dx,
                y: o.y + m.dy,
                r: o.r * m.scale,
            };
            ctx.mark(i as u32, o.x, o.y, o.r);
            Some(o)
        })
        .collect();
    apply_orbs(img, &orbs, p.num("orbIntensity") as f32 / 100.0)
}

const COUNT: ControlDef = slider("orbCount", "Orbs", 1.0, 50.0, 1.0, 8.0).within(0.0, 600.0);
const SIZE: ControlDef = slider("orbSize", "Orb Size", 10.0, 400.0, 10.0, 80.0).px();
const INTENSITY: ControlDef = slider("orbIntensity", "Glow", 0.0, 100.0, 5.0, 60.0);
const RANDOM: ControlDef = slider("orbRandom", "Scatter", 0.0, 100.0, 1.0, 0.0);
const OFFSET: ControlDef = slider("orbOffset", "Shift", -100.0, 100.0, 1.0, 0.0);
const VERTICAL: ControlDef = toggle("orbVertical", "Column of Orbs", false);
const LS: ControlDef = slider("lineScale", "Line Scale", 1.0, 20.0, 1.0, 1.0);

/// Soft orbs of light, then one of three ways to dither the result.
pub struct LightOrbs;
static ORBS_META: EffectMeta = EffectMeta {
    id: "light-orbs",
    name: "Light Orbs",
    category: Category::Special,
    description: "Soft glowing orbs are laid over the picture, then it is dithered by diffusion, in lines or with a Bayer grid.",
    features: Features::ALL,
    controls: &[
        dropdown(
            "dither",
            "Dither",
            &["diffusion", "lines", "bayer"],
            "diffusion",
        ),
        COUNT,
        SIZE,
        INTENSITY,
        RANDOM,
        OFFSET,
        VERTICAL,
        toggle("serpentine", "Serpentine Scan", true),
        crate::glitch::DIRECTION,
        LS,
        dropdown(
            "matrixSize",
            "Matrix Size",
            &["2x2", "4x4", "8x8", "16x16"],
            "4x4",
        ),
    ],
};

impl Effect for LightOrbs {
    fn meta(&self) -> &EffectMeta {
        &ORBS_META
    }
    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let lit = orb_layer(img, ctx, p);
        match p.text("dither") {
            "lines" => {
                let o = LineOpts {
                    vertical: crate::glitch::vertical(p),
                    contrast: contrast_k(p.num("lineScale")),
                    ..Default::default()
                };
                line_diffuse(&lit, ctx.palette, &o, |_, _, _| 1.0, |_, _| 0.0)
            }
            "bayer" => {
                let n = match p.text("matrixSize") {
                    "2x2" => 2,
                    "8x8" => 8,
                    "16x16" => 16,
                    _ => 4,
                };
                let m = bayer(n);
                threshold(&lit, ctx, |x, y| m[(y as usize % n) * n + x as usize % n])
            }
            _ => diffuse(
                &lit,
                ctx.palette,
                p.flag("serpentine"),
                1.0,
                &Fixed(FS_TAPS.to_vec()),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn orbs_are_even_without_randomness_and_offset_wraps() {
        let l = |offset, vertical| OrbLayout {
            count: 4,
            size: 20.0,
            random: 0.0,
            offset,
            vertical,
        };
        let o = place_orbs(100, 50, l(0.0, false), 7);
        let xs: Vec<f32> = o.iter().map(|o| o.x).collect();
        assert_eq!(xs, vec![12.5, 37.5, 62.5, 87.5]);
        let shifted = place_orbs(100, 50, l(0.5, false), 7);
        assert_eq!(shifted[3].x, 37.5);
        let vert = place_orbs(100, 50, l(0.5, true), 7);
        assert_eq!(vert[0].x, 12.5);
        assert_ne!(vert[0].y, o[0].y);
    }

    #[test]
    fn orbs_brighten_toward_white_only() {
        let img = Image::from_pixel(40, 40, Rgba([50, 60, 70, 255]));
        let orbs = [Orb {
            x: 20.0,
            y: 20.0,
            r: 10.0,
        }];
        let out = apply_orbs(&img, &orbs, 1.0);
        assert_eq!(out.get_pixel(20, 20)[0], 255);
        assert!(out.pixels().zip(img.pixels()).all(|(a, b)| a[0] >= b[0]));
        assert_eq!(apply_orbs(&img, &orbs, 0.0), img);
    }
}
