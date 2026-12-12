//! Blend modes per W3C Compositing and Blending Level 1, and layer mixing.
use gc_core::{BlendMode, Image, Mask};
use rayon::prelude::*;

type C3 = [f32; 3];

fn lum(c: C3) -> f32 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}

fn clip_color(c: C3) -> C3 {
    let l = lum(c);
    let n = c[0].min(c[1]).min(c[2]);
    let x = c[0].max(c[1]).max(c[2]);
    let mut o = c;
    if n < 0.0 {
        o = o.map(|v| l + (v - l) * l / (l - n));
    }
    if x > 1.0 {
        o = o.map(|v| l + (v - l) * (1.0 - l) / (x - l));
    }
    o
}

fn set_lum(c: C3, l: f32) -> C3 {
    let d = l - lum(c);
    clip_color(c.map(|v| v + d))
}

fn sat(c: C3) -> f32 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}

fn set_sat(c: C3, s: f32) -> C3 {
    let mut idx = [0usize, 1, 2];
    idx.sort_by(|&a, &b| c[a].total_cmp(&c[b]));
    let [lo, mid, hi] = idx;
    let mut o = [0.0; 3];
    if c[hi] > c[lo] {
        o[mid] = (c[mid] - c[lo]) * s / (c[hi] - c[lo]);
        o[hi] = s;
    }
    o
}

fn hard_light(cb: f32, cs: f32) -> f32 {
    if cs <= 0.5 {
        cb * 2.0 * cs
    } else {
        let s = 2.0 * cs - 1.0;
        cb + s - cb * s
    }
}

fn soft_light(cb: f32, cs: f32) -> f32 {
    if cs <= 0.5 {
        cb - (1.0 - 2.0 * cs) * cb * (1.0 - cb)
    } else {
        let d = if cb <= 0.25 {
            ((16.0 * cb - 12.0) * cb + 4.0) * cb
        } else {
            cb.sqrt()
        };
        cb + (2.0 * cs - 1.0) * (d - cb)
    }
}

fn separable(mode: BlendMode, cb: f32, cs: f32) -> f32 {
    use BlendMode::*;
    match mode {
        Multiply => cb * cs,
        Screen => cb + cs - cb * cs,
        Overlay => hard_light(cs, cb),
        Darken => cb.min(cs),
        Lighten => cb.max(cs),
        ColorDodge => {
            if cb == 0.0 {
                0.0
            } else if cs >= 1.0 {
                1.0
            } else {
                (cb / (1.0 - cs)).min(1.0)
            }
        }
        ColorBurn => {
            if cb >= 1.0 {
                1.0
            } else if cs <= 0.0 {
                0.0
            } else {
                1.0 - ((1.0 - cb) / cs).min(1.0)
            }
        }
        HardLight => hard_light(cb, cs),
        SoftLight => soft_light(cb, cs),
        Difference => (cb - cs).abs(),
        Exclusion => cb + cs - 2.0 * cb * cs,
        _ => cs,
    }
}

/// `B(Cb, Cs)`: the blend mode result for backdrop `cb` and layer `cs` (channels 0..1).
pub fn blend_px(mode: BlendMode, cb: C3, cs: C3) -> C3 {
    use BlendMode::*;
    match mode {
        Normal => cs,
        Hue => set_lum(set_sat(cs, sat(cb)), lum(cb)),
        Saturation => set_lum(set_sat(cb, sat(cs)), lum(cb)),
        Color => set_lum(cs, lum(cb)),
        Luminosity => set_lum(cb, lum(cs)),
        m => [0, 1, 2].map(|i| separable(m, cb[i], cs[i])),
    }
}

fn rgb(p: &[u8]) -> C3 {
    [
        p[0] as f32 / 255.0,
        p[1] as f32 / 255.0,
        p[2] as f32 / 255.0,
    ]
}

