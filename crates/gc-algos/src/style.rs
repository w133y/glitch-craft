//! Layer style: component passes over the accumulated image.
//!
//! The layer shape is a 0..1 alpha plane over the whole frame. Outer components (shadow, outer glow)
//! are drawn under the content (`outer`), the rest over it (`inner`). Distances to the edge — an exact
//! Euclidean distance transform (Felzenszwalb — Huttenlocher) at alpha threshold 0.5,
//! blur — three box filter passes (≈ Gaussian).
use crate::blend::blend_px;
use gc_core::style::{GlowSource, LayerStyle, StrokePosition};
use gc_core::{BlendMode, Fill, Image, Mask};
use gc_palette::Rgb;
use rayon::prelude::*;

type C3 = [f32; 3];

const BIG: f32 = 1e12;

/// A plane of values over the whole frame.
#[derive(Clone)]
pub struct Plane {
    pub w: usize,
    pub h: usize,
    pub v: Vec<f32>,
}

impl Plane {
    pub fn filled(w: usize, h: usize, v: f32) -> Self {
        Self {
            w,
            h,
            v: vec![v; w * h],
        }
    }

    /// The shape from a mask (`None` — the whole frame).
    pub fn from_mask(m: Option<&Mask>, w: u32, h: u32) -> Self {
        let (w, h) = (w as usize, h as usize);
        match m {
            Some(m) if m.width as usize == w && m.height as usize == h => Self {
                w,
                h,
                v: m.data.iter().map(|&a| a as f32 / 255.0).collect(),
            },
            _ => Self::filled(w, h, 1.0),
        }
    }

    fn map(&self, f: impl Fn(f32) -> f32 + Sync) -> Self {
        Self {
            w: self.w,
            h: self.h,
            v: self.v.par_iter().map(|&x| f(x)).collect(),
        }
    }

    fn zip(&self, o: &Plane, f: impl Fn(f32, f32) -> f32 + Sync) -> Self {
        Self {
            w: self.w,
            h: self.h,
            v: self
                .v
                .par_iter()
                .zip(&o.v)
                .map(|(&a, &b)| f(a, b))
                .collect(),
        }
    }

    fn get(&self, x: i64, y: i64) -> f32 {
        if x < 0 || y < 0 || x >= self.w as i64 || y >= self.h as i64 {
            0.0
        } else {
            self.v[y as usize * self.w + x as usize]
        }
    }

    /// A shift by a whole number of pixels (outside the frame — 0).
    fn shifted(&self, dx: f32, dy: f32) -> Self {
        let (dx, dy) = (dx.round() as i64, dy.round() as i64);
        let w = self.w;
        let mut v = vec![0.0; self.v.len()];
        v.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            for (x, o) in row.iter_mut().enumerate() {
                *o = self.get(x as i64 - dx, y as i64 - dy);
            }
        });
        Self { w, h: self.h, v }
    }

    fn transposed(&self) -> Self {
        let (w, h) = (self.w, self.h);
        let mut v = vec![0.0; w * h];
        v.par_chunks_mut(h).enumerate().for_each(|(x, col)| {
            for (y, o) in col.iter_mut().enumerate() {
                *o = self.v[y * w + x];
            }
        });
        Self { w: h, h: w, v }
    }

    fn rows(&mut self, f: impl Fn(&mut [f32]) + Sync + Send) {
        let w = self.w;
        self.v.par_chunks_mut(w).for_each(f);
    }

    /// A blur of "size" `size` px (three box passes; the edge is zeros).
    pub fn blurred(&self, size: f32) -> Self {
        let r = (size / 3.0).round() as usize;
        if r == 0 {
            return self.clone();
        }
        let mut p = self.clone();
        for _ in 0..2 {
            for _ in 0..3 {
                p.rows(|row| box_row(row, r));
            }
            p = p.transposed();
        }
        p
    }
}

fn box_row(row: &mut [f32], r: usize) {
    let n = row.len();
    let mut pre = Vec::with_capacity(n + 1);
    pre.push(0.0f64);
    for &v in row.iter() {
        pre.push(pre.last().expect("non-empty") + v as f64);
    }
    let k = (2 * r + 1) as f64;
    for (i, o) in row.iter_mut().enumerate() {
        let a = i.saturating_sub(r);
        let b = (i + r + 1).min(n);
        *o = ((pre[b] - pre[a]) / k) as f32;
    }
}

