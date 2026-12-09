use gc_core::Image;
use gc_palette::{Palette, Rgb};
use image::Rgba;
use rayon::prelude::*;
use std::collections::HashMap;
use std::hash::Hash;

pub fn luma(c: [f32; 3]) -> f32 {
    0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2]
}

pub fn px_f32(p: &Rgba<u8>) -> [f32; 3] {
    [
        p[0] as f32 / 255.0,
        p[1] as f32 / 255.0,
        p[2] as f32 / 255.0,
    ]
}

pub fn to_f32_buf(img: &Image) -> Vec<[f32; 3]> {
    img.pixels().map(px_f32).collect()
}

/// Deterministic hash noise in [0, 1).
pub fn hash2(x: u32, y: u32, seed: u64) -> f32 {
    let mut h = (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (y as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
        ^ seed.wrapping_mul(0x1656_67B1_9E37_79F9);
    h ^= h >> 33;
    h = h.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    h ^= h >> 33;
    h = h.wrapping_mul(0xC4CE_B9FE_1A85_EC53);
    h ^= h >> 33;
    (h >> 40) as f32 / (1u64 << 24) as f32
}

pub fn value_noise(x: f32, y: f32, seed: u64) -> f32 {
    let (xi, yi) = (x.floor(), y.floor());
    let s = |t: f32| t * t * (3.0 - 2.0 * t);
    let (sx, sy) = (s(x - xi), s(y - yi));
    let g = |dx: i64, dy: i64| hash2((xi as i64 + dx) as u32, (yi as i64 + dy) as u32, seed);
    let a = g(0, 0) + (g(1, 0) - g(0, 0)) * sx;
    let b = g(0, 1) + (g(1, 1) - g(0, 1)) * sx;
    a + (b - a) * sy
}

pub fn fbm(x: f32, y: f32, seed: u64, octaves: u32) -> f32 {
    let (mut sum, mut amp, mut freq, mut norm) = (0.0, 0.5, 1.0, 0.0);
    for o in 0..octaves {
        sum += amp * value_noise(x * freq, y * freq, seed.wrapping_add(o as u64));
        norm += amp;
        amp *= 0.5;
        freq *= 2.0;
    }
    sum / norm
}

/// Averaging in s×s blocks (edge blocks are partial).
pub fn downscale_box(img: &Image, s: u32) -> Image {
    let (w, h) = img.dimensions();
    Image::from_fn(w.div_ceil(s), h.div_ceil(s), |bx, by| {
        let (mut acc, mut n) = ([0u32; 4], 0u32);
        for y in by * s..((by + 1) * s).min(h) {
            for x in bx * s..((bx + 1) * s).min(w) {
                let p = img.get_pixel(x, y);
                for c in 0..4 {
                    acc[c] += p[c] as u32;
                }
                n += 1;
            }
        }
        Rgba(acc.map(|v| ((v + n / 2) / n) as u8))
    })
}

pub fn upscale_nearest(img: &Image, w: u32, h: u32, s: u32) -> Image {
    Image::from_fn(w, h, |x, y| *img.get_pixel(x / s, y / s))
}

/// Shifts RGB by `t` (−1…1, a fraction of the full range).
pub fn shift_luma(img: &mut Image, t: f32) {
    let d = (t * 255.0).round() as i32;
    for p in img.pixels_mut() {
        for c in 0..3 {
            p[c] = (p[c] as i32 + d).clamp(0, 255) as u8;
        }
    }
}

/// A parallel per-pixel map `f(x, y, rgb) -> Rgb`. Alpha is preserved.
pub fn map_pixels(img: &Image, f: impl Fn(u32, u32, [f32; 3]) -> Rgb + Sync) -> Image {
    let w = img.width() as usize;
    let mut out = img.clone();
    out.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
        for x in 0..w {
            let px = &mut row[x * 4..x * 4 + 4];
            let n = f(
                x as u32,
                y as u32,
                [
                    px[0] as f32 / 255.0,
                    px[1] as f32 / 255.0,
                    px[2] as f32 / 255.0,
                ],
            );
            px[0] = n.0;
            px[1] = n.1;
            px[2] = n.2;
        }
    });
    out
}

