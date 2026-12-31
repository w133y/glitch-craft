//! Post-processing after the effect: adjust → tint → chromatic → jpeg glitch → epsilon glow.
use crate::adjust::write_back;
use crate::blend::blend_px;
use crate::util::{hash2, luma, to_f32_buf};
use gc_core::{Chromatic, EpsilonGlow, Image, JpegGlitch, PostFx, Tint};
use image::codecs::jpeg::JpegEncoder;
use rayon::prelude::*;

pub fn tint(img: &Image, t: &Tint) -> Image {
    // Past 100 % and below zero the colour is pushed further: towards the tint or away.
    let k = t.opacity / 100.0;
    if !t.enabled || k == 0.0 {
        return img.clone();
    }
    let col = t.color.to_f32();
    let buf: Vec<[f32; 3]> = to_f32_buf(img)
        .into_par_iter()
        .map(|c| {
            let b = blend_px(t.blend, c, col);
            [0, 1, 2].map(|i| c[i] + (b[i] - c[i]) * k)
        })
        .collect();
    write_back(img, &buf)
}

/// The channel is shifted in X by `(v − 50)/50 · maxDisplace` pixels (the edge is extended).
pub fn chromatic(img: &Image, c: &Chromatic) -> Image {
    let shifts =
        [c.red, c.green, c.blue].map(|v| ((v - 50.0) / 50.0 * c.max_displace).round() as i64);
    if !c.enabled || shifts == [0; 3] {
        return img.clone();
    }
    let w = img.width() as i64;
    let mut out = img.clone();
    out.par_chunks_mut((w * 4) as usize)
        .zip(img.par_chunks((w * 4) as usize))
        .for_each(|(row, src)| {
            for x in 0..w {
                for ch in 0..3 {
                    let sx = (x - shifts[ch]).clamp(0, w - 1);
                    row[(x * 4) as usize + ch] = src[(sx * 4) as usize + ch];
                }
            }
        });
    out
}

const B: u32 = 8;

fn jpeg_roundtrip(img: &Image, quality: u8) -> Image {
    let rgb = image::DynamicImage::ImageRgba8(img.clone()).to_rgb8();
    let mut bytes = Vec::new();
    if JpegEncoder::new_with_quality(&mut bytes, quality)
        .encode_image(&rgb)
        .is_err()
    {
        return img.clone();
    }
    match image::load_from_memory_with_format(&bytes, image::ImageFormat::Jpeg) {
        Ok(d) => {
            let mut out = d.to_rgba8();
            for (o, s) in out.pixels_mut().zip(img.pixels()) {
                o.0[3] = s.0[3];
            }
            out
        }
        Err(_) => img.clone(),
    }
}

fn copy_block(dst: &mut Image, src: &Image, (dx, dy): (u32, u32), (sx, sy): (u32, u32), rot: bool) {
    let (w, h) = dst.dimensions();
    for y in 0..B {
        for x in 0..B {
            let (tx, ty, fx, fy) = (dx + x, dy + y, sx + x, sy + y);
            if tx < w && ty < h && fx < w && fy < h {
                let mut p = *src.get_pixel(fx, fy);
                if rot {
                    p.0 = [p.0[1], p.0[2], p.0[0], p.0[3]];
                }
                dst.put_pixel(tx, ty, p);
            }
        }
    }
}