/// 1D squared distance to the lower envelope of parabolas (Felzenszwalb — Huttenlocher).
/// Computed in f64: "infinity" (`BIG`) does not swallow q².
fn edt_1d(f: &[f32], out: &mut [f32]) {
    let n = f.len();
    let fd = |i: usize| f[i] as f64;
    let mut v = vec![0usize; n];
    let mut z = vec![0f64; n + 1];
    let mut k = 0usize;
    z[0] = f64::NEG_INFINITY;
    z[1] = f64::INFINITY;
    for q in 1..n {
        let qq = q as f64;
        let mut s;
        loop {
            let p = v[k] as f64;
            s = ((fd(q) + qq * qq) - (fd(v[k]) + p * p)) / (2.0 * (qq - p));
            if s <= z[k] {
                k -= 1;
            } else {
                break;
            }
        }
        k += 1;
        v[k] = q;
        z[k] = s;
        z[k + 1] = f64::INFINITY;
    }
    k = 0;
    for (q, o) in out.iter_mut().enumerate() {
        let qq = q as f64;
        while z[k + 1] < qq {
            k += 1;
        }
        let d = qq - v[k] as f64;
        *o = (d * d + fd(v[k])) as f32;
    }
}

/// The Euclidean distance from each pixel to the nearest pixel with `feature = true`.
pub fn edt(feature: &[bool], w: usize, h: usize) -> Plane {
    let mut p = Plane {
        w,
        h,
        v: feature.iter().map(|&f| if f { 0.0 } else { BIG }).collect(),
    };
    for _ in 0..2 {
        p.rows(|row| {
            let f = row.to_vec();
            edt_1d(&f, row);
        });
        p = p.transposed();
    }
    p.map(f32::sqrt)
}

/// Shape distances: to the shape from outside and to the edge from inside (at threshold 0.5), between pixel
/// centres; the border itself lies half a pixel closer, so the coverage of a band of width `r` is —
/// `r + 1 − d`.
struct Dist {
    out: Plane,
    inn: Plane,
}

impl Dist {
    fn new(a: &Plane) -> Self {
        let inside: Vec<bool> = a.v.iter().map(|&x| x >= 0.5).collect();
        let outside: Vec<bool> = inside.iter().map(|&x| !x).collect();
        // Outside the frame is "outside": a full-frame shape has its edge at the frame edge.
        let (w, h) = (a.w, a.h);
        let mut inn = edt(&outside, w, h);
        inn.v.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            let dy = (y + 1).min(h - y) as f32;
            for (x, v) in row.iter_mut().enumerate() {
                *v = v.min(dy).min((x + 1).min(w - x) as f32);
            }
        });
        Self {
            out: edt(&inside, w, h),
            inn,
        }
    }

    /// Coverage of "the shape grown by `r` px" (with an anti-aliased edge).
    fn dilate(&self, a: &Plane, r: f32) -> Plane {
        if r < 0.5 {
            return a.clone();
        }
        self.out.zip(a, |d, a| (r + 1.0 - d).clamp(0.0, 1.0).max(a))
    }

    /// Coverage of "the shape shrunk by `r` px".
    fn erode(&self, a: &Plane, r: f32) -> Plane {
        if r < 0.5 {
            return a.clone();
        }
        self.inn.zip(a, |d, a| (d - r).clamp(0.0, 1.0).min(a))
    }
}

/// The shadow offset by the light angle (90° — light from above, shadow downwards).
fn offset(angle: f32, distance: f32) -> (f32, f32) {
    let (s, c) = angle.to_radians().sin_cos();
    (-c * distance, s * distance)
}

fn rgb(c: Rgb) -> C3 {
    [c.0 as f32 / 255.0, c.1 as f32 / 255.0, c.2 as f32 / 255.0]
}

