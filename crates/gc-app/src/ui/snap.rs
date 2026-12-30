//! Snapping (smart guides): a dragged box sticks to the canvas edges and centre and to the
//! edges and centres of other layers; the lines it sticks to are drawn. Turned on and off in
//! "View" (Ctrl+Shift+;); holding Ctrl while dragging turns it off for the moment.
use crate::state::DocTab;
use crate::{Shell, theme};
use eframe::egui::{self, Color32, Rect, Stroke, pos2};
use gc_core::{LayerId, LayerKind};

/// How close (screen px) a box has to come to stick.
const TOLERANCE: f32 = 6.0;

/// A place to stick to along one axis: the coordinate and the span of its owner across
/// (so the guide can be drawn from the owner to the moving box).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    pub at: f32,
    pub lo: f32,
    pub hi: f32,
}

/// Places to stick to: vertical lines (`xs`) and horizontal ones (`ys`).
#[derive(Clone, Debug, Default)]
pub struct Targets {
    pub xs: Vec<Mark>,
    pub ys: Vec<Mark>,
}

impl Targets {
    /// The canvas: its edges and centre lines.
    pub fn canvas(w: f32, h: f32) -> Self {
        let mut t = Self::default();
        t.add_box([0.0, 0.0], [w, h]);
        t
    }

    /// The edges and the centre of a box.
    pub fn add_box(&mut self, lo: [f32; 2], hi: [f32; 2]) {
        for x in [lo[0], (lo[0] + hi[0]) * 0.5, hi[0]] {
            self.xs.push(Mark {
                at: x,
                lo: lo[1],
                hi: hi[1],
            });
        }
        for y in [lo[1], (lo[1] + hi[1]) * 0.5, hi[1]] {
            self.ys.push(Mark {
                at: y,
                lo: lo[0],
                hi: hi[0],
            });
        }
    }

    /// A point (a particle centre): sticks by its centre only.
    pub fn add_point(&mut self, p: [f32; 2]) {
        self.xs.push(Mark {
            at: p[0],
            lo: p[1],
            hi: p[1],
        });
        self.ys.push(Mark {
            at: p[1],
            lo: p[0],
            hi: p[0],
        });
    }
}

/// A guide in document px.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Line {
    V { x: f32, y0: f32, y1: f32 },
    H { y: f32, x0: f32, x1: f32 },
}

/// The shift that makes the box stick, and the guides to draw.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapped {
    pub dx: f32,
    pub dy: f32,
    pub lines: Vec<Line>,
}

/// The best shift along one axis: the box's own lines `own` against `marks`, within `tol`.
fn axis(own: [f32; 3], marks: &[Mark], tol: f32) -> Option<f32> {
    let mut best: Option<f32> = None;
    for m in marks {
        for c in own {
            let d = m.at - c;
            if d.abs() <= tol && best.is_none_or(|b| d.abs() < b.abs()) {
                best = Some(d);
            }
        }
    }
    best
}

/// Snap the box `lo…hi` (document px) to `t` within `tol` document px.
pub fn snap_box(lo: [f32; 2], hi: [f32; 2], t: &Targets, tol: f32) -> Snapped {
    let mid = |a: f32, b: f32| (a + b) * 0.5;
    let dx = axis([lo[0], mid(lo[0], hi[0]), hi[0]], &t.xs, tol).unwrap_or(0.0);
    let dy = axis([lo[1], mid(lo[1], hi[1]), hi[1]], &t.ys, tol).unwrap_or(0.0);
    let (lo, hi) = ([lo[0] + dx, lo[1] + dy], [hi[0] + dx, hi[1] + dy]);
    let mut lines = Vec::new();
    let eps = 0.01;
    let own_x = [lo[0], mid(lo[0], hi[0]), hi[0]];
    let own_y = [lo[1], mid(lo[1], hi[1]), hi[1]];
    for m in &t.xs {
        if own_x.iter().any(|c| (m.at - c).abs() < eps) {
            let l = Line::V {
                x: m.at,
                y0: m.lo.min(lo[1]),
                y1: m.hi.max(hi[1]),
            };
            if !lines.contains(&l) {
                lines.push(l);
            }
        }
    }
    for m in &t.ys {
        if own_y.iter().any(|c| (m.at - c).abs() < eps) {
            let l = Line::H {
                y: m.at,
                x0: m.lo.min(lo[0]),
                x1: m.hi.max(hi[0]),
            };
            if !lines.contains(&l) {
                lines.push(l);
            }
        }
    }
    Snapped { dx, dy, lines }
}