/// "Broken JPEG": re-encoding, block row shifts, block swaps, channel swaps,
/// interlacing damage, scanline shifts. Everything is deterministic by `seed`.
pub fn jpeg_glitch(img: &Image, j: &JpegGlitch, seed: u64) -> Image {
    if !j.enabled || img.width() == 0 || img.height() == 0 {
        return img.clone();
    }
    let (w, h) = img.dimensions();
    let mut out = if j.quality < 100.0 {
        jpeg_roundtrip(img, j.quality.clamp(1.0, 100.0) as u8)
    } else {
        img.clone()
    };
    let (bw, bh) = (w.div_ceil(B), h.div_ceil(B));
    let shift_row = |row: &mut [u8], src: &[u8], dx: i64| {
        for x in 0..w as i64 {
            let sx = (x - dx).rem_euclid(w as i64) as usize;
            row[x as usize * 4..x as usize * 4 + 4].copy_from_slice(&src[sx * 4..sx * 4 + 4]);
        }
    };
    if j.block_shift != 0.0 {
        let src = out.clone();
        for by in 0..bh {
            if hash2(by, 1, seed) < 0.3 {
                let dx = ((hash2(by, 2, seed) * 2.0 - 1.0) * j.block_shift).round() as i64;
                for y in by * B..((by + 1) * B).min(h) {
                    let r = (y * w * 4) as usize..((y + 1) * w * 4) as usize;
                    shift_row(&mut (*out)[r.clone()], &(*src)[r], dx);
                }
            }
        }
    }
    let n = bw * bh;
    if j.block_scramble > 0.0 {
        let src = out.clone();
        let pairs = (j.block_scramble / 100.0 * n as f32).ceil() as u32;
        for i in 0..pairs {
            let a = (hash2(i, 3, seed) * n as f32) as u32 % n;
            let b = (hash2(i, 4, seed) * n as f32) as u32 % n;
            let (pa, pb) = (((a % bw) * B, (a / bw) * B), ((b % bw) * B, (b / bw) * B));
            copy_block(&mut out, &src, pa, pb, false);
            copy_block(&mut out, &src, pb, pa, false);
        }
    }
    if j.channel_swap > 0.0 {
        let src = out.clone();
        for i in 0..n {
            if hash2(i, 5, seed) * 100.0 < j.channel_swap {
                let p = ((i % bw) * B, (i / bw) * B);
                copy_block(&mut out, &src, p, p, true);
            }
        }
    }
    if j.interlace > 0.0 {
        let src = out.clone();
        for y in (0..h).step_by(2) {
            if hash2(y, 6, seed) * 100.0 < j.interlace {
                let from = (y + 1).min(h - 1);
                let r = (y * w * 4) as usize..((y + 1) * w * 4) as usize;
                let s = (from * w * 4) as usize..((from + 1) * w * 4) as usize;
                shift_row(&mut (*out)[r], &(*src)[s], 8);
            }
        }
    }
    if j.scanline_offset > 0.0 {
        let src = out.clone();
        for y in 0..h {
            if hash2(y, 7, seed) * 100.0 < j.scanline_offset {
                let dx = (hash2(y, 8, seed) * 16.0).round() as i64 + 1;
                let r = (y * w * 4) as usize..((y + 1) * w * 4) as usize;
                shift_row(&mut (*out)[r.clone()], &(*src)[r], dx);
            }
        }
    }
    out
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    if e1 <= e0 {
        return if x >= e0 { 1.0 } else { 0.0 };
    }
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Glow parameters shared by CPU and GPU: downscale `f`, grid size, threshold,
/// taps of the elliptical kernel `(dx, dy, weight)`, normalisation and gain.
pub struct GlowPlan {
    pub f: u32,
    pub sw: u32,
    pub sh: u32,
    pub t0: f32,
    pub t1: f32,
    pub taps: Vec<(i32, i32, f32)>,
    pub norm: f32,
    pub gain: f32,
}

/// `None` if the glow is off or would change nothing.
pub fn glow_plan(g: &EpsilonGlow, w: u32, h: u32) -> Option<GlowPlan> {
    if !g.enabled || g.intensity == 0.0 || w == 0 || h == 0 {
        return None;
    }
    let (t, s) = (g.threshold / 100.0, g.threshold_smoothing / 100.0);
    let radius = g.radius.clamp(1.0, 200.0 * 16.0);
    let aspect = (g.aspect / 100.0).clamp(0.05, 20.0);
    // The longest semi-axis of the kernel ellipse; the downscale is chosen so it is ≤ 12 cells.
    let reach = radius * aspect.max(1.0);
    let f = (reach / 12.0).ceil().max(1.0) as u32;
    let r = (radius / f as f32).max(0.5);
    let ri = (r * aspect.max(1.0)).ceil() as i32;
    let (sn, cs) = g.direction.to_radians().sin_cos();
    let eps = 0.01 + g.epsilon / 100.0;
    let p = g.falloff.clamp(1.0, 200.0) / 10.0;
    let scale = g.distance_scale.max(1.0) / 150.0 * r;
    let mut taps = Vec::new();
    for dy in -ri..=ri {
        for dx in -ri..=ri {
            let (x, y) = (dx as f32, dy as f32);
            let (u, v) = ((x * cs + y * sn) / aspect, -x * sn + y * cs);
            let d = (u * u + v * v).sqrt();
            if d <= r {
                taps.push((dx, dy, 1.0 / (eps + (d / scale).powf(p))));
            }
        }
    }
    let total: f32 = taps.iter().map(|t| t.2).sum();
    // Radius compensation: the energy does not depend on the radius; without it — normalised to an R=25 kernel.
    let norm = if g.radius_compensation {
        total
    } else {
        total * (25.0 / radius).powi(2)
    };
    Some(GlowPlan {
        f,
        sw: w.div_ceil(f),
        sh: h.div_ceil(f),
        t0: t - s / 2.0,
        t1: t + s / 2.0,
        taps,
        norm,
        gain: g.intensity / 250.0,
    })
}

/// Glow of bright areas: an elliptical kernel `1/(ε + (d/s)^p)` on a reduced copy, screen on
/// top; a negative intensity darkens around them instead.
pub fn epsilon_glow(img: &Image, g: &EpsilonGlow) -> Image {
    let (w, h) = img.dimensions();
    let Some(GlowPlan {
        f,
        sw,
        sh,
        t0,
        t1,
        taps,
        norm,
        gain,
    }) = glow_plan(g, w, h)
    else {
        return img.clone();
    };
    let src = to_f32_buf(img);
    // Bright pixels, downscaled by a box filter f times.
    let small: Vec<[f32; 3]> = (0..sw * sh)
        .into_par_iter()
        .map(|i| {
            let (cx, cy) = (i % sw, i / sw);
            let (mut acc, mut n) = ([0.0f32; 3], 0.0f32);
            for y in cy * f..((cy + 1) * f).min(h) {
                for x in cx * f..((cx + 1) * f).min(w) {
                    let c = src[(y * w + x) as usize];
                    let m = smoothstep(t0, t1, luma(c));
                    for k in 0..3 {
                        acc[k] += c[k] * m;
                    }
                    n += 1.0;
                }
            }
            acc.map(|v| v / n)
        })
        .collect();
    let (swi, shi) = (sw as i32, sh as i32);
    let glow: Vec<[f32; 3]> = (0..swi * shi)
        .into_par_iter()
        .map(|i| {
            let (x, y) = (i % swi, i / swi);
            let mut acc = [0.0f32; 3];
            for &(dx, dy, wt) in &taps {
                let (sx, sy) = (x + dx, y + dy);
                if sx >= 0 && sx < swi && sy >= 0 && sy < shi {
                    let c = small[(sy * swi + sx) as usize];
                    for k in 0..3 {
                        acc[k] += c[k] * wt;
                    }
                }
            }
            acc.map(|v| v / norm)
        })
        .collect();
    // Bilinear upscaling + screen.
    let fs = f as f32;
    let buf: Vec<[f32; 3]> = (0..w * h)
        .into_par_iter()
        .map(|i| {
            let (x, y) = (i % w, i / w);
            let gx = ((x as f32 + 0.5) / fs - 0.5).clamp(0.0, (sw - 1) as f32);
            let gy = ((y as f32 + 0.5) / fs - 0.5).clamp(0.0, (sh - 1) as f32);
            let (x0, y0) = (gx.floor() as u32, gy.floor() as u32);
            let (x1, y1) = ((x0 + 1).min(sw - 1), (y0 + 1).min(sh - 1));
            let (tx, ty) = (gx - x0 as f32, gy - y0 as f32);
            let at = |xx: u32, yy: u32| glow[(yy * sw + xx) as usize];
            let (a, b, c, d) = (at(x0, y0), at(x1, y0), at(x0, y1), at(x1, y1));
            let base = src[i as usize];
            [0, 1, 2].map(|k| {
                let gv = ((a[k] * (1.0 - tx) + b[k] * tx) * (1.0 - ty)
                    + (c[k] * (1.0 - tx) + d[k] * tx) * ty)
                    * gain;
                let gv = gv.clamp(-1.0, 1.0);
                if gv < 0.0 {
                    base[k] * (1.0 + gv)
                } else {
                    base[k] + gv - base[k] * gv
                }
            })
        })
        .collect();
    write_back(img, &buf)
}

pub fn apply_post(img: &Image, p: &PostFx, seed: u64) -> Image {
    apply_post_with(img, p, seed, None)
}

/// Post-processing with the accelerator: each block on the GPU if it worked, otherwise on the CPU.
/// JPEG glitch is always on the CPU (re-encoding and sequential block swaps).
pub fn apply_post_with(
    img: &Image,
    p: &PostFx,
    seed: u64,
    accel: Option<&dyn crate::Accel>,
) -> Image {
    apply_post_at(img, p, seed, accel, 1.0)
}

/// Post-processing on an image `k` times larger than the one the settings were made for:
/// shifts and radii in pixels grow `k` times, the glow keeps its brightness.
pub fn apply_post_at(
    img: &Image,
    p: &PostFx,
    seed: u64,
    accel: Option<&dyn crate::Accel>,
    k: f32,
) -> Image {
    let scaled;
    let p = if k == 1.0 {
        p
    } else {
        let mut q = p.clone();
        q.chromatic.max_displace *= k;
        q.jpeg.block_shift *= k;
        q.glow.radius *= k;
        if !q.glow.radius_compensation {
            // Without compensation the energy grows as radius² — keep it as at 1×.
            q.glow.intensity /= k * k;
        }
        scaled = q;
        &scaled
    };
    let mut out = crate::adjust::apply_adjustments_at(img, &p.adjust, accel, k);
    if p.tint.enabled {
        out = accel
            .and_then(|a| a.tint(&out, &p.tint))
            .unwrap_or_else(|| tint(&out, &p.tint));
    }
    if p.chromatic.enabled {
        out = accel
            .and_then(|a| a.chromatic(&out, &p.chromatic))
            .unwrap_or_else(|| chromatic(&out, &p.chromatic));
    }
    out = jpeg_glitch(&out, &p.jpeg, seed);
    if p.glow.enabled {
        out = accel
            .and_then(|a| a.glow(&out, &p.glow))
            .unwrap_or_else(|| epsilon_glow(&out, &p.glow));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use gc_core::BlendMode;
    use gc_palette::Rgb;
    use image::Rgba;

    fn grad() -> Image {
        Image::from_fn(40, 24, |x, y| {
            Rgba([
                (x * 6) as u8,
                (y * 10) as u8,
                255 - (x * 6) as u8,
                if y == 0 { 90 } else { 255 },
            ])
        })
    }

    #[test]
    fn defaults_and_disabled_are_identity() {
        let g = grad();
        assert_eq!(apply_post(&g, &PostFx::default(), 3), g);
        let mut p = PostFx::default();
        p.tint.opacity = 100.0;
        p.chromatic.max_displace = 10.0;
        p.chromatic.red = 100.0;
        p.jpeg.block_shift = 10.0;
        p.jpeg.quality = 10.0;
        p.glow.radius = 50.0;
        assert_eq!(apply_post(&g, &p, 3), g, "all blocks disabled");
        let enabled_default = PostFx {
            chromatic: Chromatic {
                enabled: true,
                ..Default::default()
            },
            jpeg: JpegGlitch {
                enabled: true,
                ..Default::default()
            },
            ..Default::default()
        };
        assert_eq!(apply_post(&g, &enabled_default, 3), g);
    }

    #[test]
    fn tint_full_normal_paints_color() {
        let t = Tint {
            enabled: true,
            color: Rgb(10, 20, 30),
            blend: BlendMode::Normal,
            opacity: 100.0,
        };
        let r = tint(&grad(), &t);
        assert_eq!(r.get_pixel(5, 5).0, [10, 20, 30, 255]);
        assert_eq!(r.get_pixel(5, 0).0[3], 90);
    }

    #[test]
    fn chromatic_shifts_red_channel() {
        let g = grad();
        let c = Chromatic {
            enabled: true,
            max_displace: 4.0,
            red: 100.0,
            green: 50.0,
            blue: 50.0,
        };
        let r = chromatic(&g, &c);
        assert_eq!(r.get_pixel(10, 5).0[0], g.get_pixel(6, 5).0[0]);
        assert_eq!(r.get_pixel(10, 5).0[1], g.get_pixel(10, 5).0[1]);
        assert_eq!(r.get_pixel(1, 5).0[0], g.get_pixel(0, 5).0[0]);
    }

    #[test]
    fn jpeg_glitch_is_deterministic_and_changes_image() {
        let g = grad();
        let j = JpegGlitch {
            enabled: true,
            block_shift: 6.0,
            block_scramble: 10.0,
            channel_swap: 30.0,
            interlace: 40.0,
            scanline_offset: 20.0,
            quality: 30.0,
        };
        let a = jpeg_glitch(&g, &j, 9);
        assert_eq!(a, jpeg_glitch(&g, &j, 9));
        assert_ne!(a, g);
        assert_ne!(a, jpeg_glitch(&g, &j, 10));
        assert_eq!(a.dimensions(), g.dimensions());
        assert_eq!(a.get_pixel(3, 0).0[3], 90);
    }

    #[test]
    fn glow_only_brightens_and_ignores_black() {
        let g = grad();
        let e = EpsilonGlow {
            enabled: true,
            threshold: 30.0,
            radius: 40.0,
            ..Default::default()
        };
        let r = epsilon_glow(&g, &e);
        assert_ne!(r, g);
        for (a, b) in r.pixels().zip(g.pixels()) {
            assert!((0..3).all(|k| a.0[k] >= b.0[k]));
            assert_eq!(a.0[3], b.0[3]);
        }
        let black = Image::from_pixel(30, 30, Rgba([0, 0, 0, 255]));
        assert_eq!(epsilon_glow(&black, &e), black);
    }
}
