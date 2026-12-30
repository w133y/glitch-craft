//! The pen path: Bézier nodes, a polyline with rounded corners, polygon coverage
//! and the path layer (fill and stroke).
use gc_palette::Rgb;
use serde::{Deserialize, Serialize};

pub type Pt = [f32; 2];

const SUB: usize = 4;

/// A pen node: a point and two Bézier handles (offsets from the point; zeros — a corner node).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PenNode {
    pub p: Pt,
    pub h_in: Pt,
    pub h_out: Pt,
}

impl PenNode {
    pub fn corner(p: Pt) -> Self {
        Self {
            p,
            h_in: [0.0; 2],
            h_out: [0.0; 2],
        }
    }

    /// A smooth node: the outgoing handle `h`, the incoming one mirrored.
    pub fn smooth(p: Pt, h: Pt) -> Self {
        Self {
            p,
            h_in: [-h[0], -h[1]],
            h_out: h,
        }
    }

    pub fn is_corner(&self) -> bool {
        self.h_in == [0.0; 2] && self.h_out == [0.0; 2]
    }
}

fn add(a: Pt, b: Pt) -> Pt {
    [a[0] + b[0], a[1] + b[1]]
}

fn sub(a: Pt, b: Pt) -> Pt {
    [a[0] - b[0], a[1] - b[1]]
}

fn lerp(a: Pt, b: Pt, t: f32) -> Pt {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

fn len(v: Pt) -> f32 {
    (v[0] * v[0] + v[1] * v[1]).sqrt()
}

/// The handle opposite to `h`, `l` long.
fn opposite(h: Pt, l: f32) -> Pt {
    let k = l / len(h).max(1e-6);
    [-h[0] * k, -h[1] * k]
}

impl PenNode {
    /// Both handles on one line through the node, to its two sides.
    pub fn is_smooth(&self) -> bool {
        let (a, b) = (self.h_in, self.h_out);
        let (la, lb) = (len(a), len(b));
        if la < 1e-3 || lb < 1e-3 {
            return false;
        }
        (a[0] * b[0] + a[1] * b[1]) / (la * lb) < -0.9995
    }

    /// Turn or stretch a handle (`out` — the outgoing one). A smooth node stays smooth: the
    /// opposite handle turns too and keeps its length (equal handles stay equal). With `free`,
    /// or on a node with a corner, the opposite handle stays where it is.
    pub fn set_handle(&mut self, out: bool, h: Pt, free: bool) {
        let smooth = self.is_smooth() && !free;
        let (this, other) = if out {
            (&mut self.h_out, &mut self.h_in)
        } else {
            (&mut self.h_in, &mut self.h_out)
        };
        if smooth {
            let (a, b) = (len(*this), len(*other));
            let equal = (a - b).abs() < 0.01 * a.max(1.0);
            *other = opposite(h, if equal { len(h) } else { b });
        }
        *this = h;
    }
}

/// How many segments a path of `n` nodes has.
pub fn segments(n: usize, closed: bool) -> usize {
    match (n, closed) {
        (0 | 1, _) => 0,
        (n, true) => n,
        (n, false) => n - 1,
    }
}

/// Segment `i` (from node `i` to the next one) as a cubic curve; corner rounding is not counted.
pub fn segment(nodes: &[PenNode], i: usize) -> [Pt; 4] {
    let (a, b) = (nodes[i], nodes[(i + 1) % nodes.len()]);
    [a.p, add(a.p, a.h_out), add(b.p, b.h_in), b.p]
}

fn straight(nodes: &[PenNode], i: usize) -> bool {
    nodes[i].h_out == [0.0; 2] && nodes[(i + 1) % nodes.len()].h_in == [0.0; 2]
}

/// The point of cubic curve `c` at `t`.
pub fn cubic_at(c: &[Pt; 4], t: f32) -> Pt {
    let (a, b, d) = (
        lerp(c[0], c[1], t),
        lerp(c[1], c[2], t),
        lerp(c[2], c[3], t),
    );
    lerp(lerp(a, b, t), lerp(b, d, t), t)
}

/// The place of a path nearest to a point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Near {
    pub segment: usize,
    pub t: f32,
    pub p: Pt,
    pub dist: f32,
}