/// Whether snapping applies now: it is on and Ctrl is not held (unless Ctrl is what took the
/// Move tool).
pub fn active(ui: &egui::Ui, s: &Shell) -> bool {
    s.guides.snap && (s.borrowed.is_some() || !ui.input(|i| i.modifiers.command))
}

/// The snapping distance in document px at this zoom.
pub fn tolerance(zoom: f32) -> f32 {
    TOLERANCE / zoom.max(1e-3)
}

/// The axis-aligned bounds of four corners.
pub fn bounds(c: &[[f32; 2]]) -> ([f32; 2], [f32; 2]) {
    let mut lo = [f32::MAX; 2];
    let mut hi = [f32::MIN; 2];
    for p in c {
        lo = [lo[0].min(p[0]), lo[1].min(p[1])];
        hi = [hi[0].max(p[0]), hi[1].max(p[1])];
    }
    (lo, hi)
}

/// The canvas and every other visible layer with a box (pictures, text, shapes).
pub fn layer_targets(t: &DocTab, moving: LayerId) -> Targets {
    targets_without(t, &[moving])
}

/// The same for several layers moving together.
pub fn targets_without(t: &DocTab, moving: &[LayerId]) -> Targets {
    let mut out = Targets::canvas(t.doc.width as f32, t.doc.height as f32);
    for l in &t.doc.layers {
        l.walk(&mut |x| {
            if moving.contains(&x.id) || !x.visible {
                return;
            }
            if matches!(
                x.kind,
                LayerKind::Image(_) | LayerKind::Text(_) | LayerKind::Path(_)
            ) && let Some(c) = super::tools::frame_of(t, x)
            {
                let (lo, hi) = bounds(&c);
                out.add_box(lo, hi);
            }
        });
    }
    out
}

/// Draw the guides.
pub fn draw(painter: &egui::Painter, lines: &[Line], r: Rect, zoom: f32) {
    let at = |x: f32, y: f32| pos2(r.min.x + x * zoom, r.min.y + y * zoom);
    let shadow = Stroke::new(3.0, Color32::from_black_alpha(90));
    let stroke = Stroke::new(1.0, theme::SNAP);
    for l in lines {
        let (a, b) = match *l {
            Line::V { x, y0, y1 } => (at(x, y0), at(x, y1)),
            Line::H { y, x0, x1 } => (at(x0, y), at(x1, y)),
        };
        painter.line_segment([a, b], shadow);
        painter.line_segment([a, b], stroke);
        for p in [a, b] {
            let d = 3.0;
            painter.line_segment([p - egui::vec2(d, d), p + egui::vec2(d, d)], stroke);
            painter.line_segment([p - egui::vec2(d, -d), p + egui::vec2(d, -d)], stroke);
        }
    }
}

/// Where the selected layer goes when aligned to the canvas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    CenterX,
    Right,
    Top,
    CenterY,
    Bottom,
}

impl Align {
    pub const ALL: [Align; 6] = [
        Align::Left,
        Align::CenterX,
        Align::Right,
        Align::Top,
        Align::CenterY,
        Align::Bottom,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Align::Left => "align-left",
            Align::CenterX => "align-center-x",
            Align::Right => "align-right",
            Align::Top => "align-top",
            Align::CenterY => "align-center-y",
            Align::Bottom => "align-bottom",
        }
    }

    /// The tip when several layers are aligned to each other.
    pub fn key_selection(self) -> &'static str {
        match self {
            Align::Left => "align-sel-left",
            Align::CenterX => "align-sel-center-x",
            Align::Right => "align-sel-right",
            Align::Top => "align-sel-top",
            Align::CenterY => "align-sel-center-y",
            Align::Bottom => "align-sel-bottom",
        }
    }

    /// The whole-pixel shift that puts `lo…hi` in place on a `w`×`h` canvas.
    pub fn shift(self, lo: [f32; 2], hi: [f32; 2], w: f32, h: f32) -> (i32, i32) {
        self.shift_in(lo, hi, [0.0, 0.0], [w, h])
    }

    /// The whole-pixel shift that puts `lo…hi` in place inside the area `a0…a1`.
    pub fn shift_in(self, lo: [f32; 2], hi: [f32; 2], a0: [f32; 2], a1: [f32; 2]) -> (i32, i32) {
        let d = match self {
            Align::Left => (a0[0] - lo[0], 0.0),
            Align::CenterX => ((a0[0] + a1[0] - lo[0] - hi[0]) * 0.5, 0.0),
            Align::Right => (a1[0] - hi[0], 0.0),
            Align::Top => (0.0, a0[1] - lo[1]),
            Align::CenterY => (0.0, (a0[1] + a1[1] - lo[1] - hi[1]) * 0.5),
            Align::Bottom => (0.0, a1[1] - hi[1]),
        };
        (d.0.round() as i32, d.1.round() as i32)
    }
}