pub(crate) fn gradient(stops: &[(f32, Rgb)], t: f32) -> C3 {
    let mut s: Vec<(f32, Rgb)> = stops.to_vec();
    s.sort_by(|a, b| a.0.total_cmp(&b.0));
    let Some(first) = s.first() else {
        return [1.0; 3];
    };
    if t <= first.0 {
        return rgb(first.1);
    }
    for w in s.windows(2) {
        let ((a, ca), (b, cb)) = (w[0], w[1]);
        if t <= b {
            let k = if b > a { (t - a) / (b - a) } else { 1.0 };
            let (ca, cb) = (rgb(ca), rgb(cb));
            return [0, 1, 2].map(|i| ca[i] + (cb[i] - ca[i]) * k);
        }
    }
    rgb(s.last().expect("non-empty").1)
}

/// The component fill colour at parameter `t` 0..1 (always the same for a solid one).
fn fill_at(f: &Fill, t: f32) -> C3 {
    match f {
        Fill::Solid { color } => rgb(*color),
        Fill::Gradient { stops, .. } => gradient(stops, t.clamp(0.0, 1.0)),
    }
}

/// Shape bounds (x0, y0, x1, y1); empty — the whole frame.
fn bbox(a: &Plane) -> (f32, f32, f32, f32) {
    let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
    for y in 0..a.h {
        for x in 0..a.w {
            if a.v[y * a.w + x] > 0.01 {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
        }
    }
    if x0 > x1 {
        return (0.0, 0.0, a.w as f32, a.h as f32);
    }
    (x0 as f32, y0 as f32, x1 as f32 + 1.0, y1 as f32 + 1.0)
}

/// The linear / radial gradient parameter within the bounding box.
pub(crate) fn grad_t(
    b: (f32, f32, f32, f32),
    x: f32,
    y: f32,
    angle: f32,
    radial: bool,
    scale: f32,
) -> f32 {
    let (cx, cy) = ((b.0 + b.2) / 2.0, (b.1 + b.3) / 2.0);
    let (hw, hh) = (((b.2 - b.0) / 2.0).max(1.0), ((b.3 - b.1) / 2.0).max(1.0));
    let (u, v) = ((x - cx) / scale, (y - cy) / scale);
    if radial {
        (u / hw).hypot(v / hh)
    } else {
        // 90° — from bottom to top (as in Photoshop).
        let (s, c) = angle.to_radians().sin_cos();
        let ext = (hw * c).abs() + (hh * s).abs();
        (u * c - v * s) / (2.0 * ext.max(1.0)) + 0.5
    }
}

/// Paint colour `color(x, y)` with alpha `alpha · opacity` in mode `mode` (source-over).
fn paint(
    acc: &mut Image,
    alpha: &Plane,
    opacity: f32,
    mode: BlendMode,
    color: impl Fn(usize, usize) -> C3 + Sync,
) {
    let w = acc.width() as usize;
    acc.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
        for x in 0..w {
            let a_s = alpha.v[y * w + x] * opacity;
            if a_s <= 0.001 {
                continue;
            }
            let b = &mut row[x * 4..x * 4 + 4];
            let a_b = b[3] as f32 / 255.0;
            let cb = [b[0], b[1], b[2]].map(|v| v as f32 / 255.0);
            let cs = color(x, y);
            let bl = blend_px(mode, cb, cs);
            let a_o = a_s + a_b * (1.0 - a_s);
            for i in 0..3 {
                let co = a_s * (1.0 - a_b) * cs[i] + a_s * a_b * bl[i] + (1.0 - a_s) * a_b * cb[i];
                b[i] = ((co / a_o).clamp(0.0, 1.0) * 255.0).round() as u8;
            }
            b[3] = (a_o.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    });
}

/// A pseudo-random number 0..1 for a pixel (shadow noise, glitch bands).
fn hash01(a: u64, b: u64) -> f32 {
    let mut x = a.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ b.wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    x ^= x >> 31;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 29;
    (x >> 40) as f32 / (1u64 << 24) as f32
}

/// Spread + size: a hard grow by `size·spread`, then a blur for the rest.
fn soft_outer(d: &Dist, a: &Plane, spread: f32, size: f32) -> Plane {
    d.dilate(a, size * spread).blurred(size * (1.0 - spread))
}

/// Components under the content: shadow and outer glow. `opacity` — the layer's overall opacity.
pub fn outer(acc: &mut Image, a: &Plane, st: &LayerStyle, opacity: f32) {
    let sh = &st.shadow;
    let og = &st.outer_glow;
    if !sh.enabled && !og.enabled {
        return;
    }
    let d = Dist::new(a);
    if og.enabled {
        let g = soft_outer(&d, a, og.spread, og.size).zip(a, |g, a| g * (1.0 - a));
        let size = og.size.max(1.0);
        let dist = &d.out;
        paint(acc, &g, og.opacity * opacity, og.blend, |x, y| {
            fill_at(&og.fill, dist.v[y * a.w + x] / size)
        });
    }
    if sh.enabled {
        let (dx, dy) = offset(sh.angle, sh.distance);
        let mut s = soft_outer(&d, a, sh.spread, sh.size)
            .shifted(dx, dy)
            .zip(a, |s, a| s * (1.0 - a));
        if sh.noise > 0.0 {
            let w = s.w;
            s.v.par_iter_mut().enumerate().for_each(|(i, v)| {
                let n = hash01((i % w) as u64, (i / w) as u64);
                *v *= 1.0 - sh.noise * n;
            });
        }
        let c = rgb(sh.color);
        paint(acc, &s, sh.opacity * opacity, sh.blend, |_, _| c);
    }
}

/// Components over the content (bottom to top): gradient overlay, colour overlay, inner glow,
/// inner shadow, stroke, emboss, glitch shift.
pub fn inner(acc: &mut Image, a: &Plane, st: &LayerStyle, opacity: f32) {
    let parts = [
        st.gradient_overlay.enabled,
        st.color_overlay.enabled,
        st.inner_glow.enabled,
        st.inner_shadow.enabled,
        st.stroke.enabled,
        st.bevel.enabled,
        st.glitch.enabled,
    ];
    if !parts.iter().any(|&p| p) {
        return;
    }
    let needs_dist =
        st.inner_glow.enabled || st.inner_shadow.enabled || st.stroke.enabled || st.bevel.enabled;
    let d = needs_dist.then(|| Dist::new(a));
    let needs_box = st.gradient_overlay.enabled || st.stroke.enabled;
    let b = if needs_box {
        bbox(a)
    } else {
        (0.0, 0.0, 1.0, 1.0)
    };
    let w = a.w;
    let go = &st.gradient_overlay;
    if go.enabled {
        paint(acc, a, go.opacity * opacity, go.blend, |x, y| {
            let t = grad_t(
                b,
                x as f32 + 0.5,
                y as f32 + 0.5,
                go.angle,
                go.radial,
                go.scale,
            );
            gradient(&go.stops, t.clamp(0.0, 1.0))
        });
    }
    let co = &st.color_overlay;
    if co.enabled {
        let c = rgb(co.color);
        paint(acc, a, co.opacity * opacity, co.blend, |_, _| c);
    }
    let ig = &st.inner_glow;
    if ig.enabled {
        let d = d.as_ref().expect("dist");
        let core = d
            .erode(a, ig.size * ig.spread)
            .blurred(ig.size * (1.0 - ig.spread));
        let g = match ig.source {
            GlowSource::Edge => core.zip(a, |c, a| a * (1.0 - c)),
            GlowSource::Center => core.zip(a, |c, a| a * c),
        };
        let size = ig.size.max(1.0);
        paint(acc, &g, ig.opacity * opacity, ig.blend, |x, y| {
            let t = d.inn.v[y * w + x] / size;
            fill_at(
                &ig.fill,
                if ig.source == GlowSource::Edge {
                    t
                } else {
                    1.0 - t
                },
            )
        });
    }
    let is = &st.inner_shadow;
    if is.enabled {
        let d = d.as_ref().expect("dist");
        let (dx, dy) = offset(is.angle, is.distance);
        let s = d
            .erode(a, is.size * is.spread)
            .blurred(is.size * (1.0 - is.spread))
            .shifted(dx, dy)
            .zip(a, |s, a| a * (1.0 - s));
        let c = rgb(is.color);
        paint(acc, &s, is.opacity * opacity, is.blend, |_, _| c);
    }
    let sk = &st.stroke;
    if sk.enabled && sk.size > 0.0 {
        let d = d.as_ref().expect("dist");
        let r = sk.size;
        let (ro, ri) = match sk.position {
            StrokePosition::Outside => (r, 0.0),
            StrokePosition::Inside => (0.0, r),
            StrokePosition::Center => (r / 2.0, r / 2.0),
        };
        let ring = Plane {
            w,
            h: a.h,
            v: (0..a.v.len())
                .into_par_iter()
                .map(|i| {
                    let av = a.v[i];
                    let out = if ro > 0.0 {
                        (ro + 1.0 - d.out.v[i]).clamp(0.0, 1.0) * (1.0 - av)
                    } else {
                        0.0
                    };
                    let inn = if ri > 0.0 {
                        (ri + 1.0 - d.inn.v[i]).clamp(0.0, 1.0) * av
                    } else {
                        0.0
                    };
                    out + inn
                })
                .collect(),
        };
        let (angle, radial) = match &sk.fill {
            Fill::Gradient { angle, radial, .. } => (*angle, *radial),
            Fill::Solid { .. } => (0.0, false),
        };
        paint(acc, &ring, sk.opacity * opacity, sk.blend, |x, y| {
            let t = grad_t(b, x as f32 + 0.5, y as f32 + 0.5, angle, radial, 1.0);
            fill_at(&sk.fill, t)
        });
    }
    let bv = &st.bevel;
    if bv.enabled && bv.size > 0.0 {
        let d = d.as_ref().expect("dist");
        let size = bv.size;
        let hgt = d
            .inn
            .zip(a, |di, a| (di / size).clamp(0.0, 1.0) * a)
            .blurred((size * 0.5 + bv.soften).max(1.0));
        let (sa, ca) = bv.angle.to_radians().sin_cos();
        let (salt, calt) = bv.altitude.to_radians().sin_cos();
        let light = [calt * ca, -calt * sa, salt];
        let k = size * bv.depth * if bv.up { 1.0 } else { -1.0 };
        let (mut hi, mut lo) = (Plane::filled(w, a.h, 0.0), Plane::filled(w, a.h, 0.0));
        hi.v.par_chunks_mut(w)
            .zip(lo.v.par_chunks_mut(w))
            .enumerate()
            .for_each(|(y, (hr, lr))| {
                for x in 0..w {
                    let av = a.v[y * w + x];
                    if av <= 0.0 {
                        continue;
                    }
                    let (xi, yi) = (x as i64, y as i64);
                    let gx = (hgt.get(xi + 1, yi) - hgt.get(xi - 1, yi)) / 2.0;
                    let gy = (hgt.get(xi, yi + 1) - hgt.get(xi, yi - 1)) / 2.0;
                    let n = [-gx * k, -gy * k, 1.0];
                    let len = (n[0] * n[0] + n[1] * n[1] + 1.0).sqrt();
                    let shade = (n[0] * light[0] + n[1] * light[1] + n[2] * light[2]) / len;
                    if shade > salt {
                        hr[x] = av * ((shade - salt) / (1.0 - salt).max(0.05)).min(1.0);
                    } else {
                        lr[x] = av * ((salt - shade) / salt.max(0.05)).min(1.0);
                    }
                }
            });
        let (ch, cs) = (rgb(bv.highlight), rgb(bv.shadow));
        paint(
            acc,
            &lo,
            bv.shadow_opacity * opacity,
            bv.shadow_blend,
            |_, _| cs,
        );
        paint(
            acc,
            &hi,
            bv.highlight_opacity * opacity,
            bv.highlight_blend,
            |_, _| ch,
        );
    }
    let gl = &st.glitch;
    if gl.enabled && gl.distance > 0.0 {
        // The band offset for each row (bands — random bounds from the seed).
        let h = a.h;
        let row_off: Vec<f32> = (0..h)
            .map(|y| {
                if gl.slices == 0 {
                    return 0.0;
                }
                let band = (y * gl.slices as usize * 2 / h.max(1)) as u64;
                let r = hash01(gl.seed, band);
                if r > 0.5 {
                    (hash01(gl.seed ^ 0xABCD, band) - 0.5) * gl.distance * 2.0
                } else {
                    0.0
                }
            })
            .collect();
        for (sign, color) in [(1.0f32, [1.0, 0.1, 0.3]), (-1.0, [0.0, 1.0, 1.0])] {
            let mut p = Plane::filled(w, h, 0.0);
            p.v.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
                let dx = sign * gl.distance + row_off[y];
                for (x, o) in row.iter_mut().enumerate() {
                    *o = a.get((x as f32 - dx).round() as i64, y as i64);
                }
            });
            paint(acc, &p, gl.opacity * opacity, gl.blend, |_, _| color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn disc(w: usize, h: usize, cx: f32, cy: f32, r: f32) -> Plane {
        let mut p = Plane::filled(w, h, 0.0);
        for y in 0..h {
            for x in 0..w {
                let d = (x as f32 + 0.5 - cx).hypot(y as f32 + 0.5 - cy);
                p.v[y * w + x] = (r - d + 0.5).clamp(0.0, 1.0);
            }
        }
        p
    }

    fn gray(w: u32, h: u32) -> Image {
        Image::from_pixel(w, h, Rgba([128, 128, 128, 255]))
    }

    #[test]
    fn edt_matches_brute_force() {
        let (w, h) = (23, 17);
        let f: Vec<bool> = (0..w * h).map(|i| hash01(7, i as u64) > 0.93).collect();
        let d = edt(&f, w, h);
        for y in 0..h {
            for x in 0..w {
                let want = (0..w * h)
                    .filter(|&i| f[i])
                    .map(|i| {
                        let (fx, fy) = ((i % w) as f32, (i / w) as f32);
                        (fx - x as f32).hypot(fy - y as f32)
                    })
                    .fold(f32::MAX, f32::min);
                assert!((d.v[y * w + x] - want).abs() < 1e-3, "{x},{y}");
            }
        }
    }

    #[test]
    fn shadow_falls_away_from_light() {
        let a = disc(64, 64, 32.0, 32.0, 10.0);
        let mut img = gray(64, 64);
        let mut st = LayerStyle::default();
        st.shadow.enabled = true;
        st.shadow.angle = 135.0;
        st.shadow.distance = 8.0;
        st.shadow.size = 2.0;
        outer(&mut img, &a, &st, 1.0);
        // Light from the top left → shadow to the bottom right, nothing at the top left.
        assert!(img.get_pixel(45, 45)[0] < 100);
        assert_eq!(img.get_pixel(19, 19)[0], 128);
        // Under the shape the shadow is knocked out.
        assert_eq!(img.get_pixel(32, 32)[0], 128);
    }

    #[test]
    fn stroke_outside_ring_and_overlay_inside() {
        let a = disc(64, 64, 32.0, 32.0, 12.0);
        let mut st = LayerStyle::default();
        st.stroke.enabled = true;
        st.stroke.size = 4.0;
        st.stroke.fill = Fill::Solid {
            color: Rgb(255, 0, 0),
        };
        let mut img = gray(64, 64);
        inner(&mut img, &a, &st, 1.0);
        assert_eq!(img.get_pixel(32 + 14, 32).0, [255, 0, 0, 255], "in ring");
        assert_eq!(img.get_pixel(32 + 18, 32)[0], 128, "beyond ring");
        assert_eq!(img.get_pixel(32, 32)[0], 128, "inside untouched");
        let mut st = LayerStyle::default();
        st.color_overlay.enabled = true;
        st.color_overlay.color = Rgb(0, 255, 0);
        let mut img = gray(64, 64);
        inner(&mut img, &a, &st, 1.0);
        assert_eq!(img.get_pixel(32, 32).0, [0, 255, 0, 255]);
        assert_eq!(img.get_pixel(2, 2)[0], 128);
    }

    #[test]
    fn outer_glow_stays_outside_and_bevel_lights_its_side() {
        let a = disc(64, 64, 32.0, 32.0, 12.0);
        let mut st = LayerStyle::default();
        st.outer_glow.enabled = true;
        let mut img = gray(64, 64);
        outer(&mut img, &a, &st, 1.0);
        assert_eq!(img.get_pixel(32, 32)[0], 128);
        assert!(img.get_pixel(32 + 15, 32)[0] > 140);
        let mut st = LayerStyle::default();
        st.bevel.enabled = true;
        st.bevel.angle = 180.0; // light from the left
        let mut img = gray(64, 64);
        inner(&mut img, &a, &st, 1.0);
        let left = img.get_pixel(32 - 10, 32)[0];
        let right = img.get_pixel(32 + 10, 32)[0];
        assert!(left > 128 && right < 128, "{left} {right}");
    }
}