/// The place of the path nearest to `q`; `None` — the path has no segments.
pub fn nearest(nodes: &[PenNode], closed: bool, q: Pt) -> Option<Near> {
    let mut best: Option<Near> = None;
    for i in 0..segments(nodes.len(), closed) {
        let c = segment(nodes, i);
        let line = straight(nodes, i);
        let at = |t: f32| {
            if line {
                lerp(c[0], c[3], t)
            } else {
                cubic_at(&c, t)
            }
        };
        const N: usize = 48;
        let (mut t, mut d) = (0.0, f32::INFINITY);
        for k in 0..=N {
            let u = k as f32 / N as f32;
            let e = dist(at(u), q);
            if e < d {
                (t, d) = (u, e);
            }
        }
        // Closer and closer around the best sample.
        let mut step = 1.0 / N as f32;
        for _ in 0..12 {
            step *= 0.5;
            for u in [(t - step).max(0.0), (t + step).min(1.0)] {
                let e = dist(at(u), q);
                if e < d {
                    (t, d) = (u, e);
                }
            }
        }
        if best.is_none_or(|b| d < b.dist) {
            best = Some(Near {
                segment: i,
                t,
                p: at(t),
                dist: d,
            });
        }
    }
    best
}

/// Add a node to segment `i` at `t` without changing the path's form. Returns its index.
pub fn split(nodes: &mut Vec<PenNode>, i: usize, t: f32) -> usize {
    let c = segment(nodes, i);
    if straight(nodes, i) {
        nodes.insert(i + 1, PenNode::corner(lerp(c[0], c[3], t)));
        return i + 1;
    }
    let j = (i + 1) % nodes.len();
    let (a, b, d) = (
        lerp(c[0], c[1], t),
        lerp(c[1], c[2], t),
        lerp(c[2], c[3], t),
    );
    let (e, f) = (lerp(a, b, t), lerp(b, d, t));
    let p = lerp(e, f, t);
    nodes[i].h_out = sub(a, c[0]);
    nodes[j].h_in = sub(d, c[3]);
    nodes.insert(
        i + 1,
        PenNode {
            p,
            h_in: sub(e, p),
            h_out: sub(f, p),
        },
    );
    i + 1
}

/// Bend segment `i` by dragging its point at `t` by `d`: the handles of its two ends follow
/// (smooth ends stay smooth).
pub fn bend(nodes: &mut [PenNode], i: usize, t: f32, d: Pt) {
    let j = (i + 1) % nodes.len();
    if i == j {
        return;
    }
    let t = t.clamp(0.05, 0.95);
    // How much of the pull the far end takes: none near the first end, all near the second.
    let w = if t <= 1.0 / 6.0 {
        0.0
    } else if t <= 0.5 {
        ((6.0 * t - 1.0) / 2.0).powi(3) / 2.0
    } else if t <= 5.0 / 6.0 {
        (1.0 - ((6.0 * (1.0 - t) - 1.0) / 2.0).powi(3)) / 2.0 + 0.5
    } else {
        1.0
    };
    let a = (1.0 - w) / (3.0 * t * (1.0 - t) * (1.0 - t));
    let b = w / (3.0 * t * t * (1.0 - t));
    if straight(nodes, i) {
        // A line gets handles on itself first: it bends evenly.
        let v = sub(nodes[j].p, nodes[i].p);
        nodes[i].h_out = [v[0] / 3.0, v[1] / 3.0];
        nodes[j].h_in = [-v[0] / 3.0, -v[1] / 3.0];
    }
    let (h0, h1) = (nodes[i].h_out, nodes[j].h_in);
    nodes[i].set_handle(true, add(h0, [d[0] * a, d[1] * a]), false);
    nodes[j].set_handle(false, add(h1, [d[0] * b, d[1] * b]), false);
}

