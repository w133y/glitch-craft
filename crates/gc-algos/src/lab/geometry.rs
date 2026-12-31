//! Geometry: drawings built on the structure of the picture — nodes on its contours and
//! their links, drafting marks and chains of circles, an editorial grid, a colour curtain
//! pulled from the edges, pixel memory, contour lines and circle packing.
//! Own algorithms; lengths are `px` sliders or parts of the frame, so the export matches.
use super::{
    Src, TAU, blur1, c3, contrast, gradient, luma, luma_of, mix3, pct, ramp, ramp_colors, render,
    slope,
};
use crate::util::hash2;
use crate::{Category, Effect, EffectCtx, EffectMeta, Features};
use gc_core::params::{dropdown, slider, toggle};
use gc_core::{Image, ParamMap};
use rayon::prelude::*;

const PAL: Features = Features {
    palette: true,
    depth: false,
    dpi: false,
    lum: false,
};

const INKS: &[&str] = &["white", "black", "palette", "image"];
const BACKS: &[&str] = &["photo", "dim", "dark", "light", "mono"];

fn too_small(img: &Image) -> bool {
    img.width() < 2 || img.height() < 2
}

#[inline]
fn h1(i: u32, seed: u64, salt: u64) -> f32 {
    hash2(i, i.wrapping_mul(7) ^ 0x51, seed ^ salt)
}

/// The backdrop under the drawing.
fn backdrop(mode: &str, s: [f32; 3]) -> [f32; 3] {
    match mode {
        "dim" => s.map(|c| c * 0.3),
        "dark" => c3(12, 12, 15),
        "light" => c3(242, 239, 232),
        "mono" => [contrast(luma(s), 0.62) * 0.85; 3],
        _ => s,
    }
}

/// A light, saturated version of a photo colour (so ink taken from the image reads).
fn vivid(c: [f32; 3]) -> [f32; 3] {
    let m = c[0].max(c[1]).max(c[2]).max(1e-3);
    let l = luma(c);
    let lift = (0.85 / m).min(3.0);
    let v = c.map(|x| (x * lift).min(1.0));
    mix3(v, [l.max(0.6); 3], 0.12)
}

/// The ink colour: `t` — how strong the feature is (0…1).
fn ink(mode: &str, cols: &[[f32; 3]], t: f32, photo: [f32; 3]) -> [f32; 3] {
    match mode {
        "black" => c3(14, 14, 16),
        "palette" => ramp(cols, 0.35 + 0.65 * t.clamp(0.0, 1.0)),
        "image" => vivid(photo),
        _ => [1.0; 3],
    }
}

// ---------------------------------------------------------------- the pen

/// A dash pattern along a line: `period` in px, the drawn part `duty` (1 — solid), and
/// the shift along the line.
#[derive(Clone, Copy)]
struct Dash {
    period: f32,
    duty: f32,
    shift: f32,
}

const SOLID: Dash = Dash {
    period: 0.0,
    duty: 1.0,
    shift: 0.0,
};

impl Dash {
    #[inline]
    fn on(&self, s: f32) -> bool {
        self.duty >= 0.999
            || self.period <= 0.0
            || ((s + self.shift) / self.period).rem_euclid(1.0) < self.duty
    }
}

/// Antialiased vector drawing over the picture: premultiplied colour and coverage.
struct Pen {
    w: i32,
    h: i32,
    px: Vec<[f32; 4]>,
}

impl Pen {
    fn new(w: usize, h: usize) -> Self {
        Self {
            w: w as i32,
            h: h as i32,
            px: vec![[0.0; 4]; w * h],
        }
    }

    #[inline]
    fn put(&mut self, x: i32, y: i32, c: [f32; 3], a: f32) {
        if a <= 0.003 || x < 0 || y < 0 || x >= self.w || y >= self.h {
            return;
        }
        let p = &mut self.px[(y * self.w + x) as usize];
        let a = a.min(1.0);
        for i in 0..3 {
            p[i] = c[i] * a + p[i] * (1.0 - a);
        }
        p[3] = a + p[3] * (1.0 - a);
    }

    /// Coverage of a stroke `r` px half-wide at distance `d` from its centre line; strokes
    /// thinner than a pixel fade instead of breaking up.
    #[inline]
    fn cover(r: f32, d: f32) -> f32 {
        let rr = r.max(0.5);
        (rr + 0.5 - d).clamp(0.0, 1.0) * (r / rr)
    }

    /// A straight stroke from `a` to `b`, `wd` px wide.
    fn line(&mut self, a: (f32, f32), b: (f32, f32), wd: f32, c: [f32; 3], o: f32, dash: Dash) {
        let r = wd * 0.5;
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len2 = dx * dx + dy * dy;
        let len = len2.sqrt();
        let pad = r.max(0.5) + 1.0;
        let bx0 = ((a.0.min(b.0) - pad).floor() as i32).max(0);
        let bx1 = ((a.0.max(b.0) + pad).ceil() as i32).min(self.w - 1);
        let by0 = ((a.1.min(b.1) - pad).floor() as i32).max(0);
        let by1 = ((a.1.max(b.1) + pad).ceil() as i32).min(self.h - 1);
        if bx0 > bx1 || by0 > by1 {
            return;
        }
        let mut px = |x: i32, y: i32| {
            let (qx, qy) = (x as f32 + 0.5 - a.0, y as f32 + 0.5 - a.1);
            let t = if len2 > 1e-6 {
                ((qx * dx + qy * dy) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            if !dash.on(t * len) {
                return;
            }
            let (ex, ey) = (qx - dx * t, qy - dy * t);
            let cov = Self::cover(r, (ex * ex + ey * ey).sqrt());
            self.put(x, y, c, cov * o);
        };
        if dy.abs() > dx.abs() {
            let half = pad * len / dy.abs();
            for y in by0..=by1 {
                let xc = a.0 + dx * ((y as f32 + 0.5 - a.1) / dy);
                let xs = ((xc - half).floor() as i32).max(bx0);
                let xe = ((xc + half).ceil() as i32).min(bx1);
                for x in xs..=xe {
                    px(x, y);
                }
            }
        } else if dx.abs() > 1e-6 {
            let half = pad * len / dx.abs();
            for x in bx0..=bx1 {
                let yc = a.1 + dy * ((x as f32 + 0.5 - a.0) / dx);
                let ys = ((yc - half).floor() as i32).max(by0);
                let ye = ((yc + half).ceil() as i32).min(by1);
                for y in ys..=ye {
                    px(x, y);
                }
            }
        } else {
            for y in by0..=by1 {
                for x in bx0..=bx1 {
                    px(x, y);
                }
            }
        }
    }

    /// A polyline through `pts`.
    fn path(&mut self, pts: &[(f32, f32)], wd: f32, c: [f32; 3], o: f32, dash: Dash) {
        for s in pts.windows(2) {
            self.line(s[0], s[1], wd, c, o, dash);
        }
    }

    /// Row spans of an annulus `ri…ro` around `(cx, cy)`: calls `f(x, y)` once per pixel.
    fn annulus(&self, cx: f32, cy: f32, ri: f32, ro: f32, mut f: impl FnMut(i32, i32)) {
        let y0 = ((cy - ro).floor() as i32).max(0);
        let y1 = ((cy + ro).ceil() as i32).min(self.h - 1);
        for y in y0..=y1 {
            let dy = y as f32 + 0.5 - cy;
            let xo = (ro * ro - dy * dy).max(0.0).sqrt();
            let xi = if ri > 0.0 && dy.abs() < ri {
                (ri * ri - dy * dy).sqrt()
            } else {
                0.0
            };
            let l0 = ((cx - xo).floor() as i32).max(0);
            let l1 = ((cx - xi).floor() as i32).min(self.w - 1);
            for x in l0..=l1 {
                f(x, y);
            }
            let r0 = ((cx + xi).floor() as i32).max(l1 + 1).max(0);
            let r1 = ((cx + xo).ceil() as i32).min(self.w - 1);
            for x in r0..=r1 {
                f(x, y);
            }
        }
    }

    /// A circle outline; `arc` — `(start, span)` in radians to draw only a part.
    #[allow(clippy::too_many_arguments)]
    fn ring(
        &mut self,
        cx: f32,
        cy: f32,
        rad: f32,
        wd: f32,
        c: [f32; 3],
        o: f32,
        arc: Option<(f32, f32)>,
    ) {
        if rad <= 0.0 || cx + rad < -2.0 || cy + rad < -2.0 {
            return;
        }
        let r = wd * 0.5;
        let pad = r.max(0.5) + 1.0;
        let mut hits = Vec::new();
        self.annulus(cx, cy, (rad - pad).max(0.0), rad + pad, |x, y| {
            hits.push((x, y))
        });
        for (x, y) in hits {
            let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
            if let Some((a0, span)) = arc
                && (dy.atan2(dx) - a0).rem_euclid(TAU) > span
            {
                continue;
            }
            let d = ((dx * dx + dy * dy).sqrt() - rad).abs();
            self.put(x, y, c, Self::cover(r, d) * o);
        }
    }

    /// A filled circle.
    fn disc(&mut self, cx: f32, cy: f32, rad: f32, c: [f32; 3], o: f32) {
        if rad <= 0.0 {
            return;
        }
        let mut hits = Vec::new();
        self.annulus(cx, cy, 0.0, rad + 1.0, |x, y| hits.push((x, y)));
        for (x, y) in hits {
            let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
            let d = (dx * dx + dy * dy).sqrt();
            let cov = if rad < 0.5 {
                (1.0 - d).clamp(0.0, 1.0) * rad * 2.0
            } else {
                (rad + 0.5 - d).clamp(0.0, 1.0)
            };
            self.put(x, y, c, cov * o);
        }
    }

    /// A square of half-size `m` turned by `ang`, as an outline.
    #[allow(clippy::too_many_arguments)]
    fn square(&mut self, x: f32, y: f32, m: f32, ang: f32, wd: f32, c: [f32; 3], o: f32) {
        let (s, k) = ang.sin_cos();
        let pt = |u: f32, v: f32| (x + u * k - v * s, y + u * s + v * k);
        let p = [pt(-m, -m), pt(m, -m), pt(m, m), pt(-m, m), pt(-m, -m)];
        self.path(&p, wd, c, o, SOLID);
    }

    /// Corner brackets of a square of half-size `m` turned by `ang`.
    #[allow(clippy::too_many_arguments)]
    fn brackets(&mut self, x: f32, y: f32, m: f32, ang: f32, wd: f32, c: [f32; 3], o: f32) {
        let (s, k) = ang.sin_cos();
        let pt = |u: f32, v: f32| (x + u * k - v * s, y + u * s + v * k);
        let l = m * 0.55;
        for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let (cu, cv) = (sx * m, sy * m);
            let p = [pt(cu - sx * l, cv), pt(cu, cv), pt(cu, cv - sy * l)];
            self.path(&p, wd, c, o, SOLID);
        }
    }

    /// A plus turned by `ang`, arms `m` long, with a hole `gap` in the middle.
    #[allow(clippy::too_many_arguments)]
    fn cross(&mut self, x: f32, y: f32, m: f32, gap: f32, ang: f32, wd: f32, c: [f32; 3], o: f32) {
        for k in 0..4 {
            let a = ang + k as f32 * TAU / 4.0;
            let (s, co) = a.sin_cos();
            self.line(
                (x + co * gap, y + s * gap),
                (x + co * m, y + s * m),
                wd,
                c,
                o,
                SOLID,
            );
        }
    }

    /// The colour over `base` at pixel `i`.
    #[inline]
    fn over(&self, base: [f32; 3], i: usize) -> [f32; 3] {
        let p = self.px[i];
        [
            base[0] * (1.0 - p[3]) + p[0],
            base[1] * (1.0 - p[3]) + p[1],
            base[2] * (1.0 - p[3]) + p[2],
        ]
    }
}

// ---------------------------------------------------------------- structure

/// The edge field: strength (≈1 on strong edges, the same at any resolution) and the
/// gradient direction.
struct Field {
    w: usize,
    h: usize,
    mag: Vec<f32>,
    g: Vec<(f32, f32)>,
}

impl Field {
    fn new(src: &Src, ctx: &EffectCtx, soft: f32) -> Self {
        Self::build(src, soft * ctx.scale, ctx.scale)
    }

