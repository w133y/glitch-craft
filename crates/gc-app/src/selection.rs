//! Виділення області: фігура (прямокутник / еліпс / ласо / перо) з розтушовуванням → маска документа.
use gc_core::Mask;

pub type Pt = [f32; 2];

/// Вузол пера: точка й дві ручки Безьє (зсуви від точки; нулі — кутовий вузол).
#[derive(Clone, Copy, Debug, PartialEq)]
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

    /// Гладкий вузол: вихідна ручка `h`, вхідна — дзеркальна.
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

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Rect {
        a: Pt,
        b: Pt,
    },
    Ellipse {
        a: Pt,
        b: Pt,
    },
    Lasso(Vec<Pt>),
    /// Контур пера; `round` 0–1 перетворює кутові вузли на дуги.
    Pen {
        nodes: Vec<PenNode>,
        round: f32,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Selection {
    pub shape: Shape,
    /// Радіус розтушовування, пікселі документа.
    pub feather: f32,
    pub inverted: bool,
}

const ELLIPSE_SEGMENTS: usize = 128;
const SUB: usize = 4;

fn bounds(a: Pt, b: Pt) -> (Pt, Pt) {
    (
        [a[0].min(b[0]), a[1].min(b[1])],
        [a[0].max(b[0]), a[1].max(b[1])],
    )
}

impl Shape {
    /// Контур як багатокутник (координати документа).
    pub fn polygon(&self) -> Vec<Pt> {
        match self {
            Shape::Rect { a, b } => {
                let (lo, hi) = bounds(*a, *b);
                vec![lo, [hi[0], lo[1]], hi, [lo[0], hi[1]]]
            }
            Shape::Ellipse { a, b } => {
                let (lo, hi) = bounds(*a, *b);
                let c = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
                let r = [(hi[0] - lo[0]) / 2.0, (hi[1] - lo[1]) / 2.0];
                (0..ELLIPSE_SEGMENTS)
                    .map(|i| {
                        let t = i as f32 / ELLIPSE_SEGMENTS as f32 * std::f32::consts::TAU;
                        [c[0] + r[0] * t.cos(), c[1] + r[1] * t.sin()]
                    })
                    .collect()
            }
            Shape::Lasso(p) => p.clone(),
            Shape::Pen { nodes, round } => pen_polyline(nodes, *round, true),
        }
    }

    /// Чи достатньо велика фігура, щоб бути виділенням (а не випадковим кліком).
    pub fn is_meaningful(&self) -> bool {
        let p = self.polygon();
        if p.len() < 3 {
            return false;
        }
        let (mut lo, mut hi) = (p[0], p[0]);
        for q in &p {
            lo = [lo[0].min(q[0]), lo[1].min(q[1])];
            hi = [hi[0].max(q[0]), hi[1].max(q[1])];
        }
        hi[0] - lo[0] >= 2.0 && hi[1] - lo[1] >= 2.0
    }
}

fn add(a: Pt, b: Pt) -> Pt {
    [a[0] + b[0], a[1] + b[1]]
}

fn dist(a: Pt, b: Pt) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

/// Точка на відрізку `a`→`b` за `d` пікселів від `a`.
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

/// Ламана контуру пера. Кутові вузли з `round` > 0 зрізаються дугою (квадратична
/// крива через кут) на частку `round` половини коротшого сусіднього відрізка.
/// Незамкнений контур (чернетка) кінцевих вузлів не заокруглює.
pub fn pen_polyline(nodes: &[PenNode], round: f32, closed: bool) -> Vec<Pt> {
    let n = nodes.len();
    if n == 0 {
        return Vec::new();
    }
    let round = round.clamp(0.0, 1.0);
    // Для кожного вузла: точка входу, точка виходу й дуга між ними.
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
    // У замкненому контурі остання точка збігається з першою.
    if closed && out.len() > 1 && dist(out[0], out[out.len() - 1]) < 1e-4 {
        out.pop();
    }
    out
}

/// Покриття багатокутника (even-odd) з антиаліасингом: 4 підрядки, точні горизонтальні відрізки.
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

/// Розмиття ≈ гаусом (3 проходи box blur по рядках і стовпцях).
fn blur(buf: &mut [f32], w: usize, h: usize, sigma: f32) {
    if sigma < 0.5 {
        return;
    }
    let mut tmp = vec![0f32; buf.len()];
    for r in gc_algos::util::gauss_box_radii(sigma) {
        if r == 0 {
            continue;
        }
        let norm = 1.0 / (2 * r + 1) as f32;
        // По рядках buf → tmp.
        for y in 0..h {
            let line = &buf[y * w..(y + 1) * w];
            let out = &mut tmp[y * w..(y + 1) * w];
            let at = |i: isize| line[i.clamp(0, w as isize - 1) as usize];
            let mut acc: f32 = (-(r as isize)..=r as isize).map(at).sum();
            for (x, o) in out.iter_mut().enumerate() {
                *o = acc * norm;
                acc += at(x as isize + r as isize + 1) - at(x as isize - r as isize);
            }
        }
        // По стовпцях tmp → buf.
        for x in 0..w {
            let at = |i: isize| tmp[i.clamp(0, h as isize - 1) as usize * w + x];
            let mut acc: f32 = (-(r as isize)..=r as isize).map(at).sum();
            for y in 0..h {
                buf[y * w + x] = acc * norm;
                acc += at(y as isize + r as isize + 1) - at(y as isize - r as isize);
            }
        }
    }
}

impl Selection {
    pub fn new(shape: Shape, feather: f32) -> Self {
        Self {
            shape,
            feather,
            inverted: false,
        }
    }

    pub fn mask(&self, w: u32, h: u32) -> Mask {
        let mut cov = coverage(&self.shape.polygon(), w, h);
        // Розмиття з радіусом `feather` (σ ≈ радіус / 2).
        blur(&mut cov, w as usize, h as usize, self.feather / 2.0);
        let data = cov
            .into_iter()
            .map(|c| {
                let v = (c.clamp(0.0, 1.0) * 255.0).round() as u8;
                if self.inverted { 255 - v } else { v }
            })
            .collect();
        Mask {
            width: w,
            height: h,
            data,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sum(m: &Mask) -> f64 {
        m.data.iter().map(|&v| v as f64 / 255.0).sum()
    }

    #[test]
    fn rect_area_and_antialiasing() {
        let s = Selection::new(
            Shape::Rect {
                a: [10.5, 4.0],
                b: [2.0, 20.0],
            },
            0.0,
        );
        let m = s.mask(32, 32);
        assert!((sum(&m) - 8.5 * 16.0).abs() < 0.5);
        assert_eq!(m.get(5, 10), 255);
        assert_eq!(m.get(20, 10), 0);
        assert!((120..=135).contains(&m.get(10, 10)), "{}", m.get(10, 10));
    }

    #[test]
    fn ellipse_area_and_inversion() {
        let mut s = Selection::new(
            Shape::Ellipse {
                a: [0.0, 0.0],
                b: [40.0, 20.0],
            },
            0.0,
        );
        let area = std::f64::consts::PI * 20.0 * 10.0;
        assert!((sum(&s.mask(40, 20)) - area).abs() / area < 0.01);
        s.inverted = true;
        assert!((sum(&s.mask(40, 20)) - (800.0 - area)).abs() / area < 0.02);
    }

    #[test]
    fn lasso_triangle_and_feather() {
        let tri = Shape::Lasso(vec![[0.0, 0.0], [40.0, 0.0], [0.0, 40.0]]);
        let hard = Selection::new(tri.clone(), 0.0).mask(40, 40);
        assert!((sum(&hard) - 800.0).abs() < 2.0);
        let soft = Selection::new(tri, 8.0).mask(40, 40);
        // Розтушовування майже не змінює площу всередині, але пом'якшує край.
        assert!(soft.get(19, 19) > 40 && soft.get(19, 19) < 215);
        // (22, 22) — за ~3,5 px від гіпотенузи зовні.
        assert!(soft.get(22, 22) > 0 && hard.get(22, 22) == 0);
    }

    fn square(round: f32) -> Shape {
        Shape::Pen {
            nodes: [[4.0, 4.0], [36.0, 4.0], [36.0, 36.0], [4.0, 36.0]]
                .map(PenNode::corner)
                .to_vec(),
            round,
        }
    }

    #[test]
    fn pen_square_and_rounding() {
        let hard = Selection::new(square(0.0), 0.0).mask(40, 40);
        assert!((sum(&hard) - 32.0 * 32.0).abs() < 1.0);
        // Повне заокруглення: кути стають дугами, площа менша за квадрат,
        // але більша за вписане коло.
        let round = Selection::new(square(1.0), 0.0).mask(40, 40);
        let a = sum(&round);
        assert!(
            a < 32.0 * 32.0 - 50.0 && a > std::f64::consts::PI * 256.0,
            "{a}"
        );
        assert_eq!(round.get(4, 4), 0);
        assert_eq!(round.get(20, 20), 255);
    }

    #[test]
    fn pen_smooth_nodes_bulge() {
        // Два гладкі вузли з ручками вгору / вниз — «лінза» замість відрізка.
        let lens = Shape::Pen {
            nodes: vec![
                PenNode::smooth([5.0, 20.0], [0.0, -14.0]),
                PenNode::smooth([35.0, 20.0], [0.0, 14.0]),
            ],
            round: 0.0,
        };
        let m = Selection::new(lens.clone(), 0.0).mask(40, 40);
        assert!(lens.is_meaningful());
        assert_eq!(m.get(20, 20), 255);
        assert_eq!(m.get(20, 2), 0);
        assert!(sum(&m) > 300.0);
        // Незамкнений контур: перша й остання точки — вузли.
        let open = pen_polyline(
            &[PenNode::corner([0.0, 0.0]), PenNode::corner([9.0, 0.0])],
            1.0,
            false,
        );
        assert_eq!(open, vec![[0.0, 0.0], [9.0, 0.0]]);
    }

    #[test]
    fn tiny_shapes_are_not_selections() {
        assert!(
            !Shape::Rect {
                a: [1.0, 1.0],
                b: [1.5, 9.0]
            }
            .is_meaningful()
        );
        assert!(!Shape::Lasso(vec![[0.0, 0.0], [5.0, 5.0]]).is_meaningful());
    }
}