/// A corner becomes smooth, with handles along its neighbours; a node with handles becomes
/// a corner.
pub fn convert(nodes: &mut [PenNode], i: usize, closed: bool) {
    let n = nodes.len();
    if !nodes[i].is_corner() {
        nodes[i] = PenNode::corner(nodes[i].p);
        return;
    }
    let p = nodes[i].p;
    let prev = (closed || i > 0).then(|| nodes[(i + n - 1) % n].p);
    let next = (closed || i + 1 < n).then(|| nodes[(i + 1) % n].p);
    let v = match (prev, next) {
        (Some(a), Some(b)) => sub(b, a),
        (None, Some(b)) => sub(b, p),
        (Some(a), None) => sub(p, a),
        _ => return,
    };
    let l = len(v);
    if n < 2 || l < 1e-3 {
        return;
    }
    let along = |d: f32| [v[0] / l * d / 3.0, v[1] / l * d / 3.0];
    let out = dist(p, next.or(prev).unwrap_or(p));
    let inn = dist(p, prev.or(next).unwrap_or(p));
    nodes[i].h_out = along(out);
    nodes[i].h_in = along(-inn);
}

/// The vector nearest to `v` among the directions every 45°.
pub fn snap45(v: Pt) -> Pt {
    let step = std::f32::consts::FRAC_PI_4;
    let a = (v[1].atan2(v[0]) / step).round() * step;
    let (s, c) = a.sin_cos();
    let l = v[0] * c + v[1] * s;
    [c * l, s * l]
}

fn dist(a: Pt, b: Pt) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

/// A point on segment `a`→`b` at `d` pixels from `a`.
fn toward(a: Pt, b: Pt, d: f32) -> Pt {
    let l = dist(a, b).max(1e-6);
    [a[0] + (b[0] - a[0]) * d / l, a[1] + (b[1] - a[1]) * d / l]
}