    /// Blur by `sigma` px, slopes as at `k` times smaller.
    fn build(src: &Src, sigma: f32, k: f32) -> Self {
        let (w, h) = (src.w, src.h);
        let l = blur1(&luma_of(src), w, h, sigma);
        let g = slope(&l, w, h, k);
        let mut mag: Vec<f32> = g
            .par_iter()
            .map(|v| (v.0 * v.0 + v.1 * v.1).sqrt())
            .collect();
        let mut s: Vec<f32> = mag.iter().step_by(3).copied().collect();
        s.sort_by(f32::total_cmp);
        let top = s[(s.len() * 985 / 1000).min(s.len() - 1)].max(1e-3);
        mag.par_iter_mut().for_each(|m| *m /= top);
        Self { w, h, mag, g }
    }

    /// Edge density: the blurred strength, `sigma` px.
    fn density(&self, sigma: f32) -> Vec<f32> {
        let m: Vec<f32> = self.mag.iter().map(|v| v.min(1.0)).collect();
        blur1(&m, self.w, self.h, sigma)
    }
}

/// The structure of the picture at a fixed working size (the short side 256 px), so that
/// layout choices are the same in the preview and in a large export.
struct Coarse {
    f: Field,
    kx: f32,
    ky: f32,
}

impl Coarse {
    const SIDE: f32 = 256.0;

    fn new(img: &Image, soft: f32) -> Self {
        let (w, h) = img.dimensions();
        let k = w.min(h) as f32 / Self::SIDE;
        let cw = ((w as f32 / k).round() as u32).max(2);
        let ch = ((h as f32 / k).round() as u32).max(2);
        let small = image::imageops::resize(img, cw, ch, image::imageops::FilterType::Triangle);
        Self {
            f: Field::build(&Src::new(&small), soft, 1.0),
            kx: w as f32 / cw as f32,
            ky: h as f32 / ch as f32,
        }
    }

    /// Nodes in full-size pixels; `cell` — in full-size pixels too.
    fn nodes(&self, cell: f32, thr: f32, cap: usize) -> Vec<Node> {
        let mut v = nodes(&self.f, cell / self.kx, thr, cap);
        for n in v.iter_mut() {
            n.x *= self.kx;
            n.y *= self.ky;
        }
        v
    }

    /// A full-size rectangle in working pixels.
    fn rect(&self, r: &Rect) -> Rect {
        Rect {
            x0: r.x0 / self.kx,
            y0: r.y0 / self.ky,
            x1: r.x1 / self.kx,
            y1: r.y1 / self.ky,
        }
    }
}

#[derive(Clone, Copy)]
struct Node {
    x: f32,
    y: f32,
    /// Strength 0…1.
    s: f32,
    /// The direction along the contour (radians).
    ang: f32,
}

/// The strongest edge point of each `cell`×`cell` square, if it passes `thr`; strongest first.
fn nodes(f: &Field, cell: f32, thr: f32, cap: usize) -> Vec<Node> {
    let cell = cell.max(2.0);
    let cw = (f.w as f32 / cell).ceil() as usize;
    let ch = (f.h as f32 / cell).ceil() as usize;
    let mut v: Vec<Node> = (0..cw * ch)
        .into_par_iter()
        .filter_map(|ci| {
            let (cx, cy) = (ci % cw, ci / cw);
            let x0 = (cx as f32 * cell) as usize;
            let x1 = (((cx + 1) as f32 * cell) as usize).min(f.w);
            let y0 = (cy as f32 * cell) as usize;
            let y1 = (((cy + 1) as f32 * cell) as usize).min(f.h);
            let mut best = (0.0f32, 0usize);
            for y in y0..y1 {
                for x in x0..x1 {
                    let i = y * f.w + x;
                    if f.mag[i] > best.0 {
                        best = (f.mag[i], i);
                    }
                }
            }
            (best.0 >= thr).then(|| {
                let (gx, gy) = f.g[best.1];
                Node {
                    x: (best.1 % f.w) as f32 + 0.5,
                    y: (best.1 / f.w) as f32 + 0.5,
                    s: best.0.min(1.0),
                    ang: gy.atan2(gx) + TAU / 4.0,
                }
            })
        })
        .collect();
    // Coarse steps of strength, ties in reading order: tiny differences between renders
    // do not reorder the nodes.
    let q = |s: f32| (s * 32.0) as i32;
    v.sort_by_key(|n| std::cmp::Reverse(q(n.s)));
    v.truncate(cap);
    v
}

/// The indices of the strongest nodes at least `gap` px apart (at most `n`).
fn spread_idx(ns: &[Node], gap: f32, n: usize) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::new();
    for (i, a) in ns.iter().enumerate() {
        if out.len() >= n {
            break;
        }
        if out
            .iter()
            .all(|&j| (a.x - ns[j].x).powi(2) + (a.y - ns[j].y).powi(2) >= gap * gap)
        {
            out.push(i);
        }
    }
    out
}

/// Up to `n` strong nodes spread over the frame: the strongest first, then each next one
/// as far from the chosen as possible (weighted by strength), never closer than `gap`.
fn spread_far(ns: &[Node], gap: f32, n: usize) -> Vec<Node> {
    let pool: Vec<Node> = ns
        .iter()
        .filter(|a| a.s >= ns.first().map_or(0.0, |b| b.s) * 0.3)
        .copied()
        .collect();
    let mut out: Vec<Node> = Vec::new();
    let mut dist = vec![f32::MAX; pool.len()];
    while out.len() < n {
        let pick = pool
            .iter()
            .enumerate()
            .filter(|(i, _)| dist[*i] >= gap)
            .map(|(i, a)| (dist[i].min(1e6) * (0.4 + a.s), i))
            .max_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)));
        let Some((_, i)) = pick else { break };
        let c = pool[i];
        out.push(c);
        for (d, a) in dist.iter_mut().zip(&pool) {
            *d = d.min((a.x - c.x).hypot(a.y - c.y));
        }
    }
    out
}

/// A uniform grid of node indices for neighbour queries.
struct Buckets {
    cell: f32,
    cw: usize,
    ch: usize,
    b: Vec<Vec<usize>>,
}

impl Buckets {
    fn new(ns: &[Node], cell: f32, w: usize, h: usize) -> Self {
        let cell = cell.max(1.0);
        let cw = (w as f32 / cell).ceil().max(1.0) as usize;
        let ch = (h as f32 / cell).ceil().max(1.0) as usize;
        let mut b = vec![Vec::new(); cw * ch];
        for (i, n) in ns.iter().enumerate() {
            let (x, y) = ((n.x / cell) as usize, (n.y / cell) as usize);
            b[y.min(ch - 1) * cw + x.min(cw - 1)].push(i);
        }
        Self { cell, cw, ch, b }
    }

    /// Indices within `r` of node `i`, nearest first.
    fn near(&self, ns: &[Node], i: usize, r: f32) -> Vec<(f32, usize)> {
        let a = ns[i];
        let k = (r / self.cell).ceil() as i64;
        let (bx, by) = ((a.x / self.cell) as i64, (a.y / self.cell) as i64);
        let mut v = Vec::new();
        for y in (by - k).max(0)..=(by + k).min(self.ch as i64 - 1) {
            for x in (bx - k).max(0)..=(bx + k).min(self.cw as i64 - 1) {
                for &j in &self.b[y as usize * self.cw + x as usize] {
                    if j != i {
                        let d = ((ns[j].x - a.x).powi(2) + (ns[j].y - a.y).powi(2)).sqrt();
                        if d <= r {
                            v.push((d, j));
                        }
                    }
                }
            }
        }
        v.sort_by(|p, q| p.0.total_cmp(&q.0).then(p.1.cmp(&q.1)));
        v
    }
}

/// Delaunay triangulation (Bowyer–Watson); returns the edges.
fn delaunay(pts: &[(f32, f32)]) -> Vec<(usize, usize)> {
    let n = pts.len();
    if n < 3 {
        return if n == 2 { vec![(0, 1)] } else { Vec::new() };
    }
    let mut p: Vec<(f64, f64)> = pts
        .iter()
        .enumerate()
        .map(|(i, &(x, y))| {
            let j = hash2(i as u32, 3, 77) as f64 * 1e-3;
            (x as f64 + j, y as f64 - j)
        })
        .collect();
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for &(x, y) in &p {
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x);
        y1 = y1.max(y);
    }
    let d = (x1 - x0).max(y1 - y0).max(1.0) * 20.0;
    let (mx, my) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    p.push((mx - d, my - d));
    p.push((mx + d, my - d));
    p.push((mx, my + d));
    let circ = |a: usize, b: usize, c: usize, p: &[(f64, f64)]| {
        let (ax, ay) = p[a];
        let (bx, by) = p[b];
        let (cx, cy) = p[c];
        let dd = 2.0 * (ax * (by - cy) + bx * (cy - ay) + cx * (ay - by));
        if dd.abs() < 1e-12 {
            return (0.0, 0.0, f64::MAX);
        }
        let (a2, b2, c2) = (ax * ax + ay * ay, bx * bx + by * by, cx * cx + cy * cy);
        let ux = (a2 * (by - cy) + b2 * (cy - ay) + c2 * (ay - by)) / dd;
        let uy = (a2 * (cx - bx) + b2 * (ax - cx) + c2 * (bx - ax)) / dd;
        (ux, uy, (ax - ux).powi(2) + (ay - uy).powi(2))
    };
    let mut tris = vec![{
        let (ux, uy, r2) = circ(n, n + 1, n + 2, &p);
        ([n, n + 1, n + 2], ux, uy, r2)
    }];
    let mut edges: Vec<(usize, usize)> = Vec::new();
    for i in 0..n {
        let (px, py) = p[i];
        edges.clear();
        tris.retain(|t| {
            let inside = (px - t.1).powi(2) + (py - t.2).powi(2) < t.3;
            if inside {
                let [a, b, c] = t.0;
                for (u, v) in [(a, b), (b, c), (c, a)] {
                    edges.push((u.min(v), u.max(v)));
                }
            }
            !inside
        });
        edges.sort_unstable();
        let mut k = 0;
        while k < edges.len() {
            let e = edges[k];
            let mut m = k + 1;
            while m < edges.len() && edges[m] == e {
                m += 1;
            }
            if m - k == 1 {
                let (ux, uy, r2) = circ(e.0, e.1, i, &p);
                tris.push(([e.0, e.1, i], ux, uy, r2));
            }
            k = m;
        }
    }
    let mut out: Vec<(usize, usize)> = tris
        .iter()
        .flat_map(|t| {
            let [a, b, c] = t.0;
            [(a, b), (b, c), (c, a)]
        })
        .filter(|&(a, b)| a < n && b < n)
        .map(|(a, b)| (a.min(b), a.max(b)))
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

