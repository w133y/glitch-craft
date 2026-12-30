//! Area selection: a shape (rectangle / ellipse / lasso / pen) with feathering → a document mask.
pub use gc_core::path::{PenNode, Pt, coverage, pen_polyline};
use gc_core::{Image, Mask};
use std::sync::Arc;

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
    /// A pen path; `round` 0–1 turns corner nodes into arcs.
    Pen {
        nodes: Vec<PenNode>,
        round: f32,
    },
    /// An area of document pixels: magic wand, union or difference of shapes.
    Pixels(Arc<PixelArea>),
}

/// How to combine a new selection with the existing one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelOp {
    Replace,
    /// Shift: add.
    Add,
    /// Alt: subtract.
    Subtract,
    /// Shift+Alt: keep only where both are.
    Intersect,
}

impl SelOp {
    pub const ALL: [SelOp; 4] = [
        SelOp::Replace,
        SelOp::Add,
        SelOp::Subtract,
        SelOp::Intersect,
    ];

    /// The keys held at the start of a drag win over the mode chosen in the options bar.
    pub fn from_modifiers(m: &eframe::egui::Modifiers, mode: SelOp) -> Self {
        match (m.shift, m.alt) {
            (true, true) => SelOp::Intersect,
            (false, true) => SelOp::Subtract,
            (true, false) => SelOp::Add,
            _ => mode,
        }
    }

    /// The translation key of the options bar button.
    pub fn button(self) -> &'static str {
        match self {
            SelOp::Replace => "sel-mode-new",
            SelOp::Add => "sel-mode-add",
            SelOp::Subtract => "sel-mode-sub",
            SelOp::Intersect => "sel-mode-intersect",
        }
    }
}

/// Coverage 0–255 at document size and the outline for the "marching ants".
#[derive(Debug, PartialEq)]
pub struct PixelArea {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
    /// Border segments (document coordinates), already merged into long lines.
    pub outline: Vec<[Pt; 2]>,
}

/// The most outline segments: beyond that the outline is computed on a coarser grid.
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

/// The border of the area (values > 127) on a grid with a `k` pixel step: horizontal and vertical
/// segments, neighbouring ones merged.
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

/// Magic wand: pixels whose colour differs from the clicked one by at most
/// `tolerance` (by the largest RGB channel difference); `contiguous` — the connected area only.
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
    // Scanline fill: a stack of seed points.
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
    /// Feather radius, document pixels.
    pub feather: f32,
    pub inverted: bool,
}

const ELLIPSE_SEGMENTS: usize = 128;

/// Whether `p` is inside a closed outline (even-odd).
pub fn in_polygon(line: &[Pt], p: Pt) -> bool {
    let mut inside = false;
    let mut b = match line.last() {
        Some(&b) => b,
        None => return false,
    };
    for &a in line {
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
        {
            inside = !inside;
        }
        b = a;
    }
    inside
}

fn bounds(a: Pt, b: Pt) -> (Pt, Pt) {
    (
        [a[0].min(b[0]), a[1].min(b[1])],
        [a[0].max(b[0]), a[1].max(b[1])],
    )
}

impl Shape {
    /// The outline as a polygon (document coordinates).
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

    /// Whether a shape is large enough to be a selection (and not an accidental click).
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

/// A blur ≈ Gaussian (3 box blur passes over rows and columns).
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
        // Rows buf → tmp.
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
        // Columns tmp → buf.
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

    /// Whether the place is selected (feathering aside).
    pub fn contains(&self, p: Pt) -> bool {
        let inside = match &self.shape {
            Shape::Pixels(a) => {
                p[0] >= 0.0
                    && p[1] >= 0.0
                    && p[0] < a.width as f32
                    && p[1] < a.height as f32
                    && a.data[p[1] as usize * a.width as usize + p[0] as usize] > 127
            }
            s => in_polygon(&s.polygon(), p),
        };
        inside != self.inverted
    }