fn cubic(out: &mut Vec<Pt>, p0: Pt, c1: Pt, c2: Pt, p3: Pt) {
    let n = ((dist(p0, c1) + dist(c1, c2) + dist(c2, p3)) / 4.0).clamp(4.0, 96.0) as usize;
    for i in 1..=n {
        let t = i as f32 / n as f32;
        let u = 1.0 - t;
        let (b0, b1, b2, b3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
        out.push([
            b0 * p0[0] + b1 * c1[0] + b2 * c2[0] + b3 * p3[0],
            b0 * p0[1] + b1 * c1[1] + b2 * c2[1] + b3 * p3[1],
        ]);
    }
}

/// The pen path polyline. Corner nodes with `round` > 0 are cut with an arc (a quadratic
/// curve through the corner) at a `round` fraction of half the shorter neighbouring segment.
/// An open path (a draft) does not round its end nodes.
pub fn pen_polyline(nodes: &[PenNode], round: f32, closed: bool) -> Vec<Pt> {
    let n = nodes.len();
    if n == 0 {
        return Vec::new();
    }
    let round = round.clamp(0.0, 1.0);
    // For each node: the entry point, the exit point and the arc between them.
    let ends: Vec<(Pt, Pt, Vec<Pt>)> = (0..n)
        .map(|i| {
            let q = nodes[i];
            let has_nb = closed || (i > 0 && i + 1 < n);
            if round <= 0.0 || !q.is_corner() || !has_nb || n < 3 {
                return (q.p, q.p, Vec::new());
            }
            let (prev, next) = (nodes[(i + n - 1) % n].p, nodes[(i + 1) % n].p);
            let d = round * 0.5 * dist(q.p, prev).min(dist(q.p, next));
            let (a, b) = (toward(q.p, prev, d), toward(q.p, next, d));
            let arc = (1..12)
                .map(|k| {
                    let t = k as f32 / 12.0;
                    let u = 1.0 - t;
                    [
                        u * u * a[0] + 2.0 * u * t * q.p[0] + t * t * b[0],
                        u * u * a[1] + 2.0 * u * t * q.p[1] + t * t * b[1],
                    ]
                })
                .collect();
            (a, b, arc)
        })
        .collect();
    let mut out = Vec::new();
    let segs = if closed { n } else { n - 1 };
    out.push(ends[0].0);
    for i in 0..n {
        let (a, b, arc) = &ends[i];
        if a != b {
            out.extend(arc);
            out.push(*b);
        }
        if i >= segs {
            break;
        }
        let j = (i + 1) % n;
        let (p0, p3) = (*b, ends[j].0);
        if nodes[i].h_out == [0.0; 2] && nodes[j].h_in == [0.0; 2] {
            out.push(p3);
        } else {
            cubic(
                &mut out,
                p0,
                add(p0, nodes[i].h_out),
                add(p3, nodes[j].h_in),
                p3,
            );
        }
    }
    // In a closed path the last point coincides with the first.
    if closed && out.len() > 1 && dist(out[0], out[out.len() - 1]) < 1e-4 {
        out.pop();
    }
    out
}

/// Polygon coverage (even-odd) with anti-aliasing: 4 sub-rows, exact horizontal spans.
pub fn coverage(poly: &[Pt], w: u32, h: u32) -> Vec<f32> {
    let (w_us, h_us) = (w as usize, h as usize);
    let mut cov = vec![0f32; w_us * h_us];
    if poly.len() < 3 {
        return cov;
    }
    let ymin = poly
        .iter()
        .map(|p| p[1])
        .fold(f32::INFINITY, f32::min)
        .floor()
        .max(0.0) as usize;
    let ymax = (poly
        .iter()
        .map(|p| p[1])
        .fold(f32::NEG_INFINITY, f32::max)
        .ceil() as isize)
        .clamp(0, h as isize) as usize;
    let mut xs = Vec::new();
    for y in ymin..ymax {
        let row = &mut cov[y * w_us..(y + 1) * w_us];
        for sub in 0..SUB {
            let sy = y as f32 + (sub as f32 + 0.5) / SUB as f32;
            xs.clear();
            for i in 0..poly.len() {
                let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
                if (p[1] <= sy) != (q[1] <= sy) {
                    xs.push(p[0] + (sy - p[1]) / (q[1] - p[1]) * (q[0] - p[0]));
                }
            }
            xs.sort_by(f32::total_cmp);
            for &[a, b] in xs.as_chunks::<2>().0 {
                let (x0, x1) = (a.clamp(0.0, w as f32), b.clamp(0.0, w as f32));
                if x1 <= x0 {
                    continue;
                }
                let (first, last) = (x0.floor() as usize, (x1.ceil() as usize).min(w_us));
                for (px, c) in row.iter_mut().enumerate().take(last).skip(first) {
                    let o = x1.min(px as f32 + 1.0) - x0.max(px as f32);
                    if o > 0.0 {
                        *c += o / SUB as f32;
                    }
                }
            }
        }
    }
    cov
}

/// A path layer: pen nodes with a fill and / or a stroke.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PathLayer {
    pub nodes: Vec<PenNode>,
    pub closed: bool,
    /// Corner rounding 0–1.
    pub round: f32,
    pub fill: Option<Rgb>,
    /// A gradient in place of the fill colour (over the path's bounds); only with `fill`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fill_gradient: Option<crate::text::Fill>,
    pub stroke: Option<Rgb>,
    /// Stroke width, document pixels.
    pub width: f32,
}

impl Default for PathLayer {
    fn default() -> Self {
        Self {
            nodes: Vec::new(),
            closed: true,
            round: 0.0,
            fill: None,
            fill_gradient: None,
            stroke: Some(Rgb(255, 255, 255)),
            width: 4.0,
        }
    }
}

impl PathLayer {
    pub fn polyline(&self) -> Vec<Pt> {
        pen_polyline(&self.nodes, self.round, self.closed)
    }