fn q(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn mask_k(mask: Option<&Mask>, x: u32, y: u32) -> f32 {
    mask.map_or(1.0, |m| m.get(x, y) as f32 / 255.0)
}

/// Mixing a layer "in place" (Effect / Adjustment / Group):
/// colour `mix(Cb, B(Cb, Cs), k)`, alpha `mix(αb, αs, k)`, where `k = opacity · mask`.
pub fn mix_layer(
    acc: &Image,
    out: &Image,
    mode: BlendMode,
    opacity: f32,
    mask: Option<&Mask>,
) -> Image {
    assert_eq!(acc.dimensions(), out.dimensions(), "layer output size");
    let w = acc.width();
    let opacity = opacity.clamp(0.0, 1.0);
    let mut res = acc.clone();
    res.par_chunks_mut((w * 4) as usize)
        .zip(out.par_chunks((w * 4) as usize))
        .enumerate()
        .for_each(|(y, (row, orow))| {
            for x in 0..w as usize {
                let k = opacity * mask_k(mask, x as u32, y as u32);
                if k <= 0.0 {
                    continue;
                }
                let (b, s) = (&mut row[x * 4..x * 4 + 4], &orow[x * 4..x * 4 + 4]);
                let (cb, cs) = (rgb(b), rgb(s));
                let bl = blend_px(mode, cb, cs);
                for i in 0..3 {
                    b[i] = q(cb[i] + (bl[i] - cb[i]) * k);
                }
                b[3] = (b[3] as f32 + (s[3] as f32 - b[3] as f32) * k).round() as u8;
            }
        });
    res
}

/// W3C source-over with a blend mode for the raster layer `top` placed at (x0, y0).
/// `αs = opacity · mask · top.a`; parts outside the document are ignored.
pub fn source_over(
    acc: &Image,
    top: &Image,
    x0: i32,
    y0: i32,
    mode: BlendMode,
    opacity: f32,
    mask: Option<&Mask>,
) -> Image {
    let (w, tw, th) = (acc.width(), top.width() as i64, top.height() as i64);
    let opacity = opacity.clamp(0.0, 1.0);
    let mut res = acc.clone();
    res.par_chunks_mut((w * 4) as usize)
        .enumerate()
        .for_each(|(y, row)| {
            let ty = y as i64 - y0 as i64;
            if ty < 0 || ty >= th {
                return;
            }
            for x in 0..w as usize {
                let tx = x as i64 - x0 as i64;
                if tx < 0 || tx >= tw {
                    continue;
                }
                let s = top.get_pixel(tx as u32, ty as u32).0;
                let a_s = opacity * mask_k(mask, x as u32, y as u32) * s[3] as f32 / 255.0;
                if a_s <= 0.0 {
                    continue;
                }
                let b = &mut row[x * 4..x * 4 + 4];
                let a_b = b[3] as f32 / 255.0;
                let (cb, cs) = (rgb(b), rgb(&s));
                let bl = blend_px(mode, cb, cs);
                let a_o = a_s + a_b * (1.0 - a_s);
                for i in 0..3 {
                    let co =
                        a_s * (1.0 - a_b) * cs[i] + a_s * a_b * bl[i] + (1.0 - a_s) * a_b * cb[i];
                    b[i] = q(co / a_o);
                }
                b[3] = q(a_o);
            }
        });
    res
}

#[cfg(test)]
mod tests {
    use super::*;
    use BlendMode::*;
    use image::Rgba;

    fn g(v: f32) -> C3 {
        [v; 3]
    }

    fn close(a: C3, b: C3) {
        for i in 0..3 {
            assert!((a[i] - b[i]).abs() < 1e-4, "{a:?} vs {b:?}");
        }
    }

    #[test]
    fn separable_reference_values() {
        let cases = [
            (Normal, 0.2, 0.7, 0.7),
            (Multiply, 0.5, 0.5, 0.25),
            (Screen, 0.5, 0.5, 0.75),
            (Overlay, 0.25, 0.5, 0.25),
            (Overlay, 0.75, 0.5, 0.75),
            (Darken, 0.3, 0.6, 0.3),
            (Lighten, 0.3, 0.6, 0.6),
            (ColorDodge, 0.5, 0.5, 1.0),
            (ColorDodge, 0.25, 0.5, 0.5),
            (ColorDodge, 0.0, 1.0, 0.0),
            (ColorBurn, 0.5, 0.5, 0.0),
            (ColorBurn, 0.75, 0.5, 0.5),
            (ColorBurn, 1.0, 0.0, 1.0),
            (HardLight, 0.5, 0.25, 0.25),
            (HardLight, 0.5, 0.75, 0.75),
            (SoftLight, 0.5, 0.5, 0.5),
            (SoftLight, 0.25, 1.0, 0.5),
            (SoftLight, 0.5, 0.0, 0.25),
            (Difference, 0.2, 0.7, 0.5),
            (Exclusion, 0.5, 0.5, 0.5),
        ];
        for (m, cb, cs, want) in cases {
            close(blend_px(m, g(cb), g(cs)), g(want));
        }
    }

    #[test]
    fn non_separable_modes() {
        let red = [1.0, 0.0, 0.0];
        let gray = g(0.5);
        // Luminosity: the layer's luminance, the backdrop's hue.
        let l = blend_px(Luminosity, red, gray);
        assert!((lum(l) - 0.5).abs() < 1e-4);
        assert!(l[0] > l[1] && (l[1] - l[2]).abs() < 1e-4);
        // Color: the layer's colour, the backdrop's luminance.
        let c = blend_px(Color, gray, red);
        assert!((lum(c) - 0.5).abs() < 1e-4 && c[0] > c[1]);
        // A grey layer in Saturation mode desaturates the backdrop.
        close(
            blend_px(Saturation, [0.8, 0.4, 0.2], gray),
            g(lum([0.8, 0.4, 0.2])),
        );
        // Hue: a grey layer has no hue → the backdrop is desaturated.
        close(
            blend_px(Hue, [0.8, 0.4, 0.2], gray),
            g(lum([0.8, 0.4, 0.2])),
        );
    }

    fn solid(v: [u8; 4]) -> Image {
        Image::from_pixel(3, 2, Rgba(v))
    }

    #[test]
    fn mix_layer_respects_opacity_and_mask() {
        let (a, b) = (solid([0, 0, 0, 255]), solid([255, 255, 255, 255]));
        assert_eq!(mix_layer(&a, &b, Normal, 0.0, None), a);
        assert_eq!(mix_layer(&a, &b, Normal, 1.0, None), b);
        assert_eq!(
            mix_layer(&a, &b, Normal, 0.5, None).get_pixel(0, 0).0,
            [128, 128, 128, 255]
        );
        let mut m = Mask::filled(3, 2, 0);
        m.set(1, 1, 255);
        let r = mix_layer(&a, &b, Normal, 1.0, Some(&m));
        assert_eq!(r.get_pixel(1, 1).0, [255, 255, 255, 255]);
        assert_eq!(r.get_pixel(0, 0).0, [0, 0, 0, 255]);
        let r = mix_layer(
            &solid([128, 128, 128, 255]),
            &solid([128, 128, 128, 255]),
            Multiply,
            1.0,
            None,
        );
        assert_eq!(r.get_pixel(0, 0).0[0], 64);
    }

    #[test]
    fn source_over_places_and_composites() {
        let acc = solid([0, 0, 0, 255]);
        let top = Image::from_pixel(1, 1, Rgba([255, 0, 0, 255]));
        let r = source_over(&acc, &top, 2, 1, Normal, 1.0, None);
        assert_eq!(r.get_pixel(2, 1).0, [255, 0, 0, 255]);
        assert_eq!(r.get_pixel(0, 0).0, [0, 0, 0, 255]);
        // A transparent layer changes nothing; outside the bounds it is ignored.
        let clear = Image::from_pixel(1, 1, Rgba([255, 0, 0, 0]));
        assert_eq!(source_over(&acc, &clear, 0, 0, Normal, 1.0, None), acc);
        assert_eq!(source_over(&acc, &top, -5, 9, Normal, 1.0, None), acc);
        // On a transparent backdrop the layer lands as is.
        let r = source_over(&solid([0, 0, 0, 0]), &top, 0, 0, Multiply, 1.0, None);
        assert_eq!(r.get_pixel(0, 0).0, [255, 0, 0, 255]);
    }
}