fn dedup(mut v: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    for e in v.iter_mut() {
        *e = (e.0.min(e.1), e.0.max(e.1));
    }
    v.sort_unstable();
    v.dedup();
    v
}

// ---------------------------------------------------------------- contour nodes

pub struct ContourNodes;

static NODES_META: EffectMeta = EffectMeta {
    id: "contour-nodes",
    name: "Contour Nodes",
    category: Category::Geometry,
    description: "Finds key points on the contours of the picture, marks them with small \
                  shapes and links them into a mesh, chains or a circuit.",
    features: PAL,
    controls: &[
        slider("spacing", "Spacing", 6.0, 120.0, 1.0, 22.0).px(),
        slider("threshold", "Threshold", 0.0, 100.0, 1.0, 25.0),
        dropdown(
            "links",
            "Links",
            &["mesh", "nearest", "chain", "circuit", "radial", "none"],
            "mesh",
        ),
        slider("reach", "Reach", 0.0, 100.0, 1.0, 35.0),
        dropdown(
            "marks",
            "Marks",
            &[
                "mixed", "circle", "square", "diamond", "cross", "bracket", "dot", "none",
            ],
            "mixed",
        ),
        slider("markSize", "Mark Size", 1.0, 40.0, 0.5, 4.0).px(),
        slider("line", "Line Width", 0.25, 6.0, 0.25, 1.0)
            .within(0.1, 30.0)
            .px(),
        slider("dash", "Dashes", 0.0, 100.0, 1.0, 0.0),
        dropdown("ink", "Ink", INKS, "white"),
        dropdown("background", "Background", BACKS, "dim"),
    ],
};

impl Effect for ContourNodes {
    fn meta(&self) -> &EffectMeta {
        &NODES_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let src = Src::new(img);
        let (w, h) = (src.w, src.h);
        let f = Field::new(&src, ctx, 1.2);
        let spacing = (p.num("spacing") as f32).max(2.0);
        let thr = 0.06 + pct(p, "threshold") * 0.6;
        let ns = nodes(&f, spacing, thr, 3000);
        // Taken apart into objects: each node moved (its links follow), its mark resized, or
        // hidden with its links. `ids` — the nodes' own numbers, `grow` — their marks' sizes.
        let mut ids: Vec<u32> = (0..ns.len() as u32).collect();
        let mut grow = vec![1.0f32; ns.len()];
        let ns = if crate::pieces::active(ctx) {
            let (wf, hf) = (w as f32, h as f32);
            let msize = p.num("markSize") as f32;
            let mut kept = Vec::new();
            (ids, grow) = (Vec::new(), Vec::new());
            for (i, mut n) in ns.into_iter().enumerate() {
                let Some(m) = ctx.object(i as u32, wf, hf) else {
                    continue;
                };
                n.x += m.dx;
                n.y += m.dy;
                let r = (msize * (0.6 + 0.7 * n.s)).max(spacing * 0.4) * m.scale;
                ctx.mark(i as u32, n.x, n.y, r);
                ids.push(i as u32);
                grow.push(m.scale);
                kept.push(n);
            }
            if ctx.probe.is_some() {
                return img.clone();
            }
            kept
        } else {
            ns
        };
        let reach = spacing * (1.15 + pct(p, "reach") * 3.0);
        let lw = p.num("line") as f32;
        let msize = p.num("markSize") as f32;
        let dashv = pct(p, "dash");
        let cols = ramp_colors(ctx.palette);
        let mode = p.text("ink");
        let heroes = spread_idx(&ns, reach * 1.5, (ns.len() / 25).max(3));
        let photo = |x: f32, y: f32| {
            let s = src.sample(x, y);
            [s[0], s[1], s[2]]
        };
        let col = |n: &Node| ink(mode, &cols, n.s, photo(n.x, n.y));
        let bk = Buckets::new(&ns, reach, w, h);
        let near = |k: usize| -> Vec<(usize, usize)> {
            (0..ns.len())
                .flat_map(|i| {
                    bk.near(&ns, i, reach)
                        .into_iter()
                        .take(k)
                        .map(move |(_, j)| (i, j))
                })
                .collect()
        };
        let links = match p.text("links") {
            "mesh" => {
                let pts: Vec<_> = ns.iter().map(|n| (n.x, n.y)).collect();
                delaunay(&pts)
                    .into_iter()
                    .filter(|&(a, b)| (ns[a].x - ns[b].x).hypot(ns[a].y - ns[b].y) <= reach)
                    .collect()
            }
            "nearest" => dedup(near(2)),
            "circuit" => dedup(near(2)),
            "chain" => {
                let mut v = Vec::new();
                for i in 0..ns.len() {
                    let (tx, ty) = (ns[i].ang.cos(), ns[i].ang.sin());
                    for side in [1.0f32, -1.0] {
                        if let Some((_, j)) = bk.near(&ns, i, reach).into_iter().find(|&(d, j)| {
                            let (ux, uy) = ((ns[j].x - ns[i].x) / d, (ns[j].y - ns[i].y) / d);
                            (ux * tx + uy * ty) * side > 0.75
                        }) {
                            v.push((i, j));
                        }
                    }
                }
                dedup(v)
            }
            "radial" => {
                let mut v = Vec::new();
                for (i, n) in ns.iter().enumerate() {
                    let best = heroes
                        .iter()
                        .map(|&k| ((ns[k].x - n.x).hypot(ns[k].y - n.y), k))
                        .min_by(|a, b| a.0.total_cmp(&b.0));
                    if let Some((d, k)) = best
                        && d > 0.5
                        && d <= reach * 3.0
                    {
                        v.push((i, k));
                    }
                }
                dedup(v)
            }
            _ => Vec::new(),
        };
        let (period, duty) = ((3.0 * lw + spacing * 0.35).max(2.0), 1.0 - dashv * 0.75);
        let dash = Dash {
            period,
            duty,
            shift: -ctx.phase * period,
        };
        let mut pen = Pen::new(w, h);
        let circuit = p.text("links") == "circuit";
        for &(a, b) in &links {
            let na = ns[a];
            let nb = ns[b];
            let s = (na.s + nb.s) * 0.5;
            let c = ink(
                mode,
                &cols,
                s,
                photo((na.x + nb.x) * 0.5, (na.y + nb.y) * 0.5),
            );
            let o = 0.35 + 0.5 * s;
            if circuit {
                let corner = if h1((a * 31 + b) as u32, ctx.seed, 9) < 0.5 {
                    (nb.x, na.y)
                } else {
                    (na.x, nb.y)
                };
                pen.path(&[(na.x, na.y), corner, (nb.x, nb.y)], lw, c, o, dash);
            } else {
                pen.line((na.x, na.y), (nb.x, nb.y), lw, c, o, dash);
            }
        }
        let shapes = ["circle", "square", "diamond", "cross", "bracket", "dot"];
        let marks = p.text("marks");
        for (i, n) in ns.iter().enumerate() {
            let c = col(n);
            let m = msize * (0.6 + 0.7 * n.s) * grow[i];
            let shape = if marks == "mixed" {
                shapes[(h1(ids[i], ctx.seed, 21) * shapes.len() as f32) as usize % 6]
            } else {
                marks
            };
            let o = 0.6 + 0.4 * n.s;
            match shape {
                "circle" => pen.ring(n.x, n.y, m, lw, c, o, None),
                "square" => pen.square(n.x, n.y, m * 0.8, n.ang, lw, c, o),
                "diamond" => pen.square(n.x, n.y, m * 0.8, n.ang + TAU / 8.0, lw, c, o),
                "cross" => pen.cross(n.x, n.y, m * 1.2, 0.0, n.ang, lw, c, o),
                "bracket" => pen.brackets(n.x, n.y, m, n.ang, lw, c, o),
                "dot" => pen.disc(n.x, n.y, m * 0.45 + lw * 0.3, c, o),
                _ => {}
            }
        }
        if marks != "none" {
            for (k, n) in heroes.iter().map(|&i| &ns[i]).enumerate() {
                let c = col(n);
                let pulse = 1.0 + 0.2 * (TAU * (ctx.phase + h1(k as u32, ctx.seed, 5))).sin();
                let r = msize * 2.6 * pulse;
                pen.ring(n.x, n.y, r, lw, c, 0.9, None);
                pen.cross(n.x, n.y, r + msize * 1.8, r + msize * 0.5, 0.0, lw, c, 0.9);
                pen.disc(n.x, n.y, (lw * 0.9).max(0.8), c, 1.0);
            }
        }
        let bg = p.text("background");
        render(img, |x, y| {
            let i = y as usize * w + x as usize;
            let s = src.at(x as i32, y as i32);
            pen.over(backdrop(bg, [s[0], s[1], s[2]]), i)
        })
    }
}

// ---------------------------------------------------------------- drafting marks

pub struct DraftingMarks;

static DRAFT_META: EffectMeta = EffectMeta {
    id: "drafting-marks",
    name: "Drafting Marks",
    category: Category::Geometry,
    description: "Technical drawing over the picture: chains of shrinking circles grow from \
                  the key points into empty space, with targets, arcs, frames and a ruler grid.",
    features: PAL,
    controls: &[
        slider("chains", "Chains", 0.0, 12.0, 1.0, 3.0),
        slider("circles", "Circles", 2.0, 15.0, 1.0, 7.0),
        slider("ratio", "Ratio", 55.0, 108.0, 1.0, 80.0),
        slider("radius", "Radius", 4.0, 200.0, 1.0, 20.0).px(),
        slider("targets", "Targets", 0.0, 16.0, 1.0, 3.0),
        slider("extras", "Extras", 0.0, 100.0, 1.0, 40.0),
        slider("grid", "Grid", 0.0, 200.0, 1.0, 32.0).px(),
        toggle("ruler", "Ruler", true),
        slider("line", "Line Width", 0.25, 6.0, 0.25, 1.0)
            .within(0.1, 30.0)
            .px(),
        dropdown("motion", "Motion", &["sweep", "sway", "breathe"], "sweep"),
        dropdown("ink", "Ink", INKS, "white"),
        dropdown("background", "Background", BACKS, "dim"),
    ],
};