    /// Clamp values from a file: finite coordinates, width and rounding within bounds.
    pub fn sanitize(&mut self) {
        let fin = |v: [f32; 2]| v.iter().all(|c| c.is_finite() && c.abs() < 1e7);
        self.nodes
            .retain(|n| fin(n.p) && fin(n.h_in) && fin(n.h_out));
        self.nodes.truncate(10_000);
        self.width = if self.width.is_finite() {
            self.width.clamp(0.5, 1000.0)
        } else {
            4.0
        };
        self.round = if self.round.is_finite() {
            self.round.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if let Some(g) = &mut self.fill_gradient {
            if matches!(g, crate::text::Fill::Solid { .. }) {
                self.fill_gradient = None;
            } else {
                crate::style::sanitize_fill(g);
            }
        }
    }

    /// Move the whole path.
    pub fn translate(&mut self, dx: f32, dy: f32) {
        for n in &mut self.nodes {
            n.p = [n.p[0] + dx, n.p[1] + dy];
        }
    }

    /// Scale the coordinates and width (a reduced preview).
    pub fn scale(&mut self, s: f32) {
        for n in &mut self.nodes {
            n.p = [n.p[0] * s, n.p[1] * s];
            n.h_in = [n.h_in[0] * s, n.h_in[1] * s];
            n.h_out = [n.h_out[0] * s, n.h_out[1] * s];
        }
        self.width *= s;
    }
}

/// The coverage of a polyline stroke of width `width` in the document rectangle `(x0, y0, w, h)`.
pub fn stroke_coverage(
    line: &[Pt],
    closed: bool,
    width: f32,
    rect: (i32, i32, u32, u32),
) -> Vec<f32> {
    let (x0, y0, w, h) = rect;
    let mut cov = vec![0f32; (w * h) as usize];
    let r = width.max(0.5) / 2.0;
    let n = line.len();
    let segs = if closed && n > 2 {
        n
    } else {
        n.saturating_sub(1)
    };
    let mut seg = |a: Pt, b: Pt| {
        let lo = [a[0].min(b[0]) - r - 1.0, a[1].min(b[1]) - r - 1.0];
        let hi = [a[0].max(b[0]) + r + 1.0, a[1].max(b[1]) + r + 1.0];
        let (ax, ay) = (
            (lo[0].floor() as i32 - x0).max(0),
            (lo[1].floor() as i32 - y0).max(0),
        );
        let (bx, by) = (
            (hi[0].ceil() as i32 - x0).min(w as i32),
            (hi[1].ceil() as i32 - y0).min(h as i32),
        );
        let d = [b[0] - a[0], b[1] - a[1]];
        let len2 = (d[0] * d[0] + d[1] * d[1]).max(1e-9);
        for y in ay..by {
            for x in ax..bx {
                let p = [(x + x0) as f32 + 0.5, (y + y0) as f32 + 0.5];
                let t = (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / len2).clamp(0.0, 1.0);
                let q = [a[0] + d[0] * t - p[0], a[1] + d[1] * t - p[1]];
                let c = (r - (q[0] * q[0] + q[1] * q[1]).sqrt() + 0.5).clamp(0.0, 1.0);
                let i = (y as u32 * w + x as u32) as usize;
                if c > cov[i] {
                    cov[i] = c;
                }
            }
        }
    };
    if n == 1 {
        seg(line[0], line[0]);
    }
    for i in 0..segs {
        seg(line[i], line[(i + 1) % n]);
    }
    cov
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stroke_covers_segment_with_round_caps() {
        let c = stroke_coverage(&[[2.0, 5.0], [18.0, 5.0]], false, 4.0, (0, 0, 20, 10));
        let at = |x: usize, y: usize| c[y * 20 + x];
        assert_eq!(at(10, 5), 1.0);
        assert_eq!(at(10, 9), 0.0);
        assert!(at(10, 3) > 0.4);
        assert_eq!(at(19, 9), 0.0);
    }

    fn curve() -> Vec<PenNode> {
        vec![
            PenNode::smooth([0.0, 0.0], [10.0, -20.0]),
            PenNode::smooth([60.0, 0.0], [10.0, 20.0]),
            PenNode::corner([60.0, 60.0]),
        ]
    }

    #[test]
    fn a_node_added_on_a_segment_keeps_the_form() {
        for (seg, t) in [(0, 0.3), (1, 0.7), (2, 0.5)] {
            let before = curve();
            let mut nodes = curve();
            let want = cubic_at(&segment(&before, seg), t);
            let i = split(&mut nodes, seg, t);
            assert_eq!((i, nodes.len()), (seg + 1, 4));
            assert!(dist(nodes[i].p, want) < 1e-3);
            // Every point of the new path is on the old one.
            for p in pen_polyline(&nodes, 0.0, true) {
                let n = nearest(&before, true, p).unwrap();
                assert!(n.dist < 0.05, "{p:?} is {} away", n.dist);
            }
        }
        // On a straight line — a corner.
        let mut line = vec![PenNode::corner([0.0, 0.0]), PenNode::corner([10.0, 0.0])];
        let i = split(&mut line, 0, 0.25);
        assert_eq!(line[i], PenNode::corner([2.5, 0.0]));
    }

    #[test]
    fn nearest_finds_the_segment_and_its_point() {
        let sq = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]].map(PenNode::corner);
        let n = nearest(&sq, true, [-1.0, 4.0]).unwrap();
        assert_eq!(n.segment, 3);
        assert!((n.p[1] - 4.0).abs() < 0.01 && (n.dist - 1.0).abs() < 0.01);
        assert_eq!(nearest(&sq, false, [-1.0, 4.0]).unwrap().segment, 0);
        assert!(nearest(&sq[..1], true, [0.0, 0.0]).is_none());
    }

    #[test]
    fn a_bent_segment_follows_the_pointer() {
        for t in [0.2, 0.5, 0.8] {
            let mut nodes = curve();
            let at = cubic_at(&segment(&nodes, 0), t);
            bend(&mut nodes, 0, t, [3.0, 7.0]);
            let now = cubic_at(&segment(&nodes, 0), t);
            assert!(dist(now, [at[0] + 3.0, at[1] + 7.0]) < 0.01, "{t}: {now:?}");
            assert!(nodes[0].is_smooth() && nodes[1].is_smooth());
        }
        let mut line = vec![PenNode::corner([0.0, 0.0]), PenNode::corner([30.0, 0.0])];
        bend(&mut line, 0, 0.5, [0.0, 6.0]);
        assert!(dist(cubic_at(&segment(&line, 0), 0.5), [15.0, 6.0]) < 0.01);
    }

    #[test]
    fn handles_mirror_turn_or_break() {
        let mut n = PenNode::smooth([0.0, 0.0], [10.0, 0.0]);
        n.set_handle(true, [0.0, 20.0], false);
        assert!(dist(n.h_in, [0.0, -20.0]) < 1e-3, "equal ones stay equal");
        n.h_in = [0.0, -5.0];
        n.set_handle(true, [30.0, 0.0], false);
        assert!(dist(n.h_in, [-5.0, 0.0]) < 1e-3, "turned, its length kept");
        n.set_handle(true, [0.0, 30.0], true);
        assert!(dist(n.h_in, [-5.0, 0.0]) < 1e-3 && !n.is_smooth());
        n.set_handle(false, [7.0, 7.0], false);
        assert_eq!(n.h_out, [0.0, 30.0], "a broken one stays broken");
    }

    #[test]
    fn corners_and_smooth_nodes_convert_into_each_other() {
        let mut sq = [[0.0, 0.0], [30.0, 0.0], [30.0, 30.0], [0.0, 30.0]].map(PenNode::corner);
        convert(&mut sq, 1, true);
        assert!(sq[1].is_smooth());
        assert!(sq[1].h_out[0] > 0.0 && sq[1].h_out[1] > 0.0, "{:?}", sq[1]);
        convert(&mut sq, 1, true);
        assert!(sq[1].is_corner());
        convert(&mut sq, 0, false);
        assert!(sq[0].h_out[0] > 0.0 && sq[0].h_out[1] == 0.0);
        assert!(dist(snap45([10.0, 1.0]), [10.0, 0.0]) < 1e-3);
        assert!((snap45([5.0, 6.0])[0] - snap45([5.0, 6.0])[1]).abs() < 1e-3);
    }

    #[test]
    fn path_layer_roundtrips_and_transforms() {
        let mut l = PathLayer {
            nodes: vec![
                PenNode::corner([0.0, 0.0]),
                PenNode::smooth([10.0, 0.0], [2.0, 2.0]),
            ],
            ..Default::default()
        };
        let j = serde_json::to_string(&l).unwrap();
        assert_eq!(serde_json::from_str::<PathLayer>(&j).unwrap(), l);
        l.translate(5.0, 1.0);
        l.scale(0.5);
        assert_eq!(l.nodes[1].p, [7.5, 0.5]);
        assert_eq!(l.nodes[1].h_out, [1.0, 1.0]);
        assert_eq!(l.width, 2.0);
    }
}