/// Each pixel gets the colour `map(the cell's average colour)`; the cell is defined by `key`.
/// Alpha is preserved.
pub fn map_cells<K: Hash + Eq + Copy>(
    img: &Image,
    key: impl Fn(u32, u32) -> K,
    map: impl Fn([f32; 3]) -> [u8; 3],
) -> Image {
    let w = img.width();
    let keys: Vec<K> = (0..img.width() * img.height())
        .map(|i| key(i % w, i / w))
        .collect();
    let mut acc: HashMap<K, ([f32; 3], u32)> = HashMap::new();
    for (p, k) in img.pixels().zip(&keys) {
        let e = acc.entry(*k).or_insert(([0.0; 3], 0));
        for (sum, v) in e.0.iter_mut().zip(px_f32(p)) {
            *sum += v;
        }
        e.1 += 1;
    }
    let colors: HashMap<K, [u8; 3]> = acc
        .into_iter()
        .map(|(k, (s, n))| (k, map(s.map(|v| v / n as f32))))
        .collect();
    let mut out = img.clone();
    for (p, k) in out.pixels_mut().zip(&keys) {
        let c = colors[k];
        p[0] = c[0];
        p[1] = c[1];
        p[2] = c[2];
    }
    out
}

/// Cell → the palette colour nearest to its average colour.
pub fn fill_cells<K: Hash + Eq + Copy>(
    img: &Image,
    pal: &Palette,
    key: impl Fn(u32, u32) -> K,
) -> Image {
    map_cells(img, key, |c| {
        let n = pal.nearest(c);
        [n.0, n.1, n.2]
    })
}

/// Cell → its average colour (without a palette).
pub fn mean_cells<K: Hash + Eq + Copy>(img: &Image, key: impl Fn(u32, u32) -> K) -> Image {
    map_cells(img, key, |c| c.map(|v| (v * 255.0).round() as u8))
}

/// The darkest and lightest palette colours.
pub fn darkest_lightest(pal: &Palette) -> (Rgb, Rgb) {
    let mut v = pal.colors.clone();
    v.sort_by(|a, b| a.luma().total_cmp(&b.luma()));
    (v[0], v[v.len() - 1])
}

/// A per-pixel map `f(x, y, rgb) -> [f32;3]`, then the nearest palette colour.
pub fn map_palette(
    img: &Image,
    pal: &Palette,
    f: impl Fn(u32, u32, [f32; 3]) -> [f32; 3] + Sync,
) -> Image {
    map_pixels(img, |x, y, c| pal.nearest(f(x, y, c)))
}

/// The brightness of each pixel (0..1), row-major.
pub fn luma_buf(img: &Image) -> Vec<f32> {
    img.pixels().map(|p| luma(px_f32(p))).collect()
}

/// Sobel gradient magnitude (≈0..1 for sharp edges), borders — clamp.
pub fn sobel(l: &[f32], w: u32, h: u32) -> Vec<f32> {
    let (wi, hi) = (w as i64, h as i64);
    let at = |x: i64, y: i64| l[(y.clamp(0, hi - 1) * wi + x.clamp(0, wi - 1)) as usize];
    (0..wi * hi)
        .map(|i| {
            let (x, y) = (i % wi, i / wi);
            let gx = at(x + 1, y - 1) + 2.0 * at(x + 1, y) + at(x + 1, y + 1)
                - at(x - 1, y - 1)
                - 2.0 * at(x - 1, y)
                - at(x - 1, y + 1);
            let gy = at(x - 1, y + 1) + 2.0 * at(x, y + 1) + at(x + 1, y + 1)
                - at(x - 1, y - 1)
                - 2.0 * at(x, y - 1)
                - at(x + 1, y - 1);
            (gx * gx + gy * gy).sqrt() / 4.0
        })
        .collect()
}