    /// The same area moved by whole pixels (an area of pixels loses what goes past the edges).
    pub fn moved(&self, dx: f32, dy: f32) -> Self {
        let at = |p: &Pt| [p[0] + dx, p[1] + dy];
        let shape = match &self.shape {
            Shape::Rect { a, b } => Shape::Rect { a: at(a), b: at(b) },
            Shape::Ellipse { a, b } => Shape::Ellipse { a: at(a), b: at(b) },
            Shape::Lasso(p) => Shape::Lasso(p.iter().map(at).collect()),
            Shape::Pen { nodes, round } => Shape::Pen {
                nodes: nodes
                    .iter()
                    .map(|n| PenNode { p: at(&n.p), ..*n })
                    .collect(),
                round: *round,
            },
            Shape::Pixels(a) => {
                let (w, h) = (a.width as i64, a.height as i64);
                let (sx, sy) = (dx.round() as i64, dy.round() as i64);
                let mut data = vec![0u8; a.data.len()];
                for y in 0..h {
                    let from = y - sy;
                    if from < 0 || from >= h {
                        continue;
                    }
                    let (x0, x1) = (sx.clamp(0, w), (w + sx).clamp(0, w));
                    if x0 < x1 {
                        let src = (from * w + x0 - sx) as usize;
                        let n = (x1 - x0) as usize;
                        let dst = (y * w + x0) as usize;
                        data[dst..dst + n].copy_from_slice(&a.data[src..src + n]);
                    }
                }
                Shape::Pixels(Arc::new(PixelArea::new(a.width, a.height, data)))
            }
        };
        Self {
            shape,
            ..self.clone()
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
        // A blur with radius `feather` (σ ≈ radius / 2).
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
    /// Combine with a new selection (`Replace` — just the new one). An empty result — `None`.
    pub fn combine(
        old: Option<&Selection>,
        op: SelOp,
        new: Selection,
        w: u32,
        h: u32,
    ) -> Option<Self> {
        let old = match (old, op) {
            (Some(o), SelOp::Add | SelOp::Subtract | SelOp::Intersect) => o,
            (None, SelOp::Subtract | SelOp::Intersect) => return None,
            _ => return new.shape.is_meaningful().then_some(new),
        };
        let (a, b) = (old.mask(w, h), new.mask(w, h));
        let data: Vec<u8> = a
            .data
            .iter()
            .zip(b.data.iter())
            .map(|(&a, &b)| match op {
                SelOp::Subtract => ((a as u16 * (255 - b as u16) + 127) / 255) as u8,
                SelOp::Intersect => a.min(b),
                _ => a.max(b),
            })
            .collect();
        let s = Selection::new(Shape::Pixels(Arc::new(PixelArea::new(w, h, data))), 0.0);
        s.shape.is_meaningful().then_some(s)
    }
}

/// Spread (`grow`) or shrink the 0–255 coverage by `r` pixels: the largest / smallest value
/// within a square of side 2r+1 (rows, then columns; each in linear time).
fn morph(data: &mut [u8], w: usize, h: usize, r: usize, grow: bool) {
    if r == 0 || w == 0 || h == 0 {
        return;
    }
    let pick = |a: u8, b: u8| if grow { a.max(b) } else { a.min(b) };
    // Outside the picture: nothing for growing, the edge stays for shrinking (as in Photoshop).
    let pad = if grow { 0u8 } else { 255u8 };
    let run = |line: &[u8], out: &mut Vec<u8>| {
        // A monotonic queue of indices over the window [i − r, i + r].
        let n = line.len() as isize;
        let at = |i: isize| {
            if i < 0 || i >= n {
                pad
            } else {
                line[i as usize]
            }
        };
        let mut q: std::collections::VecDeque<isize> = std::collections::VecDeque::new();
        out.clear();
        let r = r as isize;
        for j in -r..n + r {
            while let Some(&b) = q.back() {
                if pick(at(b), at(j)) == at(j) {
                    q.pop_back();
                } else {
                    break;
                }
            }
            q.push_back(j);
            let i = j - r;
            if i >= 0 {
                while q.front().is_some_and(|&f| f < i - r) {
                    q.pop_front();
                }
                if i < n {
                    out.push(at(*q.front().expect("window")));
                }
            }
        }
    };
    let mut out = Vec::with_capacity(w.max(h));
    for y in 0..h {
        run(&data[y * w..(y + 1) * w], &mut out);
        data[y * w..(y + 1) * w].copy_from_slice(&out);
    }
    let mut col = vec![0u8; h];
    for x in 0..w {
        for y in 0..h {
            col[y] = data[y * w + x];
        }
        run(&col, &mut out);
        for y in 0..h {
            data[y * w + x] = out[y];
        }
    }
}

/// A change of the selection's edge (Select → Modify).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Modify {
    Expand(u32),
    Contract(u32),
    Feather(f32),
}

impl Selection {
    /// The selection with its edge moved out or in, or softened; `None` — nothing is left.
    pub fn modified(&self, m: Modify, w: u32, h: u32) -> Option<Selection> {
        let mask = self.mask(w, h);
        let mut data = (*mask.data).clone();
        match m {
            Modify::Expand(r) => morph(&mut data, w as usize, h as usize, r as usize, true),
            Modify::Contract(r) => morph(&mut data, w as usize, h as usize, r as usize, false),
            Modify::Feather(r) => {
                let mut f: Vec<f32> = data.iter().map(|&v| v as f32 / 255.0).collect();
                blur(&mut f, w as usize, h as usize, r / 2.0);
                for (d, v) in data.iter_mut().zip(f) {
                    *d = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                }
            }
        }
        let s = Selection::new(Shape::Pixels(Arc::new(PixelArea::new(w, h, data))), 0.0);
        s.shape.is_meaningful().then_some(s)
    }