impl Effect for DraftingMarks {
    fn meta(&self) -> &EffectMeta {
        &DRAFT_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let src = Src::new(img);
        let (w, h) = (src.w, src.h);
        let (wf, hf) = (w as f32, h as f32);
        let side = wf.min(hf);
        let co = Coarse::new(img, 2.0);
        let dens = co.f.density(Coarse::SIDE / 30.0);
        let ns = co.nodes(side / 16.0, 0.12, 2000);
        let chains = p.num("chains").round() as usize;
        let targets = p.num("targets").round() as usize;
        let heroes = spread_far(&ns, side * 0.12, chains + targets);
        let lw = p.num("line") as f32;
        let r0 = p.num("radius") as f32;
        let ratio = (p.num("ratio") / 100.0) as f32;
        let count = p.num("circles").round() as usize;
        let cols = ramp_colors(ctx.palette);
        let mode = p.text("ink");
        let motion = p.text("motion");
        let ph = ctx.phase;
        let photo = |x: f32, y: f32| {
            let s = src.sample(x, y);
            [s[0], s[1], s[2]]
        };
        let den = |x: f32, y: f32| {
            if x < 0.0 || y < 0.0 || x >= wf || y >= hf {
                2.0
            } else {
                let (cx, cy) = ((x / co.kx) as usize, (y / co.ky) as usize);
                dens[cy.min(co.f.h - 1) * co.f.w + cx.min(co.f.w - 1)]
            }
        };
        let mut pen = Pen::new(w, h);

        // The grid and the ruler go under everything.
        let grid = p.num("grid") as f32;
        let gc = ink(mode, &cols, 0.3, [0.7; 3]);
        if grid >= 4.0 {
            let mut x = grid;
            while x < wf {
                pen.line((x, 0.0), (x, hf), lw * 0.6, gc, 0.16, SOLID);
                x += grid;
            }
            let mut y = grid;
            while y < hf {
                pen.line((0.0, y), (wf, y), lw * 0.6, gc, 0.16, SOLID);
                y += grid;
            }
        }
        if p.flag("ruler") {
            let step = if grid >= 4.0 { grid / 4.0 } else { side / 40.0 }.max(2.0);
            let tick = side / 60.0;
            for (len, horiz) in [(wf, true), (hf, false)] {
                let mut k = 1;
                while k as f32 * step < len {
                    let t = k as f32 * step;
                    let l = if k % 4 == 0 { tick * 2.0 } else { tick };
                    if horiz {
                        pen.line((t, 0.0), (t, l), lw * 0.7, gc, 0.6, SOLID);
                        pen.line((t, hf), (t, hf - l), lw * 0.7, gc, 0.6, SOLID);
                    } else {
                        pen.line((0.0, t), (l, t), lw * 0.7, gc, 0.6, SOLID);
                        pen.line((wf, t), (wf - l, t), lw * 0.7, gc, 0.6, SOLID);
                    }
                    k += 1;
                }
            }
            let (m, l) = (side * 0.04, side * 0.06);
            for (cx, cy, sx, sy) in [
                (m, m, 1.0, 1.0),
                (wf - m, m, -1.0, 1.0),
                (wf - m, hf - m, -1.0, -1.0),
                (m, hf - m, 1.0, -1.0),
            ] {
                pen.path(
                    &[(cx + sx * l, cy), (cx, cy), (cx, cy + sy * l)],
                    lw,
                    gc,
                    0.85,
                    SOLID,
                );
            }
        }

        // Extras: brackets and small crosses on strong points.
        let extras = (pct(p, "extras") * 40.0).round() as usize;
        for (i, n) in spread_far(&ns, side * 0.05, extras).iter().enumerate() {
            let c = ink(mode, &cols, n.s, photo(n.x, n.y));
            let m = side / 70.0 * (0.8 + n.s);
            if h1(i as u32, ctx.seed, 41) < 0.5 {
                pen.brackets(n.x, n.y, m * 1.6, 0.0, lw, c, 0.7);
                // A dimension line under the frame with end ticks.
                let y = n.y + m * 2.6;
                pen.line(
                    (n.x - m * 1.6, y),
                    (n.x + m * 1.6, y),
                    lw * 0.7,
                    c,
                    0.6,
                    SOLID,
                );
                for sx in [-1.0, 1.0] {
                    let x = n.x + sx * m * 1.6;
                    pen.line((x, y - m * 0.4), (x, y + m * 0.4), lw * 0.7, c, 0.6, SOLID);
                }
            } else {
                pen.cross(n.x, n.y, m, 0.0, 0.0, lw, c, 0.75);
            }
        }

        // Chains of circles into the emptiest direction.
        for (k, hn) in heroes.iter().take(chains).enumerate() {
            let c = ink(mode, &cols, 1.0, photo(hn.x, hn.y));
            let mut best = (f32::MAX, 0.0f32);
            for a in 0..24 {
                let ang = a as f32 * TAU / 24.0;
                let (s, co) = ang.sin_cos();
                let score: f32 = (1..=5)
                    .map(|j| {
                        den(
                            hn.x + co * r0 * 2.5 * j as f32,
                            hn.y + s * r0 * 2.5 * j as f32,
                        )
                    })
                    .sum();
                if score < best.0 {
                    best = (score, ang);
                }
            }
            let sway = if motion == "sway" {
                0.25 * (TAU * (ph + h1(k as u32, ctx.seed, 3))).sin()
            } else {
                0.0
            };
            let bend = (h1(k as u32, ctx.seed, 7) - 0.5) * 0.6;
            let breathe = if motion == "breathe" {
                1.0 + 0.12 * (TAU * (ph + h1(k as u32, ctx.seed, 11))).sin()
            } else {
                1.0
            };
            let mut dir = best.1 + sway;
            let mut r = r0 * (0.8 + 0.4 * hn.s) * breathe;
            let (mut x, mut y) = (hn.x, hn.y);
            let mut centres = vec![(x, y)];
            for j in 0..count {
                pen.ring(x, y, r, lw, c, 0.95, None);
                if j == 0 {
                    pen.ring(x, y, r * 1.18, lw * 0.7, c, 0.7, None);
                    pen.cross(x, y, r * 0.5, 0.0, dir, lw * 0.7, c, 0.8);
                } else {
                    pen.disc(x, y, (lw * 0.9).max(0.7), c, 0.9);
                }
                let nr = r * ratio;
                if nr < 1.2 {
                    break;
                }
                // A tick across the point where this circle touches the next.
                let (s, co) = dir.sin_cos();
                let (tx, ty) = (x + co * r, y + s * r);
                let tl = (r * 0.18).max(2.0);
                pen.line(
                    (tx - s * tl, ty + co * tl),
                    (tx + s * tl, ty - co * tl),
                    lw * 0.7,
                    c,
                    0.8,
                    SOLID,
                );
                dir += bend;
                let (s, co) = dir.sin_cos();
                x += co * (r + nr);
                y += s * (r + nr);
                r = nr;
                centres.push((x, y));
                if x < -r * 2.0 || y < -r * 2.0 || x > wf + r * 2.0 || y > hf + r * 2.0 {
                    break;
                }
            }
            let dash = Dash {
                period: (lw * 6.0).max(4.0),
                duty: 0.5,
                shift: 0.0,
            };
            pen.path(&centres, lw * 0.6, c, 0.6, dash);
            // A protractor arc around the root with ticks.
            let ra = r0 * 2.1;
            let (a0, span) = (best.1 - 1.1, 2.2);
            pen.ring(hn.x, hn.y, ra, lw * 0.7, c, 0.6, Some((a0, span)));
            for t in 0..=11 {
                let a = a0 + span * t as f32 / 11.0;
                let (s, co) = a.sin_cos();
                let l = if t % 5 == 0 { r0 * 0.3 } else { r0 * 0.15 };
                pen.line(
                    (hn.x + co * ra, hn.y + s * ra),
                    (hn.x + co * (ra + l), hn.y + s * (ra + l)),
                    lw * 0.6,
                    c,
                    0.6,
                    SOLID,
                );
            }
        }

        // Targets on the remaining key points.
        for (k, hn) in heroes.iter().skip(chains).enumerate() {
            let c = ink(mode, &cols, 1.0, photo(hn.x, hn.y));
            let r = r0 * (1.0 + 0.5 * hn.s);
            pen.ring(hn.x, hn.y, r, lw, c, 0.95, None);
            pen.ring(hn.x, hn.y, r * 0.55, lw * 0.8, c, 0.8, None);
            pen.disc(hn.x, hn.y, (lw * 1.2).max(1.0), c, 1.0);
            pen.cross(hn.x, hn.y, r * 1.6, r * 0.25, 0.0, lw * 0.8, c, 0.85);
            for t in 0..24 {
                let a = t as f32 * TAU / 24.0;
                let (s, co) = a.sin_cos();
                let l = if t % 6 == 0 { r * 0.22 } else { r * 0.1 };
                pen.line(
                    (hn.x + co * r, hn.y + s * r),
                    (hn.x + co * (r + l), hn.y + s * (r + l)),
                    lw * 0.6,
                    c,
                    0.7,
                    SOLID,
                );
            }
            let sweep = if motion == "sweep" { ph * TAU } else { 0.0 };
            let a0 = h1(k as u32, ctx.seed, 13) * TAU + sweep;
            pen.ring(hn.x, hn.y, r * 1.3, lw * 1.6, c, 0.9, Some((a0, TAU / 5.0)));
        }

        let bg = p.text("background");
        render(img, |x, y| {
            let i = y as usize * w + x as usize;
            let s = src.at(x as i32, y as i32);
            pen.over(backdrop(bg, [s[0], s[1], s[2]]), i)
        })
    }
}

// ---------------------------------------------------------------- editorial grid

pub struct EditorialGrid;

static GRID_META: EffectMeta = EffectMeta {
    id: "editorial-grid",
    name: "Editorial Grid",
    category: Category::Geometry,
    description: "Cuts the frame into a magazine-style layout: big cells keep the detailed \
                  parts, the rest becomes halftone, flat colour or empty space.",
    features: PAL,
    controls: &[
        slider("cells", "Cells", 1.0, 80.0, 1.0, 14.0),
        slider("gutter", "Gutter", 0.0, 40.0, 0.5, 4.0).px(),
        slider("margin", "Margin", 0.0, 80.0, 0.5, 8.0).px(),
        slider("adherence", "Adherence", 0.0, 100.0, 1.0, 70.0),
        slider("empty", "Empty Space", 0.0, 100.0, 1.0, 25.0),
        dropdown(
            "style",
            "Style",
            &["mixed", "photo", "mono", "halftone", "duotone"],
            "mixed",
        ),
        dropdown("paper", "Paper", &["light", "dark", "photo"], "light"),
        toggle("rules", "Rules", true),
        slider("drift", "Drift", 0.0, 60.0, 0.5, 6.0).px(),
    ],
};

#[derive(Clone, Copy)]
struct Rect {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
}