/// A layer's box: id, top-left, bottom-right (document px).
type Boxed = (LayerId, [f32; 2], [f32; 2]);

/// The selected unlocked layers that have a box (pictures, text, shapes, effect results).
fn selected_boxes(t: &DocTab) -> Vec<Boxed> {
    t.targets()
        .into_iter()
        .filter(|&id| !t.is_locked(id))
        .filter_map(|id| {
            let c = super::tools::frame_of(t, t.doc.find(id)?)?;
            let (lo, hi) = bounds(&c);
            Some((id, lo, hi))
        })
        .collect()
}

/// The shifts that align one box to the canvas, or several to their common bounds.
pub fn align_moves(boxes: &[Boxed], a: Align, w: f32, h: f32) -> Vec<(LayerId, i32, i32)> {
    let (a0, a1) = if boxes.len() >= 2 {
        let c: Vec<[f32; 2]> = boxes.iter().flat_map(|b| [b.1, b.2]).collect();
        bounds(&c)
    } else {
        ([0.0, 0.0], [w, h])
    };
    boxes
        .iter()
        .map(|&(id, lo, hi)| {
            let (dx, dy) = a.shift_in(lo, hi, a0, a1);
            (id, dx, dy)
        })
        .collect()
}

/// The shifts that space three or more boxes evenly between the outer two, keeping
/// equal gaps along x (`horizontal`) or y.
pub fn distribute_moves(boxes: &[Boxed], horizontal: bool) -> Vec<(LayerId, i32, i32)> {
    if boxes.len() < 3 {
        return Vec::new();
    }
    let k = usize::from(!horizontal);
    let mut order: Vec<&Boxed> = boxes.iter().collect();
    order.sort_by(|a, b| (a.1[k] + a.2[k]).total_cmp(&(b.1[k] + b.2[k])));
    let start = order.iter().map(|b| b.1[k]).fold(f32::MAX, f32::min);
    let end = order.iter().map(|b| b.2[k]).fold(f32::MIN, f32::max);
    let sizes: f32 = order.iter().map(|b| b.2[k] - b.1[k]).sum();
    let gap = (end - start - sizes) / (order.len() - 1) as f32;
    let mut at = order[0].1[k];
    let last = order.len() - 1;
    order
        .iter()
        .enumerate()
        .map(|(i, &&(id, lo, hi))| {
            // The outer two stay; the rest follow at equal gaps.
            let d = if i == 0 || i == last {
                0
            } else {
                (at - lo[k]).round() as i32
            };
            at += hi[k] - lo[k] + gap;
            if horizontal { (id, d, 0) } else { (id, 0, d) }
        })
        .collect()
}

/// Align the selected layer to the canvas, or several selected layers to each other
/// (one history step).
pub fn align_selected(s: &mut Shell, a: Align) -> bool {
    let Some(t) = s.tab_mut() else { return false };
    let boxes = selected_boxes(t);
    let moves = align_moves(&boxes, a, t.doc.width as f32, t.doc.height as f32);
    t.shift_layers(&moves, "Align")
}

/// Space three or more selected layers evenly (one history step).
pub fn distribute_selected(s: &mut Shell, horizontal: bool) -> bool {
    let Some(t) = s.tab_mut() else { return false };
    let moves = distribute_moves(&selected_boxes(t), horizontal);
    t.shift_layers(&moves, "Distribute")
}