/// A separable box blur of radius `r` (r = 0 — a copy).
pub fn box_blur(l: &[f32], w: u32, h: u32, r: u32) -> Vec<f32> {
    if r == 0 {
        return l.to_vec();
    }
    let (w, h, r) = (w as i64, h as i64, r as i64);
    let pass = |src: &[f32], horizontal: bool| -> Vec<f32> {
        (0..w * h)
            .map(|i| {
                let (x, y) = (i % w, i / w);
                let (mut s, mut n) = (0.0, 0.0);
                for d in -r..=r {
                    let (sx, sy) = if horizontal { (x + d, y) } else { (x, y + d) };
                    if sx >= 0 && sx < w && sy >= 0 && sy < h {
                        s += src[(sy * w + sx) as usize];
                        n += 1.0;
                    }
                }
                s / n
            })
            .collect()
    };
    pass(&pass(l, true), false)
}

/// The radii of three box filters that together approximate a Gaussian with σ (Kutskir).
pub fn gauss_box_radii(sigma: f32) -> [usize; 3] {
    let n = 3.0;
    let w_ideal = (12.0 * sigma * sigma / n + 1.0).sqrt();
    let mut wl = w_ideal.floor() as i64;
    if wl % 2 == 0 {
        wl -= 1;
    }
    let wu = wl + 2;
    let wlf = wl as f32;
    let m = ((12.0 * sigma * sigma - n * wlf * wlf - 4.0 * n * wlf - 3.0 * n) / (-4.0 * wlf - 4.0))
        .round() as i64;
    [0, 1, 2].map(|i| (((if i < m { wl } else { wu }) - 1) / 2).max(0) as usize)
}

/// A running average along rows with "extended" edges (a flat colour stays flat).
fn box_rows(buf: &mut [[f32; 3]], w: usize, r: usize) {
    if r == 0 {
        return;
    }
    buf.par_chunks_mut(w).for_each(|row| {
        let src = row.to_vec();
        let at = |i: i64| src[i.clamp(0, w as i64 - 1) as usize];
        let n = (2 * r + 1) as f32;
        let mut acc = [0.0f32; 3];
        for d in -(r as i64)..=r as i64 {
            let p = at(d);
            for c in 0..3 {
                acc[c] += p[c];
            }
        }
        for (x, out) in row.iter_mut().enumerate() {
            *out = acc.map(|v| v / n);
            let (add, sub) = (at(x as i64 + r as i64 + 1), at(x as i64 - r as i64));
            for c in 0..3 {
                acc[c] += add[c] - sub[c];
            }
        }
    });
}

fn transpose(buf: &[[f32; 3]], w: usize, h: usize) -> Vec<[f32; 3]> {
    let mut out = vec![[0.0; 3]; w * h];
    out.par_chunks_mut(h).enumerate().for_each(|(x, col)| {
        for (y, v) in col.iter_mut().enumerate() {
            *v = buf[y * w + x];
        }
    });
    out
}

/// A Gaussian blur of an RGB buffer (3 box filter passes), σ in pixels.
pub fn gaussian_rgb(buf: &[[f32; 3]], w: u32, h: u32, sigma: f32) -> Vec<[f32; 3]> {
    let (w, h) = (w as usize, h as usize);
    if sigma <= 0.0 || w == 0 || h == 0 {
        return buf.to_vec();
    }
    let radii = gauss_box_radii(sigma);
    let mut b = buf.to_vec();
    for &r in &radii {
        box_rows(&mut b, w, r);
    }
    let mut t = transpose(&b, w, h);
    for &r in &radii {
        box_rows(&mut t, h, r);
    }
    transpose(&t, h, w)
}
