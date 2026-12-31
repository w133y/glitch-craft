//! Image adjustments: denoise → blur → sharpen → brightness → contrast → gamma →
//! shadows/midtones/highlights → curves → saturation → hue → grayscale → threshold → invert.
use crate::util::{gaussian_rgb, luma, to_f32_buf};
use gc_core::{Adjustments, Image};
use rayon::prelude::*;

pub(crate) type Buf = Vec<[f32; 3]>;

pub(crate) fn write_back(img: &Image, buf: &[[f32; 3]]) -> Image {
    let mut out = img.clone();
    out.par_chunks_mut(4)
        .zip(buf.par_iter())
        .for_each(|(p, c)| {
            for i in 0..3 {
                p[i] = (c[i].clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        });
    out
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// 5×5 bilateral filter (`k` times wider on a `k` times larger image), mixed with the
/// original by `amount` (0..1).
fn denoise(buf: &[[f32; 3]], w: u32, h: u32, amount: f32, k: f32) -> Buf {
    let (w, h) = (w as i64, h as i64);
    let sr = 0.02 + 0.3 * amount;
    let ss = 1.5 * k;
    let reach = (2.0 * k).round().max(1.0) as i64;
    let (is2, ir2) = (1.0 / (2.0 * ss * ss), 1.0 / (2.0 * sr * sr));
    (0..w * h)
        .into_par_iter()
        .map(|i| {
            let (x, y) = (i % w, i / w);
            let c = buf[i as usize];
            let (mut acc, mut ws) = ([0.0f32; 3], 0.0f32);
            for dy in -reach..=reach {
                for dx in -reach..=reach {
                    let (sx, sy) = ((x + dx).clamp(0, w - 1), (y + dy).clamp(0, h - 1));
                    let q = buf[(sy * w + sx) as usize];
                    let d2 = (0..3).map(|k| (q[k] - c[k]).powi(2)).sum::<f32>();
                    let wt = (-((dx * dx + dy * dy) as f32) * is2 - d2 * ir2).exp();
                    for k in 0..3 {
                        acc[k] += q[k] * wt;
                    }
                    ws += wt;
                }
            }
            [0, 1, 2].map(|k| c[k] + (acc[k] / ws - c[k]) * amount)
        })
        .collect()
}

/// Hue rotation matrix that keeps luminance (like CSS `hue-rotate`).
pub fn hue_matrix(deg: f32) -> [[f32; 3]; 3] {
    let (b, a) = deg.to_radians().sin_cos();
    [
        [
            0.213 + a * 0.787 - b * 0.213,
            0.715 - a * 0.715 - b * 0.715,
            0.072 - a * 0.072 + b * 0.928,
        ],
        [
            0.213 - a * 0.213 + b * 0.143,
            0.715 + a * 0.285 + b * 0.140,
            0.072 - a * 0.072 - b * 0.283,
        ],
        [
            0.213 - a * 0.213 - b * 0.787,
            0.715 - a * 0.715 + b * 0.715,
            0.072 + a * 0.928 + b * 0.072,
        ],
    ]
}

/// Per-pixel adjustments of one pixel (everything after sharpen).
fn point(
    a: &Adjustments,
    hue: Option<[[f32; 3]; 3]>,
    curves: Option<&[[f32; 256]; 3]>,
    c: [f32; 3],
) -> [f32; 3] {
    let (b, k, g) = (
        a.brightness / 100.0,
        a.contrast / 100.0,
        100.0 / a.gamma.max(1.0),
    );
    let (sa, ha) = (a.shadows / 50.0 - 1.0, a.highlights / 50.0 - 1.0);
    let mexp = 2f32.powf((50.0 - a.midtones) / 50.0);
    let mut c = c.map(|v| {
        let mut v = (v * b).clamp(0.0, 1.0);
        v = ((v - 0.5) * k + 0.5).clamp(0.0, 1.0);
        v = v.powf(g);
        v += sa * v * (1.0 - v) * (1.0 - v);
        v += ha * v * v * (1.0 - v);
        v.clamp(0.0, 1.0).powf(mexp)
    });
    if let Some(t) = curves {
        c = [0, 1, 2].map(|k| gc_core::curves::lut(&t[k], c[k]));
    }
    if a.saturation != 100.0 {
        let l = luma(c);
        let s = a.saturation / 100.0;
        c = c.map(|v| (l + (v - l) * s).clamp(0.0, 1.0));
    }
    if let Some(m) = hue {
        c = m.map(|r| (r[0] * c[0] + r[1] * c[1] + r[2] * c[2]).clamp(0.0, 1.0));
    }
    if a.grayscale {
        c = [luma(c); 3];
    }
    if a.threshold {
        let (t, w) = (a.threshold_level / 100.0, a.threshold_smoothing / 100.0);
        let l = luma(c);
        let v = if w <= 0.0 {
            if l >= t { 1.0 } else { 0.0 }
        } else {
            smoothstep(t - w / 2.0, t + w / 2.0, l)
        };
        c = [v; 3];
    }
    if a.invert {
        c = c.map(|v| 1.0 - v);
    }
    c
}

/// Adjustments through the accelerator if there is one and it succeeded; otherwise on the CPU.
pub fn apply_adjustments_with(
    img: &Image,
    a: &Adjustments,
    accel: Option<&dyn crate::Accel>,
) -> Image {
    apply_adjustments_at(img, a, accel, 1.0)
}

/// The same on an image `k` times larger than the one the settings were made for: blur,
/// sharpen and denoise radii grow `k` times (on the CPU then, the accelerator knows only 1×).
pub fn apply_adjustments_at(
    img: &Image,
    a: &Adjustments,
    accel: Option<&dyn crate::Accel>,
    k: f32,
) -> Image {
    if a.is_identity() {
        return img.clone();
    }
    // The accelerator sums up every pixel of a blur: a very wide one is quicker here.
    if k != 1.0 || a.blur > ACCEL_BLUR {
        return adjustments_k(img, a, k);
    }
    accel
        .and_then(|x| x.adjust(img, a))
        .unwrap_or_else(|| apply_adjustments(img, a))
}

/// The widest blur the accelerator is given.
const ACCEL_BLUR: f32 = 200.0;

pub fn apply_adjustments(img: &Image, a: &Adjustments) -> Image {
    adjustments_k(img, a, 1.0)
}

fn adjustments_k(img: &Image, a: &Adjustments, k: f32) -> Image {
    if a.is_identity() || img.width() == 0 || img.height() == 0 {
        return img.clone();
    }
    let (w, h) = img.dimensions();
    let mut buf = to_f32_buf(img);
    if a.denoise > 0.0 {
        buf = denoise(&buf, w, h, (a.denoise / 100.0).min(1.0), k);
    }
    if a.blur > 0.0 {
        buf = gaussian_rgb(&buf, w, h, a.blur / 10.0 * k);
    }
    // Below zero it softens: −50 is the blurred picture itself.
    if a.sharpen != 0.0 {
        let soft = gaussian_rgb(&buf, w, h, k);
        let s = a.sharpen / 50.0;
        buf.par_iter_mut().zip(soft.par_iter()).for_each(|(c, b)| {
            *c = [0, 1, 2].map(|k| (c[k] + (c[k] - b[k]) * s).clamp(0.0, 1.0));
        });
    }
    let hue = (a.hue.rem_euclid(360.0) != 0.0).then(|| hue_matrix(a.hue));
    let curves = (!a.curves.is_identity()).then(|| a.curves.tables());
    buf.par_iter_mut()
        .for_each(|c| *c = point(a, hue, curves.as_ref(), *c));
    write_back(img, &buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn grad() -> Image {
        Image::from_fn(32, 16, |x, y| {
            Rgba([
                (x * 8) as u8,
                (y * 16) as u8,
                ((x + y) * 5) as u8,
                if x == 0 { 77 } else { 255 },
            ])
        })
    }

    fn adj(f: impl FnOnce(&mut Adjustments)) -> Adjustments {
        let mut a = Adjustments::default();
        f(&mut a);
        a
    }

    #[test]
    fn default_is_identity_and_alpha_kept() {
        let g = grad();
        assert_eq!(apply_adjustments(&g, &Adjustments::default()), g);
        let r = apply_adjustments(&g, &adj(|a| a.brightness = 150.0));
        assert_eq!(r.get_pixel(0, 3).0[3], 77);
        assert_eq!(r.dimensions(), g.dimensions());
    }

    #[test]
    fn curves_apply_per_channel() {
        let g = grad();
        let inv = apply_adjustments(&g, &adj(|a| a.invert = true));
        let curve = adj(|a| a.curves = gc_core::Curves::preset(gc_core::CurvePreset::Invert));
        assert!(!curve.is_identity());
        assert_eq!(apply_adjustments(&g, &curve), inv);
        // Red channel only: green and blue stay unchanged.
        let red = adj(|a| a.curves.r = gc_core::Curve(vec![[0.0, 0.0], [0.5, 0.9], [1.0, 1.0]]));
        let r = apply_adjustments(&g, &red);
        for (p, q) in g.pixels().zip(r.pixels()) {
            assert!(q[0] >= p[0]);
            assert_eq!(q.0[1..], p.0[1..]);
        }
        // Identical points — identity transform.
        let same =
            adj(|a| a.curves.master = gc_core::Curve(vec![[0.0, 0.0], [0.4, 0.4], [1.0, 1.0]]));
        assert!(same.is_identity());
    }

    #[test]
    fn point_ops() {
        let px = Image::from_pixel(2, 2, Rgba([64, 128, 200, 255]));
        let get = |a: Adjustments| apply_adjustments(&px, &a).get_pixel(0, 0).0;
        assert_eq!(get(adj(|a| a.brightness = 200.0))[0], 128);
        assert_eq!(get(adj(|a| a.contrast = 0.0))[..3], [128, 128, 128]);
        let gray = get(adj(|a| a.grayscale = true));
        assert_eq!(get(adj(|a| a.saturation = 0.0)), gray);
        assert_eq!(get(adj(|a| a.hue = 360.0)), [64, 128, 200, 255]);
        let inv = apply_adjustments(&px, &adj(|a| a.invert = true));
        assert_eq!(apply_adjustments(&inv, &adj(|a| a.invert = true)), px);
        assert!(get(adj(|a| a.gamma = 200.0))[0] > 64);
        assert!(get(adj(|a| a.midtones = 100.0))[0] > 64);
        assert!(get(adj(|a| a.shadows = 0.0))[0] < 64);
    }

    #[test]
    fn threshold_is_binary_without_smoothing() {
        let r = apply_adjustments(&grad(), &adj(|a| a.threshold = true));
        assert!(
            r.pixels()
                .all(|p| p.0[..3] == [0, 0, 0] || p.0[..3] == [255, 255, 255])
        );
        let s = apply_adjustments(
            &grad(),
            &adj(|a| {
                a.threshold = true;
                a.threshold_smoothing = 60.0;
            }),
        );
        assert!(s.pixels().any(|p| p.0[0] > 0 && p.0[0] < 255));
    }

    #[test]
    fn spatial_ops_keep_flat_images_flat() {
        let px = Image::from_pixel(9, 7, Rgba([90, 30, 210, 255]));
        for a in [
            adj(|a| a.blur = 120.0),
            adj(|a| a.sharpen = 100.0),
            adj(|a| a.denoise = 100.0),
        ] {
            assert_eq!(apply_adjustments(&px, &a), px);
        }
        let g = grad();
        let b = apply_adjustments(&g, &adj(|a| a.blur = 30.0));
        assert_ne!(b, g);
    }

    #[test]
    fn gaussian_matches_sigma_roughly() {
        // Impulse after blur: variance ≈ σ².
        let (w, h) = (101u32, 1u32);
        let mut buf = vec![[0.0f32; 3]; 101];
        buf[50] = [1.0; 3];
        let out = gaussian_rgb(&buf, w, h, 5.0);
        let sum: f32 = out.iter().map(|c| c[0]).sum();
        let var: f32 = out
            .iter()
            .enumerate()
            .map(|(i, c)| c[0] * (i as f32 - 50.0).powi(2))
            .sum::<f32>()
            / sum;
        assert!(
            (sum - 1.0).abs() < 1e-3 && (var - 25.0).abs() < 3.0,
            "sum {sum} var {var}"
        );
    }
}