/// A small button with a drawn icon: a line (the canvas edge or centre) and a box against it.
fn align_button(ui: &mut egui::Ui, a: Align, tip: String) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(22.0, 20.0), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &tip));
    let resp = resp.on_hover_text(tip);
    let vis = ui.style().interact(&resp);
    ui.painter()
        .rect_filled(rect, 3.0, vis.weak_bg_fill.gamma_multiply(0.8));
    let c = rect.shrink(4.0);
    let col = vis.fg_stroke.color;
    let line = Stroke::new(1.2, theme::SNAP);
    let (bw, bh) = (c.width() * 0.5, c.height() * 0.45);
    let boxr = match a {
        Align::Left => {
            ui.painter()
                .line_segment([c.left_top(), c.left_bottom()], line);
            Rect::from_min_size(
                pos2(c.left() + 1.5, c.center().y - bh / 2.0),
                egui::vec2(bw, bh),
            )
        }
        Align::CenterX => {
            ui.painter()
                .line_segment([c.center_top(), c.center_bottom()], line);
            Rect::from_center_size(c.center(), egui::vec2(bw, bh))
        }
        Align::Right => {
            ui.painter()
                .line_segment([c.right_top(), c.right_bottom()], line);
            Rect::from_min_size(
                pos2(c.right() - 1.5 - bw, c.center().y - bh / 2.0),
                egui::vec2(bw, bh),
            )
        }
        Align::Top => {
            ui.painter()
                .line_segment([c.left_top(), c.right_top()], line);
            Rect::from_min_size(
                pos2(c.center().x - bh / 2.0, c.top() + 1.5),
                egui::vec2(bh, bw),
            )
        }
        Align::CenterY => {
            ui.painter()
                .line_segment([c.left_center(), c.right_center()], line);
            Rect::from_center_size(c.center(), egui::vec2(bh, bw))
        }
        Align::Bottom => {
            ui.painter()
                .line_segment([c.left_bottom(), c.right_bottom()], line);
            Rect::from_min_size(
                pos2(c.center().x - bh / 2.0, c.bottom() - 1.5 - bw),
                egui::vec2(bh, bw),
            )
        }
    };
    ui.painter().rect_filled(boxr, 1.0, col);
    resp
}

/// A small button with three boxes at equal gaps, in a row or a column.
fn distribute_button(ui: &mut egui::Ui, horizontal: bool, tip: String) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(22.0, 20.0), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &tip));
    let resp = resp.on_hover_text(tip);
    let vis = ui.style().interact(&resp);
    ui.painter()
        .rect_filled(rect, 3.0, vis.weak_bg_fill.gamma_multiply(0.8));
    let c = rect.shrink(4.0);
    let col = vis.fg_stroke.color;
    let line = Stroke::new(1.2, theme::SNAP);
    for i in 0..3 {
        let f = i as f32 / 2.0;
        let r = if horizontal {
            let x = c.left() + 2.0 + f * (c.width() - 4.0);
            ui.painter()
                .line_segment([pos2(x, c.top()), pos2(x, c.bottom())], line);
            Rect::from_center_size(pos2(x, c.center().y), egui::vec2(3.0, c.height() * 0.6))
        } else {
            let y = c.top() + 2.0 + f * (c.height() - 4.0);
            ui.painter()
                .line_segment([pos2(c.left(), y), pos2(c.right(), y)], line);
            Rect::from_center_size(pos2(c.center().x, y), egui::vec2(c.width() * 0.6, 3.0))
        };
        ui.painter().rect_filled(r, 0.5, col);
    }
    resp
}