impl Rect {
    fn w(&self) -> f32 {
        self.x1 - self.x0
    }
    fn h(&self) -> f32 {
        self.y1 - self.y0
    }
}

/// A summed-area table for averages over rectangles.
struct Sat {
    w: usize,
    s: Vec<f64>,
}

impl Sat {
    fn new(v: &[f32], w: usize, h: usize) -> Self {
        let mut s = vec![0.0f64; (w + 1) * (h + 1)];
        for y in 0..h {
            let mut row = 0.0f64;
            for x in 0..w {
                row += v[y * w + x] as f64;
                s[(y + 1) * (w + 1) + x + 1] = s[y * (w + 1) + x + 1] + row;
            }
        }
        Self { w, s }
    }

    fn mean(&self, r: &Rect) -> f32 {
        let h = self.s.len() / (self.w + 1) - 1;
        let x0 = (r.x0.max(0.0) as usize).min(self.w);
        let x1 = (r.x1.max(0.0) as usize).min(self.w).max(x0 + 1).min(self.w);
        let y0 = (r.y0.max(0.0) as usize).min(h);
        let y1 = (r.y1.max(0.0) as usize).min(h).max(y0 + 1).min(h);
        if x1 <= x0 || y1 <= y0 {
            return 0.0;
        }
        let at = |x: usize, y: usize| self.s[y * (self.w + 1) + x];
        ((at(x1, y1) - at(x0, y1) - at(x1, y0) + at(x0, y0)) / ((x1 - x0) * (y1 - y0)) as f64)
            as f32
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Fill {
    Photo,
    Mono,
    Halftone,
    Solid,
    Duo,
    Empty,
}

/// The fills a cell taken apart can be given, in the order `ObjEdit::fill` counts them.
pub const GRID_FILLS: &[&str] = &["photo", "mono", "halftone", "solid", "duotone", "empty"];
const GRID_FILL_KINDS: [Fill; 6] = [
    Fill::Photo,
    Fill::Mono,
    Fill::Halftone,
    Fill::Solid,
    Fill::Duo,
    Fill::Empty,
];

impl Effect for EditorialGrid {
    fn meta(&self) -> &EffectMeta {
        &GRID_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let src = Src::new(img);
        let (w, h) = (src.w, src.h);
        let (wf, hf) = (w as f32, h as f32);
        let co = Coarse::new(img, 1.5);
        let det: Vec<f32> = co.f.mag.iter().map(|v| v.min(1.0)).collect();
        let sat = Sat::new(&det, co.f.w, co.f.h);
        let lum = luma_of(&src);
        let lsat = Sat::new(&lum, w, h);
        let rgb = src.rgb_buf();
        let csat: Vec<Sat> = (0..3)
            .map(|k| Sat::new(&rgb.iter().map(|c| c[k]).collect::<Vec<_>>(), w, h))
            .collect();
        let margin = p.num("margin") as f32;
        let gutter = p.num("gutter") as f32;
        let n = p.num("cells").round() as usize;
        let adh = pct(p, "adherence");
        let global = sat
            .mean(&co.rect(&Rect {
                x0: 0.0,
                y0: 0.0,
                x1: wf,
                y1: hf,
            }))
            .max(1e-3);
        // In coarse steps, so that the order of the splits does not flip between renders.
        let dn = |r: &Rect| ((sat.mean(&co.rect(r)) / global * 0.5).min(1.0) * 16.0).round() / 16.0;
        let root = Rect {
            x0: margin.min(wf * 0.3),
            y0: margin.min(hf * 0.3),
            x1: wf - margin.min(wf * 0.3),
            y1: hf - margin.min(hf * 0.3),
        };
        let min_side = (gutter * 2.0 + wf.min(hf) * 0.04).max(4.0);
        let mut cells = vec![root];
        let mut frozen = vec![false];
        let fracs = [1.0 / 3.0, 0.382, 0.5, 0.618, 2.0 / 3.0];
        let mut it = 0u32;
        while cells.len() < n {
            let pick = cells
                .iter()
                .enumerate()
                .filter(|(i, r)| !frozen[*i] && r.w().max(r.h()) >= min_side * 2.0)
                .map(|(i, r)| {
                    let area = (r.w() * r.h() / (wf * hf) * 4096.0).round();
                    (area * (1.0 - adh * dn(r)), i)
                })
                .max_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)));
            let Some((_, i)) = pick else { break };
            let r = cells[i];
            let hz = h1(it, ctx.seed, 17);
            let vertical = if r.w() > r.h() * 1.25 {
                true
            } else if r.h() > r.w() * 1.25 {
                false
            } else {
                hz < 0.5
            };
            let fr = fracs[(h1(it, ctx.seed, 19) * 5.0) as usize % 5];
            let (a, b) = if vertical {
                let x = r.x0 + r.w() * fr;
                (Rect { x1: x, ..r }, Rect { x0: x, ..r })
            } else {
                let y = r.y0 + r.h() * fr;
                (Rect { y1: y, ..r }, Rect { y0: y, ..r })
            };
            it += 1;
            if a.w().min(a.h()) < min_side * 0.5 || b.w().min(b.h()) < min_side * 0.5 {
                // Too thin to split: leave the cell as it is.
                frozen[i] = true;
                continue;
            }
            cells[i] = a;
            cells.push(b);
            frozen.push(false);
        }
        let style = p.text("style");
        let empty = pct(p, "empty");
        let busiest = cells
            .iter()
            .enumerate()
            .max_by(|a, b| dn(a.1).total_cmp(&dn(b.1)))
            .map_or(0, |c| c.0);
        let mut fills: Vec<Fill> = cells
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let u = h1(i as u32, ctx.seed, 23);
                let e = h1(i as u32, ctx.seed, 29);
                if i != busiest && cells.len() > 1 && e < empty * (1.2 - dn(r)) * 0.9 {
                    return Fill::Empty;
                }
                match style {
                    "photo" => Fill::Photo,
                    "mono" => Fill::Mono,
                    "halftone" => Fill::Halftone,
                    "duotone" => Fill::Duo,
                    _ => match u {
                        u if u < 0.42 => Fill::Photo,
                        u if u < 0.6 => Fill::Mono,
                        u if u < 0.8 => Fill::Halftone,
                        _ => Fill::Solid,
                    },
                }
            })
            .collect();
        let paper = p.text("paper");
        let dark = paper == "dark";
        let paper_c = if dark {
            c3(18, 18, 20)
        } else {
            c3(240, 237, 228)
        };
        let ink_c = if dark {
            c3(236, 232, 222)
        } else {
            c3(20, 20, 22)
        };
        let cols = ramp_colors(ctx.palette);
        let mut id = vec![u16::MAX; w * h];
        let mut inner: Vec<Rect> = cells
            .iter()
            .map(|r| Rect {
                x0: r.x0 + gutter * 0.5,
                y0: r.y0 + gutter * 0.5,
                x1: r.x1 - gutter * 0.5,
                y1: r.y1 - gutter * 0.5,
            })
            .collect();
        // Cells taken apart into objects: each is moved, stretched about its centre, given
        // another fill or colour, or hidden. Edited cells lie over the untouched ones.
        let mut own: Vec<Option<[f32; 3]>> = vec![None; cells.len()];
        let mut order: Vec<usize> = (0..cells.len())
            .filter(|&k| !ctx.edited(k as u32))
            .collect();
        for k in 0..cells.len() {
            if !ctx.edited(k as u32) {
                continue;
            }
            let Some(om) = ctx.object(k as u32, wf, hf) else {
                continue;
            };
            let r = inner[k];
            let (cx, cy) = ((r.x0 + r.x1) * 0.5 + om.dx, (r.y0 + r.y1) * 0.5 + om.dy);
            let (hw, hh) = (r.w() * 0.5 * om.sx, r.h() * 0.5 * om.sy);
            inner[k] = Rect {
                x0: cx - hw,
                y0: cy - hh,
                x1: cx + hw,
                y1: cy + hh,
            };
            if let Some(f) = om.fill.and_then(|f| GRID_FILL_KINDS.get(f as usize)) {
                fills[k] = *f;
            }
            own[k] = om.color;
            order.push(k);
        }
        if ctx.probe.is_some() {
            for &k in &order {
                let r = inner[k];
                ctx.mark_rect(
                    k as u32,
                    (r.x0 + r.x1) * 0.5,
                    (r.y0 + r.y1) * 0.5,
                    r.w() * 0.5,
                    r.h() * 0.5,
                );
            }
            // Only looking up where the cells are: nothing to draw.
            return img.clone();
        }
        for &k in &order {
            let r = &inner[k];
            let (x0, x1) = (
                (r.x0.round().max(0.0) as usize).min(w),
                (r.x1.round().max(0.0) as usize).min(w),
            );
            let (y0, y1) = (
                (r.y0.round().max(0.0) as usize).min(h),
                (r.y1.round().max(0.0) as usize).min(h),
            );
            for y in y0..y1 {
                id[y * w + x0..y * w + x1.max(x0)].fill(k as u16);
            }
        }
        let drift = p.num("drift") as f32;
        let offs: Vec<(f32, f32)> = (0..cells.len())
            .map(|k| {
                let a = h1(k as u32, ctx.seed, 31);
                let t = TAU * (ctx.phase + a);
                (
                    drift * (t.sin() - (TAU * a).sin()),
                    drift * 0.6 * (t.cos() - (TAU * a).cos()),
                )
            })
            .collect();
        let solid: Vec<[f32; 3]> = inner
            .iter()
            .enumerate()
            .map(|(k, r)| {
                if let Some(c) = own[k] {
                    c
                } else if h1(k as u32, ctx.seed, 37) < 0.5 {
                    vivid([csat[0].mean(r), csat[1].mean(r), csat[2].mean(r)])
                } else {
                    ramp(&cols, h1(k as u32, ctx.seed, 43))
                }
            })
            .collect();
        let lw = ctx.px(1.0).max(1.0);
        let rules = p.flag("rules");
        render(img, |x, y| {
            let i = y as usize * w + x as usize;
            let s = src.at(x as i32, y as i32);
            let photo = [s[0], s[1], s[2]];
            let k = id[i];
            if k == u16::MAX {
                return if paper == "photo" {
                    let l = luma(photo);
                    [l * 0.25 + 0.05; 3]
                } else {
                    paper_c
                };
            }
            let k = k as usize;
            let r = inner[k];
            let (xf, yf) = (x as f32 + 0.5, y as f32 + 0.5);
            let (ox, oy) = offs[k];
            let q = src.sample(
                (xf + ox).clamp(r.x0, r.x1 - 0.01),
                (yf + oy).clamp(r.y0, r.y1 - 0.01),
            );
            let moved = [q[0], q[1], q[2]];
            let mut c = match fills[k] {
                Fill::Photo => moved,
                Fill::Mono => [contrast(luma(moved), 0.7); 3],
                Fill::Duo => {
                    let t = contrast(luma(moved), 0.62);
                    match own[k] {
                        // Its own colour between a deep shade of it and a pale one.
                        Some(c) if t < 0.5 => mix3(c.map(|v| v * 0.15), c, t * 2.0),
                        Some(c) => mix3(c, mix3(c, [1.0; 3], 0.85), t * 2.0 - 1.0),
                        None => ramp(&cols, t),
                    }
                }
                Fill::Solid => solid[k],
                Fill::Empty => paper_c,
                Fill::Halftone => {
                    let pitch = (ctx.px(3.0) + r.w().min(r.h()) / 22.0).max(2.0);
                    let (lx, ly) = (xf - r.x0 + ox, yf - r.y0 + oy);
                    let (gx, gy) = ((lx / pitch).floor(), (ly / pitch).floor());
                    let (cx, cy) = (
                        r.x0 + (gx + 0.5) * pitch - ox,
                        r.y0 + (gy + 0.5) * pitch - oy,
                    );
                    let l = lsat.mean(&Rect {
                        x0: cx - pitch * 0.5,
                        y0: cy - pitch * 0.5,
                        x1: cx + pitch * 0.5,
                        y1: cy + pitch * 0.5,
                    });
                    let tone = if dark { l } else { 1.0 - l };
                    let rad = pitch * 0.5 * tone.max(0.0).sqrt() * 1.2;
                    let d = (lx - (gx + 0.5) * pitch).hypot(ly - (gy + 0.5) * pitch);
                    mix3(
                        paper_c,
                        own[k].unwrap_or(ink_c),
                        (rad + 0.5 - d).clamp(0.0, 1.0),
                    )
                }
            };
            if rules && fills[k] != Fill::Photo {
                let e = (xf - r.x0).min(r.x1 - xf).min(yf - r.y0).min(r.y1 - yf);
                if e < lw {
                    c = mix3(c, ink_c, 0.8);
                }
            }
            if rules && fills[k] == Fill::Empty {
                // A small index square in the corner of empty cells.
                let m = (r.w().min(r.h()) * 0.08).max(lw * 2.0);
                if xf - r.x0 > m * 0.6
                    && xf - r.x0 < m * 1.6
                    && yf - r.y0 > m * 0.6
                    && yf - r.y0 < m * 1.6
                {
                    c = ink_c;
                }
            }
            c
        })
    }
}