    /// A selection from coverage `data` (document size, 0–255); `None` — it is empty.
    pub fn from_coverage(w: u32, h: u32, data: Vec<u8>) -> Option<Selection> {
        let s = Selection::new(Shape::Pixels(Arc::new(PixelArea::new(w, h, data))), 0.0);
        s.shape.is_meaningful().then_some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expand_contract_and_feather_move_the_edge() {
        let s = Selection::new(
            Shape::Rect {
                a: [10.0, 10.0],
                b: [20.0, 20.0],
            },
            0.0,
        );
        let big = s.modified(Modify::Expand(3), 40, 40).unwrap().mask(40, 40);
        assert_eq!(
            (big.get(7, 15), big.get(6, 15), big.get(22, 22)),
            (255, 0, 255)
        );
        let small = s
            .modified(Modify::Contract(3), 40, 40)
            .unwrap()
            .mask(40, 40);
        assert_eq!(
            (small.get(13, 15), small.get(12, 15), small.get(16, 16)),
            (255, 0, 255)
        );
        assert!(s.modified(Modify::Contract(6), 40, 40).is_none());
        let soft = s
            .modified(Modify::Feather(6.0), 40, 40)
            .unwrap()
            .mask(40, 40);
        assert!((1..255).contains(&soft.get(10, 15)));
        // Contracting keeps what touches the picture's edge.
        let all = Selection::new(
            Shape::Rect {
                a: [0.0, 0.0],
                b: [40.0, 40.0],
            },
            0.0,
        );
        assert_eq!(
            all.modified(Modify::Contract(5), 40, 40)
                .unwrap()
                .mask(40, 40)
                .get(0, 0),
            255
        );
    }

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
        let wide = r([0.0, 0.0], [40.0, 10.0]);
        let mid = Selection::combine(
            Some(&wide),
            SelOp::Intersect,
            r([5.0, 0.0], [25.0, 20.0]),
            40,
            20,
        )
        .unwrap()
        .mask(40, 20);
        assert_eq!(
            (
                mid.get(2, 5),
                mid.get(10, 5),
                mid.get(10, 15),
                mid.get(30, 5)
            ),
            (0, 255, 0, 0)
        );
        assert!(Selection::combine(None, SelOp::Intersect, one.clone(), 40, 20).is_none());
        // The outline — 2 rectangles of 4 sides after cutting out.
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
        // Two identical red squares separated by blue.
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
        // Feathering barely changes the area inside, but softens the edge.
        assert!(soft.get(19, 19) > 40 && soft.get(19, 19) < 215);
        // (22, 22) — ~3.5 px outside the hypotenuse.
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
        // Full rounding: corners become arcs, the area is smaller than the square
        // but larger than the inscribed circle.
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
        // Two smooth nodes with handles up / down — a "lens" instead of a segment.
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
        // An open path: the first and last points are nodes.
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