/// "Move" options: align the selected layer to the canvas, or several selected layers to
/// each other and space them evenly.
pub fn align_bar(ui: &mut egui::Ui, s: &mut Shell) {
    let n = s.tab().map_or(0, |t| selected_boxes(t).len());
    if n == 0 {
        return;
    }
    let many = n >= 2;
    ui.label(s.tr(if many {
        "align-to-selection"
    } else {
        "align-to-canvas"
    }));
    ui.spacing_mut().item_spacing.x = 2.0;
    for a in Align::ALL {
        let tip = s.tr(if many { a.key_selection() } else { a.key() });
        if align_button(ui, a, tip).clicked() {
            align_selected(s, a);
        }
    }
    if n >= 3 {
        ui.add_space(6.0);
        for horizontal in [true, false] {
            let tip = s.tr(if horizontal { "dist-h" } else { "dist-v" });
            if distribute_button(ui, horizontal, tip).clicked() {
                distribute_selected(s, horizontal);
            }
        }
    }
    ui.spacing_mut().item_spacing.x = 8.0;
    ui.separator();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_sticks_to_the_canvas_centre_and_draws_the_guide() {
        let t = Targets::canvas(200.0, 100.0);
        // The box centre is at x = 97: 3 px from the canvas centre.
        let s = snap_box([77.0, 10.0], [117.0, 30.0], &t, 5.0);
        assert_eq!((s.dx, s.dy), (3.0, 0.0));
        assert!(s.lines.contains(&Line::V {
            x: 100.0,
            y0: 0.0,
            y1: 100.0
        }));
        // Too far — nothing.
        let s = snap_box([60.0, 30.0], [80.0, 35.0], &t, 5.0);
        assert_eq!(s, Snapped::default());
    }

    #[test]
    fn the_nearest_line_wins_and_both_axes_snap() {
        let mut t = Targets::canvas(200.0, 200.0);
        t.add_box([50.0, 50.0], [90.0, 90.0]);
        // Left edge 92 is 2 px from the other box's right edge (90), top 47 → 50.
        let s = snap_box([92.0, 47.0], [112.0, 67.0], &t, 6.0);
        assert_eq!((s.dx, s.dy), (-2.0, 3.0));
        // The other box's right edge and top, plus what lines up by chance (the box
        // centre now sits on the canvas centre, its bottom on the other box's middle).
        assert!(s.lines.contains(&Line::V {
            x: 90.0,
            y0: 50.0,
            y1: 90.0
        }));
        assert!(s.lines.contains(&Line::H {
            y: 50.0,
            x0: 50.0,
            x1: 110.0
        }));
        assert_eq!(s.lines.len(), 4, "{:?}", s.lines);
    }

    #[test]
    fn align_puts_the_box_in_place() {
        let (lo, hi) = ([10.0, 20.0], [50.0, 40.0]);
        assert_eq!(Align::Left.shift(lo, hi, 100.0, 80.0), (-10, 0));
        assert_eq!(Align::CenterX.shift(lo, hi, 100.0, 80.0), (20, 0));
        assert_eq!(Align::Right.shift(lo, hi, 100.0, 80.0), (50, 0));
        assert_eq!(Align::Bottom.shift(lo, hi, 100.0, 80.0), (0, 40));
        assert_eq!(Align::CenterY.shift(lo, hi, 100.0, 80.0), (0, 10));
    }

    #[test]
    fn several_boxes_align_to_their_common_bounds_and_spread_evenly() {
        let ids: Vec<LayerId> = vec![1, 2, 3];
        let boxes = vec![
            (ids[0], [10.0, 10.0], [30.0, 20.0]),
            (ids[1], [50.0, 40.0], [60.0, 90.0]),
            (ids[2], [100.0, 0.0], [140.0, 10.0]),
        ];
        // To each other: the common box is 10…140 × 0…90, not the canvas.
        let m = align_moves(&boxes, Align::Left, 1000.0, 1000.0);
        assert_eq!(m, vec![(ids[0], 0, 0), (ids[1], -40, 0), (ids[2], -90, 0)]);
        let m = align_moves(&boxes, Align::Bottom, 1000.0, 1000.0);
        assert_eq!(m, vec![(ids[0], 0, 70), (ids[1], 0, 0), (ids[2], 0, 80)]);
        // One box goes to the canvas.
        let m = align_moves(&boxes[..1], Align::Right, 100.0, 100.0);
        assert_eq!(m, vec![(ids[0], 70, 0)]);
        // Widths 20 + 10 + 40 in 10…140 leave 60 for two gaps of 30: the middle box
        // goes to 60…70.
        let m = distribute_moves(&boxes, true);
        assert_eq!(m, vec![(ids[0], 0, 0), (ids[1], 10, 0), (ids[2], 0, 0)]);
        // Two boxes have nothing to spread.
        assert!(distribute_moves(&boxes[..2], false).is_empty());
    }
}
