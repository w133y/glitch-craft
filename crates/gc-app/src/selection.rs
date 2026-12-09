//! Виділення області: фігура (прямокутник / еліпс / ласо / перо) з розтушовуванням → маска документа.
use gc_core::{Image, Mask};
use std::sync::Arc;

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
    /// Ділянка пікселів документа: чарівна паличка, сума чи різниця фігур.
    Pixels(Arc<PixelArea>),
}

/// Як поєднати нове виділення з наявним.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelOp {
    Replace,
    /// Shift: додати.
    Add,
    /// Alt: відняти.
    Subtract,
}

impl SelOp {
    pub fn from_modifiers(m: &eframe::egui::Modifiers) -> Self {
        if m.alt {
            SelOp::Subtract
        } else if m.shift {
            SelOp::Add
        } else {
            SelOp::Replace
        }
    }
}

/// Покриття 0–255 у розмірі документа й контур для «мурах».
#[derive(Debug, PartialEq)]
pub struct PixelArea {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
    /// Відрізки межі (координати документа), уже об'єднані в довгі лінії.
    pub outline: Vec<[Pt; 2]>,
}

/// Найбільше відрізків контуру: далі контур рахується на грубшій сітці.
const MAX_OUTLINE: usize = 40_000;

impl PixelArea {
    pub fn new(width: u32, height: u32, data: Vec<u8>) -> Self {
        let mut k = 1;
        let outline = loop {
            let o = outline(&data, width, height, k);
            if o.len() <= MAX_OUTLINE || k >= 64 {
                break o;
            }
            k *= 2;
        };
        Self {
            width,
            height,
            data,
            outline,
        }
    }
}

/// Межа ділянки (значення > 127) на сітці з кроком `k` пікселів: горизонтальні й вертикальні
/// відрізки, сусідні — злиті.
fn outline(data: &[u8], w: u32, h: u32, k: u32) -> Vec<[Pt; 2]> {
    let (gw, gh) = (w.div_ceil(k), h.div_ceil(k));
    let inside = |x: i64, y: i64| -> bool {
        if x < 0 || y < 0 || x >= gw as i64 || y >= gh as i64 {
            return false;
        }
        let (px, py) = (
            ((x as u32 * k + k / 2).min(w - 1)) as usize,
            ((y as u32 * k + k / 2).min(h - 1)) as usize,
        );
        data[py * w as usize + px] > 127
    };
    let kf = k as f32;
    let (wf, hf) = (w as f32, h as f32);
    let mut out = Vec::new();
    for y in 0..=gh as i64 {
        let mut run: Option<i64> = None;
        for x in 0..=gw as i64 {
            let edge = x < gw as i64 && inside(x, y - 1) != inside(x, y);
            match (edge, run) {
                (true, None) => run = Some(x),
                (false, Some(x0)) => {
                    let yy = (y as f32 * kf).min(hf);
                    out.push([[x0 as f32 * kf, yy], [(x as f32 * kf).min(wf), yy]]);
                    run = None;
                }
                _ => {}
            }
        }
    }
    for x in 0..=gw as i64 {
        let mut run: Option<i64> = None;
        for y in 0..=gh as i64 {
            let edge = y < gh as i64 && inside(x - 1, y) != inside(x, y);
            match (edge, run) {
                (true, None) => run = Some(y),
                (false, Some(y0)) => {
                    let xx = (x as f32 * kf).min(wf);
                    out.push([[xx, y0 as f32 * kf], [xx, (y as f32 * kf).min(hf)]]);
                    run = None;
                }
                _ => {}
            }
        }
    }
    out
}