// ---------------------------------------------------------------- colour curtain

pub struct ColorCurtain;

static CURTAIN_META: EffectMeta = EffectMeta {
    id: "color-curtain",
    name: "Color Curtain",
    category: Category::Geometry,
    description: "Pulls the colours of strong edges into stripes that run down, up or \
                  sideways and fade out, like a curtain of paint.",
    features: PAL,
    controls: &[
        dropdown(
            "direction",
            "Direction",
            &["down", "up", "both", "right", "left"],
            "down",
        ),
        slider("length", "Length", 4.0, 600.0, 1.0, 120.0).px(),
        slider("band", "Band", 1.0, 60.0, 0.5, 4.0).px(),
        slider("density", "Density", 0.0, 100.0, 1.0, 60.0),
        slider("threshold", "Threshold", 0.0, 100.0, 1.0, 35.0),
        slider("saturation", "Saturation", 0.0, 100.0, 1.0, 50.0),
        dropdown("colors", "Colors", &["image", "palette"], "image"),
        dropdown("background", "Background", &["dim", "photo", "dark"], "dim"),
        slider("sway", "Sway", 0.0, 100.0, 1.0, 40.0),
    ],
};

impl Effect for ColorCurtain {
    fn meta(&self) -> &EffectMeta {
        &CURTAIN_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let src = Src::new(img);
        let (w, h) = (src.w, src.h);
        let f = Field::new(&src, ctx, 1.0);
        let dir = p.text("direction");
        let horiz = matches!(dir, "right" | "left");
        // Along: the direction of the stripes; across: the bands.
        let (along, across) = if horiz { (w, h) } else { (h, w) };
        let bw = (p.num("band") as f32).max(1.0);
        let nb = (across as f32 / bw).ceil() as usize;
        let len = (p.num("length") as f32).max(1.0);
        let thr = 0.1 + pct(p, "threshold") * 0.8;
        let dens = pct(p, "density");
        let satv = pct(p, "saturation");
        let sway = pct(p, "sway");
        let pal = p.text("colors") == "palette";
        let cols = ramp_colors(ctx.palette);
        let at = |a: usize, c: usize| if horiz { c * w + a } else { a * w + c };
        let strips: Vec<Vec<([f32; 3], f32)>> = (0..nb)
            .into_par_iter()
            .map(|b| {
                let u = h1(b as u32, ctx.seed, 51);
                if u >= dens {
                    return Vec::new();
                }
                let c0 = (b as f32 * bw) as usize;
                let c1 = (((b + 1) as f32 * bw) as usize).min(across).max(c0 + 1);
                let osc =
                    1.0 + sway * 0.45 * (TAU * (ctx.phase + h1(b as u32, ctx.seed, 53))).sin();
                let l = len * (0.35 + 1.3 * h1(b as u32, ctx.seed, 57)) * osc;
                let decay = (-1.0 / l.max(1.0)).exp();
                let hit = |a: usize| -> Option<[f32; 3]> {
                    let mut m = 0.0f32;
                    let mut c = [0.0f32; 3];
                    for cc in c0..c1 {
                        let i = at(a, cc);
                        m = m.max(f.mag[i]);
                    }
                    if m < thr {
                        return None;
                    }
                    for cc in c0..c1 {
                        let s = src.at((at(a, cc) % w) as i32, (at(a, cc) / w) as i32);
                        for k in 0..3 {
                            c[k] += s[k];
                        }
                    }
                    let n = (c1 - c0) as f32;
                    let c = c.map(|v| v / n);
                    Some(if pal {
                        ramp(&cols, luma(c))
                    } else {
                        let l = luma(c);
                        let c = c.map(|v| (l + (v - l) * (1.0 + satv * 2.0)).clamp(0.0, 1.0));
                        mix3(c, vivid(c), satv)
                    })
                };
                let scan = |rev: bool| -> Vec<([f32; 3], f32)> {
                    let mut out = vec![([0.0; 3], 0.0f32); along];
                    let (mut col, mut int) = ([0.0f32; 3], 0.0f32);
                    for t in 0..along {
                        let a = if rev { along - 1 - t } else { t };
                        // A running drip is only restarted once it has mostly faded.
                        match hit(a) {
                            Some(c) if int < 0.4 => {
                                col = c;
                                int = 1.0;
                            }
                            _ => int *= decay,
                        }
                        out[a] = (col, int);
                    }
                    out
                };
                match dir {
                    "up" | "left" => scan(true),
                    "both" => {
                        let (d, u) = (scan(false), scan(true));
                        d.into_iter()
                            .zip(u)
                            .map(|(a, b)| if a.1 >= b.1 { a } else { b })
                            .collect()
                    }
                    _ => scan(false),
                }
            })
            .collect();
        let bg = p.text("background");
        render(img, |x, y| {
            let s = src.at(x as i32, y as i32);
            let base = backdrop(bg, [s[0], s[1], s[2]]);
            let (a, c) = if horiz {
                (x as usize, y as usize)
            } else {
                (y as usize, x as usize)
            };
            let b = ((c as f32 / bw) as usize).min(nb - 1);
            match strips[b].get(a) {
                Some(&(col, int)) if int > 0.004 => mix3(base, col, int * 0.92),
                _ => base,
            }
        })
    }
}

// ---------------------------------------------------------------- pixel memory

pub struct PixelMemory;

static MEMORY_META: EffectMeta = EffectMeta {
    id: "pixel-memory",
    name: "Pixel Memory",
    category: Category::Geometry,
    description: "Turns the picture into an old memory dump: a field of bits, pixel echoes \
                  that trail from the edges and windows of recalled fragments.",
    features: PAL,
    controls: &[
        dropdown(
            "mode",
            "Mode",
            &["mixed", "archive", "echo", "windows"],
            "mixed",
        ),
        slider("pitch", "Pitch", 2.0, 40.0, 0.5, 6.0).px(),
        slider("threshold", "Threshold", 0.0, 100.0, 1.0, 50.0),
        slider("amount", "Amount", 0.0, 100.0, 1.0, 50.0),
        slider("gap", "Gap", 0.0, 100.0, 1.0, 35.0),
        dropdown("colors", "Colors", &["image", "palette", "white"], "image"),
        dropdown(
            "background",
            "Background",
            &["dark", "light", "photo"],
            "dark",
        ),
        slider("flicker", "Flicker", 0.0, 100.0, 1.0, 30.0),
    ],
};

struct Window {
    /// Where the fragment is shown.
    to: Rect,
    /// The shift back to where it was taken.
    dx: f32,
    dy: f32,
}

