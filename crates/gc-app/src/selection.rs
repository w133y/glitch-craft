//! Виділення області: фігура (прямокутник / еліпс / ласо) з розтушовуванням → маска документа.
use gc_core::Mask;

pub type Pt = [f32; 2];

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Rect { a: Pt, b: Pt },
    Ellipse { a: Pt, b: Pt },
    Lasso(Vec<Pt>),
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