/// Чарівна паличка: пікселі, колір яких відрізняється від клацнутого не більше ніж на
/// `tolerance` (за найбільшою різницею каналів RGB); `contiguous` — лише зв'язна ділянка.
pub fn magic_wand(img: &Image, at: [u32; 2], tolerance: u8, contiguous: bool) -> PixelArea {
    let (w, h) = img.dimensions();
    let mut data = vec![0u8; (w * h) as usize];
    if at[0] >= w || at[1] >= h {
        return PixelArea::new(w, h, data);
    }
    let seed = img.get_pixel(at[0], at[1]).0;
    let raw = img.as_raw();
    let close = |i: usize| -> bool {
        let p = &raw[i * 4..i * 4 + 3];
        (0..3).all(|c| p[c].abs_diff(seed[c]) <= tolerance)
    };
    if !contiguous {
        for (i, d) in data.iter_mut().enumerate() {
            if close(i) {
                *d = 255;
            }
        }
        return PixelArea::new(w, h, data);
    }
    // Заливка рядками: стек початкових точок.
    let (wu, hu) = (w as usize, h as usize);
    let mut stack = vec![(at[0] as usize, at[1] as usize)];
    while let Some((x, y)) = stack.pop() {
        let row = y * wu;
        if data[row + x] != 0 || !close(row + x) {
            continue;
        }
        let (mut l, mut r) = (x, x);
        while l > 0 && data[row + l - 1] == 0 && close(row + l - 1) {
            l -= 1;
        }
        while r + 1 < wu && data[row + r + 1] == 0 && close(row + r + 1) {
            r += 1;
        }
        data[row + l..=row + r].fill(255);
        for ny in [y.wrapping_sub(1), y + 1] {
            if ny >= hu {
                continue;
            }
            let nrow = ny * wu;
            let mut prev = false;
            for nx in l..=r {
                let ok = data[nrow + nx] == 0 && close(nrow + nx);
                if ok && !prev {
                    stack.push((nx, ny));
                }
                prev = ok;
            }
        }
    }
    PixelArea::new(w, h, data)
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
            Shape::Pixels(_) => Vec::new(),
        }
    }

    /// Чи достатньо велика фігура, щоб бути виділенням (а не випадковим кліком).
    pub fn is_meaningful(&self) -> bool {
        if let Shape::Pixels(a) = self {
            return a.data.iter().any(|&v| v > 127);
        }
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
        let mut cov = match &self.shape {
            Shape::Pixels(a) if (a.width, a.height) == (w, h) => {
                a.data.iter().map(|&v| v as f32 / 255.0).collect()
            }
            Shape::Pixels(_) => vec![0.0; (w * h) as usize],
            s => coverage(&s.polygon(), w, h),
        };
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

impl Selection {
    /// Поєднати з новим виділенням (`Replace` — просто нове). Порожній результат — `None`.
    pub fn combine(
        old: Option<&Selection>,
        op: SelOp,
        new: Selection,
        w: u32,
        h: u32,
    ) -> Option<Self> {
        let old = match (old, op) {
            (Some(o), SelOp::Add | SelOp::Subtract) => o,
            (None, SelOp::Subtract) => return None,
            _ => return new.shape.is_meaningful().then_some(new),
        };
        let (a, b) = (old.mask(w, h), new.mask(w, h));
        let data: Vec<u8> = a
            .data
            .iter()
            .zip(b.data.iter())
            .map(|(&a, &b)| match op {
                SelOp::Subtract => ((a as u16 * (255 - b as u16) + 127) / 255) as u8,
                _ => a.max(b),
            })
            .collect();
        let s = Selection::new(Shape::Pixels(Arc::new(PixelArea::new(w, h, data))), 0.0);
        s.shape.is_meaningful().then_some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_and_subtract_combine_masks() {
        let r = |a: Pt, b: Pt| Selection::new(Shape::Rect { a, b }, 0.0);
        let one = r([0.0, 0.0], [10.0, 10.0]);
        let both = Selection::combine(Some(&one), SelOp::Add, r([20.0, 0.0], [30.0, 10.0]), 40, 20)
            .unwrap();
        let m = both.mask(40, 20);
        assert_eq!((m.get(5, 5), m.get(25, 5), m.get(15, 5)), (255, 255, 0));
        let cut = Selection::combine(
            Some(&both),
            SelOp::Subtract,
            r([0.0, 0.0], [5.0, 10.0]),
            40,
            20,
        )
        .unwrap();
        let m = cut.mask(40, 20);
        assert_eq!((m.get(2, 5), m.get(7, 5), m.get(25, 5)), (0, 255, 255));
        assert!(Selection::combine(Some(&one), SelOp::Subtract, one.clone(), 40, 20).is_none());
        // Контур — 2 прямокутники по 4 сторони після вирізання.
        let Shape::Pixels(a) = &cut.shape else {
            panic!()
        };
        assert_eq!(a.outline.len(), 8);
        let mut inv = cut.clone();
        inv.inverted = true;
        assert_eq!(inv.mask(40, 20).get(2, 5), 255);
    }

    #[test]
    fn magic_wand_fills_similar_connected_pixels() {
        // Два однакові червоні квадрати, розділені синім.
        let img = Image::from_fn(30, 10, |x, _| {
            if (10..20).contains(&x) {
                image::Rgba([0, 0, 255, 255])
            } else {
                image::Rgba([200 + (x % 3) as u8, 10, 10, 255])
            }
        });
        let a = magic_wand(&img, [2, 5], 8, true);
        let inside = |a: &PixelArea, x: u32| a.data[(5 * 30 + x) as usize] == 255;
        assert!(inside(&a, 0) && inside(&a, 9) && !inside(&a, 10) && !inside(&a, 25));
        let all = magic_wand(&img, [2, 5], 8, false);
        assert!(inside(&all, 25) && !inside(&all, 15));
        let strict = magic_wand(&img, [0, 5], 0, true);
        assert!(inside(&strict, 0) && !inside(&strict, 1));
    }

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