impl Effect for PixelMemory {
    fn meta(&self) -> &EffectMeta {
        &MEMORY_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let src = Src::new(img);
        let (w, h) = (src.w, src.h);
        let (wf, hf) = (w as f32, h as f32);
        let side = wf.min(hf);
        let pitch = (p.num("pitch") as f32).max(1.0);
        let gw = (wf / pitch).ceil() as usize;
        let gh = (hf / pitch).ceil() as usize;
        let mode = p.text("mode");
        let thr = pct(p, "threshold");
        let amount = pct(p, "amount");
        let gap = pct(p, "gap");
        let flick = pct(p, "flicker");
        let colors = p.text("colors");
        let cols = ramp_colors(ctx.palette);
        let rgb = src.rgb_buf();
        let csat: Vec<Sat> = (0..3)
            .map(|k| Sat::new(&rgb.iter().map(|c| c[k]).collect::<Vec<_>>(), w, h))
            .collect();
        let f = Field::new(&src, ctx, 1.0);
        let esat = Sat::new(&f.mag.iter().map(|v| v.min(1.5)).collect::<Vec<_>>(), w, h);
        let cell_rect = |gx: usize, gy: usize| Rect {
            x0: gx as f32 * pitch,
            y0: gy as f32 * pitch,
            x1: ((gx + 1) as f32 * pitch).min(wf),
            y1: ((gy + 1) as f32 * pitch).min(hf),
        };
        // Cell colours and edge strength.
        let cells: Vec<([f32; 3], f32)> = (0..gw * gh)
            .into_par_iter()
            .map(|i| {
                let r = cell_rect(i % gw, i / gw);
                (
                    [csat[0].mean(&r), csat[1].mean(&r), csat[2].mean(&r)],
                    esat.mean(&r),
                )
            })
            .collect();
        let tint = |c: [f32; 3]| match colors {
            "palette" => ramp(&cols, luma(c)),
            "white" => [luma(c).max(0.15).powf(0.6); 3],
            _ => vivid(c),
        };
        let step = (ctx.phase * 8.0).floor() as u32 % 8;
        let flicked = |i: usize| hash2(i as u32, step, ctx.seed ^ 61) < flick * 0.12;
        let (archive, echo, windows) = match mode {
            "archive" => (1.0, false, false),
            "echo" => (0.0, true, false),
            "windows" => (0.25, false, true),
            _ => (0.4, true, true),
        };
        // Echo: per row of cells, colour trails right from strong edges and fades in steps.
        let echoes: Vec<([f32; 3], f32)> = if echo {
            let reach = (1.0 + amount * 24.0).max(1.0);
            (0..gh)
                .into_par_iter()
                .flat_map_iter(|gy| {
                    let mut row = vec![([0.0f32; 3], 0.0f32); gw];
                    let (mut col, mut left, mut tot) = ([0.0f32; 3], 0.0f32, 1.0f32);
                    for gx in 0..gw {
                        let (c, e) = cells[gy * gw + gx];
                        if e > 0.25 + thr * 0.7 {
                            col = c;
                            tot = reach * (0.4 + 1.2 * hash2(gx as u32, gy as u32, ctx.seed ^ 67));
                            left = tot;
                        } else if left > 0.0 {
                            left -= 1.0;
                        }
                        let k = (left / tot).max(0.0);
                        row[gx] = (col, (k * 4.0).ceil() / 4.0 * 0.9);
                    }
                    row
                })
                .collect()
        } else {
            Vec::new()
        };
        // Windows around strong points; some are shown away from where they were taken.
        let wins: Vec<Window> = if windows {
            // The busiest cells of a coarse 6-per-short-side grid, in coarse steps of detail
            // (so the choice is the same at any resolution).
            let co = Coarse::new(img, 1.0);
            let det = Sat::new(
                &co.f.mag.iter().map(|v| v.min(1.0)).collect::<Vec<_>>(),
                co.f.w,
                co.f.h,
            );
            let step = side / 6.0;
            let (gx, gy) = (
                (wf / step).round().max(1.0) as usize,
                (hf / step).round().max(1.0) as usize,
            );
            let (sx, sy) = (wf / gx as f32, hf / gy as f32);
            let mut order: Vec<(i32, usize)> = (0..gx * gy)
                .map(|c| {
                    let r = Rect {
                        x0: (c % gx) as f32 * sx,
                        y0: (c / gx) as f32 * sy,
                        x1: (c % gx + 1) as f32 * sx,
                        y1: (c / gx + 1) as f32 * sy,
                    };
                    ((det.mean(&co.rect(&r)) * 16.0) as i32, c)
                })
                .collect();
            order.sort_by_key(|o| std::cmp::Reverse(o.0));
            let n = (amount * 14.0).round() as usize + 1;
            order
                .iter()
                .take(n.min(gx * gy))
                .map(|&(_, c)| {
                    let u = |s: u64| h1(c as u32, ctx.seed, s);
                    let nd = Node {
                        x: ((c % gx) as f32 + 0.2 + 0.6 * u(101)) * sx,
                        y: ((c / gx) as f32 + 0.2 + 0.6 * u(103)) * sy,
                        s: 1.0,
                        ang: 0.0,
                    };
                    let (cw, ch) = (
                        ((4.0 + u(71) * 10.0) * pitch).round(),
                        ((3.0 + u(73) * 8.0) * pitch).round(),
                    );
                    let snap = |v: f32| (v / pitch).round() * pitch;
                    let slide = (TAU * (ctx.phase + u(79))).sin() * 2.0;
                    let (dx, dy) = if u(83) < 0.5 {
                        (0.0, 0.0)
                    } else {
                        (
                            snap((u(89) - 0.5) * side * 0.35),
                            snap((u(97) - 0.5) * side * 0.25),
                        )
                    };
                    let x0 = snap(nd.x - cw * 0.5 + dx + slide.round() * pitch);
                    let y0 = snap(nd.y - ch * 0.5 + dy);
                    Window {
                        to: Rect {
                            x0,
                            y0,
                            x1: x0 + cw,
                            y1: y0 + ch,
                        },
                        dx: x0 - snap(nd.x - cw * 0.5),
                        dy: y0 - snap(nd.y - ch * 0.5),
                    }
                })
                .collect()
        } else {
            Vec::new()
        };
        // Taken apart into objects: each window moved (its fragment goes with it), stretched
        // about its centre or hidden.
        let wins: Vec<Window> = if crate::pieces::active(ctx) {
            let mut kept = Vec::new();
            for (i, wd) in wins.into_iter().enumerate() {
                let Some(m) = ctx.object(i as u32, wf, hf) else {
                    continue;
                };
                let r = wd.to;
                let (cx, cy) = ((r.x0 + r.x1) * 0.5 + m.dx, (r.y0 + r.y1) * 0.5 + m.dy);
                let (hw, hh) = (r.w() * 0.5 * m.sx, r.h() * 0.5 * m.sy);
                ctx.mark_rect(i as u32, cx, cy, hw, hh);
                kept.push(Window {
                    to: Rect {
                        x0: cx - hw,
                        y0: cy - hh,
                        x1: cx + hw,
                        y1: cy + hh,
                    },
                    dx: wd.dx + m.dx,
                    dy: wd.dy + m.dy,
                });
            }
            if ctx.probe.is_some() {
                return img.clone();
            }
            kept
        } else {
            wins
        };
        let bgm = p.text("background");
        let light = bgm == "light";
        let paper = if light {
            c3(236, 233, 224)
        } else {
            c3(10, 11, 13)
        };
        let frame = if light {
            c3(22, 22, 24)
        } else {
            c3(230, 228, 220)
        };
        let lw = ctx.px(1.0).max(1.0);
        let fill = 1.0 - gap * 0.8;
        render(img, |x, y| {
            let s = src.at(x as i32, y as i32);
            let photo = [s[0], s[1], s[2]];
            let (xf, yf) = (x as f32 + 0.5, y as f32 + 0.5);
            let mut c = match bgm {
                "photo" => photo.map(|v| v * 0.35),
                _ => paper,
            };
            let (gx, gy) = (
                ((xf / pitch) as usize).min(gw - 1),
                ((yf / pitch) as usize).min(gh - 1),
            );
            let ci = gy * gw + gx;
            let (lx, ly) = (xf - gx as f32 * pitch, yf - gy as f32 * pitch);
            let inset = pitch * (1.0 - fill) * 0.5;
            let inside = lx >= inset && lx < pitch - inset && ly >= inset && ly < pitch - inset;
            if archive > 0.0 {
                let (cc, _) = cells[ci];
                let l = luma(cc);
                let dither = hash2(gx as u32, gy as u32, ctx.seed ^ 59) - 0.5;
                let mut on = l + dither * 0.18 > thr;
                if flicked(ci) {
                    on = !on;
                }
                if inside {
                    let v = if on {
                        tint(cc)
                    } else {
                        mix3(c, tint(cc), 0.08)
                    };
                    c = mix3(c, v, archive);
                }
            }
            if echo {
                let (col, int) = echoes[ci];
                if int > 0.0 && inside {
                    let a = if flicked(ci) { int * 0.4 } else { int };
                    c = mix3(c, tint(col), a);
                }
            }
            for wd in wins.iter().rev() {
                let r = wd.to;
                if xf >= r.x0 - lw && xf < r.x1 + lw && yf >= r.y0 - lw && yf < r.y1 + lw {
                    let edge = xf < r.x0 || xf >= r.x1 || yf < r.y0 || yf >= r.y1;
                    let bar = yf < r.y0 + pitch.max(lw * 3.0);
                    c = if edge || bar {
                        frame
                    } else {
                        let (sx, sy) = (xf - wd.dx, yf - wd.dy);
                        let (qx, qy) = (
                            ((sx / pitch).floor() + 0.5) * pitch,
                            ((sy / pitch).floor() + 0.5) * pitch,
                        );
                        let q = src.sample(qx.clamp(0.0, wf - 0.5), qy.clamp(0.0, hf - 0.5));
                        [q[0], q[1], q[2]]
                    };
                    break;
                }
            }
            c
        })
    }
}

// ---------------------------------------------------------------- contour lines

pub struct Isolines;

static ISO_META: EffectMeta = EffectMeta {
    id: "isolines",
    name: "Isolines",
    category: Category::Geometry,
    description: "Draws the picture as a contour map: lines of equal brightness, every few \
                  of them heavier, optionally with filled bands.",
    features: PAL,
    controls: &[
        slider("levels", "Levels", 2.0, 60.0, 1.0, 14.0),
        slider("smooth", "Smoothness", 0.0, 100.0, 1.0, 35.0),
        slider("line", "Line Width", 0.25, 8.0, 0.25, 1.0).px(),
        slider("index", "Index Every", 0.0, 10.0, 1.0, 5.0),
        dropdown("fill", "Fill", &["none", "bands"], "none"),
        dropdown(
            "ink",
            "Ink",
            &["palette", "white", "black", "image"],
            "palette",
        ),
        dropdown("background", "Background", BACKS, "dark"),
    ],
};

impl Effect for Isolines {
    fn meta(&self) -> &EffectMeta {
        &ISO_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let src = Src::new(img);
        let (w, h) = (src.w, src.h);
        let side = w.min(h) as f32;
        let sigma = side * (0.002 + pct(p, "smooth") * 0.02);
        let l = blur1(&luma_of(&src), w, h, sigma);
        let g = gradient(&l, w, h);
        let levels = p.num("levels") as f32;
        let r = p.num("line") as f32 * 0.5;
        let index = p.num("index").round() as u32;
        let cycle = index.max(1) as f32;
        let shift = ctx.phase * cycle;
        let mode = p.text("ink");
        let bands = p.text("fill") == "bands";
        let cols = ramp_colors(ctx.palette);
        let bg = p.text("background");
        render(img, |x, y| {
            let i = y as usize * w + x as usize;
            let s = src.at(x as i32, y as i32);
            let photo = [s[0], s[1], s[2]];
            let mut base = backdrop(bg, photo);
            let v = l[i] * levels + shift;
            let level = v.floor();
            let t = ((level - shift) / levels).clamp(0.0, 1.0);
            if bands {
                base = mix3(base, ramp(&cols, t), 0.55);
            }
            let near = v.round();
            let d = (v - near).abs();
            let gv = (g[i].0 * g[i].0 + g[i].1 * g[i].1).sqrt() * levels;
            if gv < 1e-5 {
                return base;
            }
            let heavy = index > 0 && (near as i64).rem_euclid(index as i64) == 0;
            let rr = if heavy { r * 2.2 } else { r };
            let cov = Pen::cover(rr, d / gv);
            let c = ink(
                mode,
                &cols,
                ((near - shift) / levels).clamp(0.0, 1.0),
                photo,
            );
            mix3(base, c, cov * if heavy { 1.0 } else { 0.8 })
        })
    }
}

// ---------------------------------------------------------------- circle packing

pub struct CirclePacking;

static PACK_META: EffectMeta = EffectMeta {
    id: "circle-packing",
    name: "Circle Packing",
    category: Category::Geometry,
    description: "Rebuilds the picture from packed circles that never overlap: small ones \
                  where there is detail, big ones in calm areas.",
    features: PAL,
    controls: &[
        slider("min", "Min Size", 1.0, 40.0, 0.5, 2.5).px(),
        slider("max", "Max Size", 4.0, 300.0, 1.0, 24.0).px(),
        slider("density", "Density", 0.0, 100.0, 1.0, 70.0).within(0.0, 2000.0),
        slider("detail", "Detail", 0.0, 100.0, 1.0, 60.0),
        slider("gap", "Gap", 0.0, 10.0, 0.25, 1.0).px(),
        dropdown(
            "style",
            "Style",
            &["dots", "rings", "mixed", "palette"],
            "dots",
        ),
        dropdown("background", "Background", BACKS, "dark"),
        slider("breathe", "Breathe", 0.0, 100.0, 1.0, 30.0),
    ],
};

impl Effect for CirclePacking {
    fn meta(&self) -> &EffectMeta {
        &PACK_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let src = Src::new(img);
        let (w, h) = (src.w, src.h);
        let (wf, hf) = (w as f32, h as f32);
        let side = wf.min(hf);
        let rmin = (p.num("min") as f32).max(0.5);
        let rmax = (p.num("max") as f32).max(rmin + 0.5);
        let gap = p.num("gap") as f32;
        let detail = pct(p, "detail");
        let f = Field::new(&src, ctx, 1.0);
        let dens = f.density(side / 80.0);
        let mut ds: Vec<f32> = dens.iter().step_by(7).copied().collect();
        ds.sort_by(f32::total_cmp);
        let dtop = ds[(ds.len() * 95 / 100).min(ds.len() - 1)].max(1e-3);
        let want = |x: f32, y: f32| {
            let i = (y as usize).min(h - 1) * w + (x as usize).min(w - 1);
            let d = (dens[i] / dtop).min(1.0).powf(0.6) * detail;
            rmax + (rmin - rmax) * d
        };
        let budget =
            ((wf * hf) / (rmin * rmin) * (0.15 + pct(p, "density") * 0.6)).min(600_000.0) as u32;
        let circles = pack(w, h, rmin, rmax, gap, budget, ctx.seed, want);
        let rgb = src.rgb_buf();
        let csat: Vec<Sat> = (0..3)
            .map(|k| Sat::new(&rgb.iter().map(|c| c[k]).collect::<Vec<_>>(), w, h))
            .collect();
        let style = p.text("style");
        let cols = ramp_colors(ctx.palette);
        let breathe = pct(p, "breathe");
        let lw = (ctx.px(1.0)).max(0.75);
        let mut pen = Pen::new(w, h);
        for (k, &(x, y, r)) in circles.iter().enumerate() {
            let a = h1(k as u32, ctx.seed, 0xB7);
            let sq = Rect {
                x0: x - r * 0.7,
                y0: y - r * 0.7,
                x1: x + r * 0.7,
                y1: y + r * 0.7,
            };
            let c = [csat[0].mean(&sq), csat[1].mean(&sq), csat[2].mean(&sq)];
            let rr = r * (1.0 - breathe * 0.18 * (0.5 + 0.5 * (TAU * (ctx.phase + a)).sin()));
            match style {
                "rings" => pen.ring(x, y, rr - lw * 0.5, lw.max(rr * 0.12), vivid(c), 1.0, None),
                "palette" => pen.disc(x, y, rr, ramp(&cols, luma(c)), 1.0),
                "mixed" if a < 0.35 => {
                    pen.ring(x, y, rr - lw * 0.5, lw.max(rr * 0.1), vivid(c), 1.0, None);
                    pen.disc(x, y, rr * 0.35, vivid(c), 1.0);
                }
                _ => pen.disc(x, y, rr, c, 1.0),
            }
        }
        let bg = p.text("background");
        let base = render(img, |x, y| {
            let i = y as usize * w + x as usize;
            let s = src.at(x as i32, y as i32);
            pen.over(backdrop(bg, [s[0], s[1], s[2]]), i)
        });
        // Each circle can be taken apart; where one left, the background shows.
        let mut owner = Vec::new();
        if crate::pieces::active(ctx) {
            owner = vec![u32::MAX; w * h];
            for (k, &(x, y, r)) in circles.iter().enumerate() {
                let r = r + 1.0;
                let (x0, x1) = ((x - r).max(0.0) as usize, ((x + r).ceil() as usize).min(w));
                let (y0, y1) = ((y - r).max(0.0) as usize, ((y + r).ceil() as usize).min(h));
                for yy in y0..y1 {
                    for xx in x0..x1 {
                        if (xx as f32 + 0.5 - x).hypot(yy as f32 + 0.5 - y) <= r {
                            owner[yy * w + xx] = k as u32;
                        }
                    }
                }
            }
        }
        crate::pieces::finish_with(
            base,
            ctx,
            |x, y| {
                let o = owner[y as usize * w + x as usize];
                (o != u32::MAX).then_some(o)
            },
            |x, y| {
                let s = src.at(x as i32, y as i32);
                crate::pieces::rgba(backdrop(bg, [s[0], s[1], s[2]]), img.get_pixel(x, y)[3])
            },
        )
    }
}

/// Greedy random packing: circles of radius `rmin…want(x, y)` at least `gap` apart, the
/// big ones first; `budget` — how many places to try.
#[allow(clippy::too_many_arguments)]
fn pack(
    w: usize,
    h: usize,
    rmin: f32,
    rmax: f32,
    gap: f32,
    budget: u32,
    seed: u64,
    want: impl Fn(f32, f32) -> f32,
) -> Vec<(f32, f32, f32)> {
    let (wf, hf) = (w as f32, h as f32);
    // A negative gap lets the circles overlap; the grid cells stay a circle wide.
    let cell = (rmax * 2.0 + gap).max(rmax * 2.0 * 0.5).max(1.0);
    let cw = (wf / cell).ceil() as usize;
    let ch = (hf / cell).ceil() as usize;
    let mut grid: Vec<Vec<u32>> = vec![Vec::new(); cw * ch];
    let mut circles: Vec<(f32, f32, f32)> = Vec::new();
    let passes = 6u32;
    for pass in 0..passes {
        let cap = rmax * 0.62f32.powi(pass as i32);
        let tries = budget / passes;
        for t in 0..tries {
            let k = pass * 1_000_003 + t;
            let x = hash2(k, 1, seed ^ 0xC1) * wf;
            let y = hash2(k, 2, seed ^ 0xC1) * hf;
            let mut r = want(x, y).min(cap);
            let (gx, gy) = ((x / cell) as usize, (y / cell) as usize);
            let mut ok = true;
            'n: for yy in gy.saturating_sub(1)..=(gy + 1).min(ch - 1) {
                for xx in gx.saturating_sub(1)..=(gx + 1).min(cw - 1) {
                    for &j in &grid[yy * cw + xx] {
                        let (cx, cy, cr) = circles[j as usize];
                        let room = (cx - x).hypot(cy - y) - cr - gap;
                        if room < rmin {
                            ok = false;
                            break 'n;
                        }
                        r = r.min(room);
                    }
                }
            }
            if ok && r >= rmin {
                grid[gy.min(ch - 1) * cw + gx.min(cw - 1)].push(circles.len() as u32);
                circles.push((x, y, r));
            }
        }
    }
    circles
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry;
    use gc_core::params::defaults;

    fn ctx(pal: &gc_palette::Palette, phase: f32) -> EffectCtx<'_> {
        EffectCtx {
            palette: pal,
            seed: 4,
            phase,
            accel: None,
            scale: 1.0,
            objects: None,
            probe: None,
        }
    }

    fn picture() -> Image {
        Image::from_fn(120, 80, |x, y| {
            let d = ((x as f32 - 60.0).powi(2) + (y as f32 - 40.0).powi(2)).sqrt();
            let v = if d < 22.0 { 40 } else { 210 };
            let sq = (x > 10 && x < 30 && y > 50 && y < 70) as u8 * 120;
            image::Rgba([v, (x * 2) as u8 / 2 + sq, (y * 3) as u8, 255])
        })
    }

    #[test]
    fn geometry_effects_change_the_picture_move_and_are_deterministic() {
        let img = picture();
        let pal = gc_palette::find_builtin("Green Phosphor").unwrap().clone();
        let ids: Vec<_> = registry::all()
            .iter()
            .filter(|e| e.meta().category == Category::Geometry)
            .collect();
        assert_eq!(ids.len(), 7);
        for e in ids {
            let m = e.meta();
            let id = m.id;
            assert!(m.animated(), "{id} moves");
            let p = defaults(m.controls);
            let out = e.apply(&img, &ctx(&pal, 0.0), &p);
            assert_eq!(out.dimensions(), img.dimensions(), "{id}");
            assert_ne!(out.as_raw(), img.as_raw(), "{id} changes the picture");
            let again = e.apply(&img, &ctx(&pal, 0.0), &p);
            assert_eq!(out.as_raw(), again.as_raw(), "{id} is deterministic");
            let later = e.apply(&img, &ctx(&pal, 0.3), &p);
            assert_ne!(out.as_raw(), later.as_raw(), "{id} moves with the phase");
            let end = e.apply(&img, &ctx(&pal, 1.0), &p);
            let d: u64 = out
                .as_raw()
                .iter()
                .zip(end.as_raw())
                .map(|(a, b)| a.abs_diff(*b) as u64)
                .sum();
            assert!(
                d as f64 / out.as_raw().len() as f64 <= 1.0,
                "{id} loops back to the first frame"
            );
            let tiny = Image::from_pixel(1, 1, image::Rgba([9, 9, 9, 255]));
            assert_eq!(e.apply(&tiny, &ctx(&pal, 0.0), &p).dimensions(), (1, 1));
        }
    }

    #[test]
    fn every_option_draws_something() {
        let img = picture();
        let pal = gc_palette::find_builtin("Green Phosphor").unwrap().clone();
        for e in registry::all()
            .iter()
            .filter(|e| e.meta().category == Category::Geometry)
        {
            for c in e.meta().controls {
                if let gc_core::Control::Dropdown { options, .. } = &c.control {
                    for o in *options {
                        let p = defaults(e.meta().controls).with(c.id, *o);
                        let out = e.apply(&img, &ctx(&pal, 0.2), &p);
                        assert_ne!(out.as_raw(), img.as_raw(), "{} {}={o}", e.meta().id, c.id);
                    }
                }
            }
        }
    }

    #[test]
    fn delaunay_links_a_square_with_a_diagonal() {
        let e = delaunay(&[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.3)]);
        assert_eq!(e.len(), 5, "{e:?}");
    }

    #[test]
    fn packed_circles_never_overlap() {
        let c = pack(200, 150, 2.0, 30.0, 1.0, 20_000, 7, |x, _| {
            if x < 100.0 { 30.0 } else { 4.0 }
        });
        assert!(c.len() > 50, "{}", c.len());
        assert!(c.iter().any(|v| v.2 > 15.0) && c.iter().any(|v| v.2 < 5.0));
        for (i, a) in c.iter().enumerate() {
            for b in &c[i + 1..] {
                let d = (a.0 - b.0).hypot(a.1 - b.1);
                assert!(d >= a.2 + b.2 + 1.0 - 1e-3, "{a:?} {b:?}");
            }
        }
    }
}
