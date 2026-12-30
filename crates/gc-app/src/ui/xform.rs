//! Free transform (Ctrl+T): a box with handles around an image, text or path layer,
//! or (without such a layer) the photo itself. Corners — proportional scale (Shift — without,
//! Alt — from the centre), sides — along one axis, inside — move, outside the box — rotate
//! (Shift — in 15° steps). Enter — apply (one history step), Esc — cancel.
use super::icons;
use crate::state::DocTab;
use crate::{Shell, theme};
use eframe::egui::{self, Color32, Pos2, Rect, Stroke, pos2};
use gc_core::free::{Frame, transform_layer, warp_image, whole_shift};
use gc_core::{Image, Layer, LayerId, LayerKind, Shared};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// What we transform.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Layer(LayerId),
    /// The document photo itself (the canvas does not change, transparent outside the photo).
    Source,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Grab {
    Move,
    /// A handle: (−1 | 0 | 1, −1 | 0 | 1) — a corner or a side.
    Scale(i8, i8),
    Rotate,
}

#[derive(Clone, Copy, Debug)]
struct Drag {
    grab: Grab,
    start: Frame,
    origin: [f32; 2],
}

pub struct Session {
    pub uid: u64,
    pub target: Target,
    /// The layer before the transform (for `Target::Layer`).
    orig: Option<Layer>,
    /// The photo before the transform (for `Target::Source`).
    source: Option<Shared<Image>>,
    from: Frame,
    pub frame: Frame,
    /// The box already applied to the document.
    applied: Frame,
    drag: Option<Drag>,
    job: Option<Job>,
}

/// A big picture being resampled to a box on another thread.
struct Job {
    frame: Frame,
    done: Receiver<Layer>,
}

/// From this many pixels a picture is resampled on another thread.
const BIG: f32 = 1.5e6;

impl Session {
    /// The current box needs more work than fits between two frames.
    fn slow(&self) -> bool {
        let Some(LayerKind::Image(im)) = self.orig.as_ref().map(|l| &l.kind) else {
            return false;
        };
        let before = im.image.width() as f32 * im.image.height() as f32;
        let after = (4.0 * self.frame.half[0] * self.frame.half[1]).abs();
        before.max(after) > BIG && whole_shift(&self.from, &self.frame).is_none()
    }
}

/// The selected layer that can be transformed (image, text, path).
pub fn target_layer(t: &DocTab) -> Option<LayerId> {
    let l = t.doc.find(t.selected?)?;
    matches!(
        l.kind,
        LayerKind::Image(_) | LayerKind::Text(_) | LayerKind::Path(_)
    )
    .then_some(l.id)
}

/// The layer's initial box.
fn layer_frame(l: &Layer) -> Option<Frame> {
    match &l.kind {
        LayerKind::Image(im) => Some(Frame::from_corners(im.corners())),
        LayerKind::Text(tx) => {
            let c = gc_algos::typeset::corners(tx);
            let mid = |a: [f32; 2], b: [f32; 2]| [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
            let dist = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
            Some(Frame {
                center: mid(c[0], c[2]),
                half: [
                    (dist(c[0], c[1]) / 2.0).max(0.5),
                    (dist(c[0], c[3]) / 2.0).max(0.5),
                ],
                angle: tx.rotation,
            })
        }
        LayerKind::Path(_) => {
            let c = super::tools::layer_frame(l)?;
            let (w, h) = ((c[2][0] - c[0][0]).max(1.0), (c[2][1] - c[0][1]).max(1.0));
            Some(Frame::rect(c[0][0], c[0][1], w, h))
        }
        _ => None,
    }
}

/// Start a free transform in the selected document.
pub fn begin(s: &mut Shell) {
    if s.xform.is_some() {
        return;
    }
    let Some(t) = s.tab() else { return };
    // The photo itself becomes a layer first: transformed, it keeps what goes past the canvas.
    if target_layer(t).is_none() && t.video.is_none() {
        let name = s.tr("layer-photo");
        let mut made = false;
        s.with_tab(|t| made = t.background_to_layer(&name).is_some());
        if !made {
            return;
        }
    }
    let Some(t) = s.tab() else { return };
    let uid = t.uid;
    let session = match target_layer(t) {
        Some(id) => {
            let l = t.doc.find(id).cloned();
            l.as_ref().and_then(layer_frame).map(|f| Session {
                uid,
                target: Target::Layer(id),
                orig: l,
                source: None,
                from: f,
                frame: f,
                applied: f,
                drag: None,
                job: None,
            })
        }
        None if t.video.is_none() => {
            let f = Frame::rect(0.0, 0.0, t.doc.width as f32, t.doc.height as f32);
            Some(Session {
                uid,
                target: Target::Source,
                orig: None,
                source: Some(t.doc.source.clone()),
                from: f,
                frame: f,
                applied: f,
                drag: None,
                job: None,
            })
        }
        None => None,
    };
    let Some(session) = session else { return };
    if let Target::Layer(id) = session.target {
        let locked = s.tab_mut().is_some_and(|t| t.check_locked(id));
        if locked {
            return;
        }
    }
    s.xform = Some(session);
}

fn tab_of(s: &mut Shell, uid: u64) -> Option<&mut DocTab> {
    s.tabs.iter_mut().find(|t| t.uid == uid)
}

/// Put the layer computed for box `frame` into the document.
fn place(s: &mut Shell, layer: Layer, frame: Frame) {
    let Some(x) = s.xform.as_ref() else { return };
    let uid = x.uid;
    let Some(t) = tab_of(s, uid).filter(|t| t.doc.find(layer.id).is_some()) else {
        s.xform = None;
        return;
    };
    // Without an editing session: mouse release closes it, while the transform
    // lasts until Enter. `commit` records the history step.
    t.commit_edit();
    if let Some(l) = t.doc.find_mut(layer.id) {
        *l = layer;
    }
    t.changed();
    if let Some(x) = s.xform.as_mut() {
        x.applied = frame;
    }
}

/// Show the current box in the document while the transform lasts. A big picture is computed on
/// another thread and comes a few frames later, so that the box itself follows the mouse.
pub fn follow(s: &mut Shell, ctx: &egui::Context) {
    let Some(x) = s.xform.as_mut() else { return };
    if let Some(job) = x.job.take() {
        match job.done.try_recv() {
            Ok(layer) => place(s, layer, job.frame),
            Err(TryRecvError::Empty) => {
                x.job = Some(job);
                return;
            }
            Err(TryRecvError::Disconnected) => {}
        }
    }
    let Some(x) = s.xform.as_mut() else { return };
    if x.frame == x.applied {
        return;
    }
    let (from, frame) = (x.from, x.frame);
    let Some(orig) = x.orig.clone().filter(|_| x.slow()) else {
        return update(s);
    };
    // One after the other: together with a render both would take twice as long, and the picture
    // would be out of date before it is shown.
    if s.worker.busy() && ctx.input(|i| i.pointer.any_down()) {
        return;
    }
    let (send, done) = channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        // Nobody waits for it after Esc: then the result is dropped.
        let _ = send.send(transform_layer(&orig, &from, &frame));
        ctx.request_repaint();
    });
    x.job = Some(Job { frame, done });
}

/// Apply the current box to the document at once if it changed.
fn update(s: &mut Shell) {
    let Some(x) = s.xform.as_mut() else { return };
    // The very same box is being computed already.
    if let Some(job) = x.job.take()
        && job.frame == x.frame
        && let Ok(layer) = job.done.recv()
    {
        return place(s, layer, job.frame);
    }
    if x.frame == x.applied {
        return;
    }
    let (uid, target, from, frame) = (x.uid, x.target, x.from, x.frame);
    let (orig, source) = (x.orig.clone(), x.source.clone());
    let Some(t) = tab_of(s, uid) else {
        s.xform = None;
        return;
    };
    match target {
        Target::Layer(_) => {
            let Some(orig) = orig else { return };
            return place(s, transform_layer(&orig, &from, &frame), frame);
        }
        Target::Source => {
            let Some(src) = source else { return };
            let size = Some((t.doc.width, t.doc.height));
            let (img, _, _) = warp_image(&src, 0, 0, &from, &frame, size);
            t.set_source(img);
            t.dirty = true;
        }
    }
    if let Some(x) = s.xform.as_mut() {
        x.applied = frame;
    }
}

/// Apply the transform (one history step).
pub fn commit(s: &mut Shell) {
    update(s);
    let Some(x) = s.xform.take() else { return };
    let Some(t) = tab_of(s, x.uid) else { return };
    match x.target {
        Target::Layer(id) => {
            let Some(orig) = x.orig else { return };
            if t.doc.find(id).is_some_and(|now| *now != orig) {
                t.commit_edit();
                t.history
                    .record(Box::new(gc_core::history::ReplaceLayer::new(
                        orig,
                        "Free transform",
                    )));
            }
        }
        Target::Source => {
            let Some(before) = x.source else { return };
            if x.frame == x.from {
                return;
            }
            // The document with the new photo goes into the history step; the document itself goes back to the old photo
            // so that push applies the step by swapping.
            let after = t.doc.clone();
            t.doc.source = before;
            t.push(Box::new(gc_core::transform::ReplaceDocument {
                doc: after,
                label: "Free transform".into(),
            }));
            t.source_gen += 1;
        }
    }
}

/// Cancel the transform: restore the layer / photo as it was.
pub fn cancel(s: &mut Shell) {
    let Some(x) = s.xform.take() else { return };
    let Some(t) = tab_of(s, x.uid) else { return };
    match (x.target, x.orig, x.source) {
        (Target::Layer(id), Some(orig), _) => {
            if let Some(l) = t.doc.find_mut(id) {
                *l = orig;
            }
            t.changed();
        }
        (Target::Source, _, Some(src)) if !Shared::ptr_eq(&t.doc.source, &src) => {
            t.set_source(src);
        }
        _ => {}
    }
}

fn to_doc(p: Pos2, r: Rect, zoom: f32) -> [f32; 2] {
    [(p.x - r.min.x) / zoom, (p.y - r.min.y) / zoom]
}

fn to_screen(p: [f32; 2], r: Rect, zoom: f32) -> Pos2 {
    pos2(r.min.x + p[0] * zoom, r.min.y + p[1] * zoom)
}

const HANDLES: [(i8, i8); 8] = [
    (-1, -1),
    (0, -1),
    (1, -1),
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
];

fn inside(quad: &[Pos2; 4], p: Pos2) -> bool {
    let mut sign = 0.0f32;
    for i in 0..4 {
        let (a, b) = (quad[i], quad[(i + 1) % 4]);
        let c = (b - a).x * (p - a).y - (b - a).y * (p - a).x;
        if c != 0.0 {
            if sign != 0.0 && c.signum() != sign {
                return false;
            }
            sign = c.signum();
        }
    }
    true
}

/// A new box for handle `(hx, hy)` at point `q` (document). `free` — without proportions,
/// `centered` — from the centre.
fn scaled(start: &Frame, hx: i8, hy: i8, q: [f32; 2], free: bool, centered: bool) -> Frame {
    let (hx, hy) = (hx as f32, hy as f32);
    let [a0, b0] = start.half;
    let l = start.local(q);
    let fixed = if centered {
        [0.0, 0.0]
    } else {
        [-hx * a0, -hy * b0]
    };
    let d = [l[0] - fixed[0], l[1] - fixed[1]];
    let span = if centered { 1.0 } else { 2.0 };
    let corner = hx != 0.0 && hy != 0.0;
    let mut half = start.half;
    if corner && !free {
        let dir = [hx * a0 * span, hy * b0 * span];
        let k = (d[0] * dir[0] + d[1] * dir[1]) / (dir[0] * dir[0] + dir[1] * dir[1]).max(1e-6);
        half = [a0 * k, b0 * k];
    } else {
        if hx != 0.0 {
            half[0] = d[0] * hx / span;
        }
        if hy != 0.0 {
            half[1] = d[1] * hy / span;
        }
    }
    // Do not let the box collapse (a negative value is a flip).
    for v in &mut half {
        if v.abs() < 0.5 {
            *v = if *v < 0.0 { -0.5 } else { 0.5 };
        }
    }
    let c = if centered {
        [0.0, 0.0]
    } else {
        [
            fixed[0] + if hx != 0.0 { hx * half[0] } else { -fixed[0] },
            fixed[1] + if hy != 0.0 { hy * half[1] } else { -fixed[1] },
        ]
    };
    let unit = Frame {
        center: start.center,
        half: [1.0, 1.0],
        angle: start.angle,
    };
    Frame {
        center: unit.at(c[0], c[1]),
        half,
        angle: start.angle,
    }
}

fn angle_deg(c: [f32; 2], p: [f32; 2]) -> f32 {
    (p[1] - c[1]).atan2(p[0] - c[0]).to_degrees()
}

/// Mouse handling on the canvas; `true` — the session is active (tools are not handled).
pub fn canvas(ui: &egui::Ui, s: &mut Shell, resp: &egui::Response, r: Rect, zoom: f32) -> bool {
    let Some(uid) = s.tab().map(|t| t.uid) else {
        return false;
    };
    match s.xform.as_ref() {
        None => return false,
        // Switched to another tab — apply there.
        Some(x) if x.uid != uid => {
            commit(s);
            return false;
        }
        _ => {}
    }
    // Smart guides while dragging (Ctrl — off for the moment).
    let targets = (resp.dragged() && super::snap::active(ui, s))
        .then(|| {
            let t = s.tab()?;
            Some(match s.xform.as_ref().map(|x| x.target) {
                Some(Target::Layer(id)) => super::snap::layer_targets(t, id),
                _ => super::snap::Targets::canvas(t.doc.width as f32, t.doc.height as f32),
            })
        })
        .flatten();
    let tol = super::snap::tolerance(zoom);
    let mut guides = Vec::new();
    let x = s.xform.as_mut().expect("session");
    let quad = x.frame.corners().map(|p| to_screen(p, r, zoom));
    let handle_pos = |f: &Frame, h: (i8, i8)| to_screen(f.at(h.0 as f32, h.1 as f32), r, zoom);
    let pointer = ui.input(|i| i.pointer.hover_pos());
    let grab_at = |p: Pos2| -> Grab {
        if let Some(&(hx, hy)) = HANDLES
            .iter()
            .find(|&&h| handle_pos(&x.frame, h).distance(p) < 9.0)
        {
            Grab::Scale(hx, hy)
        } else if inside(&quad, p) {
            Grab::Move
        } else {
            Grab::Rotate
        }
    };
    let hover = pointer.filter(|p| resp.rect.contains(*p)).map(grab_at);
    if resp.drag_started_by(egui::PointerButton::Primary)
        && let Some(p) = ui
            .input(|i| i.pointer.press_origin())
            .or(resp.interact_pointer_pos())
    {
        x.drag = Some(Drag {
            grab: grab_at(p),
            start: x.frame,
            origin: to_doc(p, r, zoom),
        });
    }
    let m = ui.input(|i| i.modifiers);
    if let (Some(d), Some(p)) = (x.drag, pointer)
        && resp.dragged()
    {
        let q = to_doc(p, r, zoom);
        x.frame = match d.grab {
            Grab::Move => {
                let mut f = d.start;
                f.center = [
                    d.start.center[0] + q[0] - d.origin[0],
                    d.start.center[1] + q[1] - d.origin[1],
                ];
                if let Some(tg) = &targets {
                    let (lo, hi) = super::snap::bounds(&f.corners());
                    let sn = super::snap::snap_box(lo, hi, tg, tol);
                    f.center[0] += sn.dx;
                    f.center[1] += sn.dy;
                    guides = sn.lines;
                }
                // By whole pixels: moved by a part of one, a picture would only get blurred.
                for (c, was) in f.center.iter_mut().zip(d.start.center) {
                    *c = was + (*c - was).round();
                }
                f
            }
            Grab::Scale(hx, hy) => {
                // An unturned box: the dragged edge sticks.
                let mut q = q;
                if let Some(tg) = &targets
                    && d.start.angle == 0.0
                {
                    let sn = super::snap::snap_box(q, q, tg, tol);
                    if hx != 0 {
                        q[0] += sn.dx;
                    }
                    if hy != 0 {
                        q[1] += sn.dy;
                    }
                    guides = sn
                        .lines
                        .into_iter()
                        .filter(|l| match l {
                            super::snap::Line::V { .. } => hx != 0,
                            super::snap::Line::H { .. } => hy != 0,
                        })
                        .collect();
                }
                scaled(&d.start, hx, hy, q, m.shift, m.alt)
            }
            Grab::Rotate => {
                let c = d.start.center;
                let mut a = d.start.angle + angle_deg(c, q) - angle_deg(c, d.origin);
                if m.shift {
                    a = (a / 15.0).round() * 15.0;
                }
                Frame {
                    angle: (a + 180.0).rem_euclid(360.0) - 180.0,
                    ..d.start
                }
            }
        };
    }
    if resp.drag_stopped() {
        x.drag = None;
    }
    if resp.double_clicked() && hover == Some(Grab::Move) {
        commit(s);
        return true;
    }
    // The box and handles.
    let x = s.xform.as_ref().expect("session");
    let painter = ui.painter_at(resp.rect);
    let mut pts = quad.to_vec();
    pts.push(quad[0]);
    painter.add(egui::Shape::line(
        pts.clone(),
        Stroke::new(3.0, Color32::from_black_alpha(140)),
    ));
    painter.add(egui::Shape::line(pts, Stroke::new(1.0, theme::ACCENT)));
    for h in HANDLES {
        let c = handle_pos(&x.frame, h);
        let rect = Rect::from_center_size(c, egui::vec2(8.0, 8.0));
        painter.rect_filled(rect, 1.0, Color32::WHITE);
        painter.rect_stroke(
            rect,
            1.0,
            Stroke::new(1.0, theme::ACCENT),
            egui::StrokeKind::Middle,
        );
    }
    let center = to_screen(x.frame.center, r, zoom);
    painter.circle_stroke(center, 4.0, Stroke::new(1.0, theme::ACCENT));
    if x.drag.is_some() {
        super::snap::draw(&painter, &guides, r, zoom);
    }
    let dragging = x.drag.map(|d| d.grab);
    match dragging.or(hover) {
        Some(Grab::Move) => {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Move);
        }
        Some(Grab::Scale(hx, hy)) => {
            let icon = match (hx, hy) {
                (0, _) => egui::CursorIcon::ResizeVertical,
                (_, 0) => egui::CursorIcon::ResizeHorizontal,
                (a, b) if a == b => egui::CursorIcon::ResizeNwSe,
                _ => egui::CursorIcon::ResizeNeSw,
            };
            ui.ctx().set_cursor_icon(icon);
        }
        Some(Grab::Rotate) => {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            if let Some(p) = pointer {
                painter.text(
                    p + egui::vec2(12.0, 12.0),
                    egui::Align2::LEFT_TOP,
                    icons::RESET,
                    egui::FontId::proportional(16.0),
                    Color32::WHITE,
                );
            }
        }
        None => {}
    }
    true
}

/// Move the box with the arrows (Shift — by 10 px).
pub fn nudge(s: &mut Shell, dx: f32, dy: f32) {
    if let Some(x) = s.xform.as_mut() {
        x.frame.center[0] += dx;
        x.frame.center[1] += dy;
    }
}

/// The options bar during a transform: width / height in %, angle, flip.
pub fn options(ui: &mut egui::Ui, s: &mut Shell) {
    let (tw, th, ta, tfh, tfv, tok, tcancel, hint) = (
        s.tr("xf-w"),
        s.tr("xf-h"),
        s.tr("xf-angle"),
        s.tr("image-flip-h"),
        s.tr("image-flip-v"),
        s.tr("xf-apply"),
        s.tr("xf-cancel"),
        s.tr("xf-hint"),
    );
    let Some(x) = s.xform.as_mut() else { return };
    let (from, mut f) = (x.from, x.frame);
    let mut pw = f.half[0] / from.half[0] * 100.0;
    let mut ph = f.half[1] / from.half[1] * 100.0;
    ui.label(tw);
    let cw = ui
        .add(
            egui::DragValue::new(&mut pw)
                .speed(0.5)
                .fixed_decimals(1)
                .suffix("%"),
        )
        .changed();
    ui.label(th);
    let ch = ui
        .add(
            egui::DragValue::new(&mut ph)
                .speed(0.5)
                .fixed_decimals(1)
                .suffix("%"),
        )
        .changed();
    ui.label(ta);
    let ca = ui
        .add(
            egui::DragValue::new(&mut f.angle)
                .range(-180.0..=180.0)
                .speed(0.2)
                .fixed_decimals(1)
                .suffix("°"),
        )
        .changed();
    let k = |v: f32| if v.abs() < 0.1 { 0.1f32.copysign(v) } else { v } / 100.0;
    if cw {
        f.half[0] = from.half[0] * k(pw);
    }
    if ch {
        f.half[1] = from.half[1] * k(ph);
    }
    if ui.button(icons::FLIP_H).on_hover_text(tfh).clicked() {
        f.half[0] = -f.half[0];
    }
    if ui.button(icons::FLIP_V).on_hover_text(tfv).clicked() {
        f.half[1] = -f.half[1];
    }
    if cw || ch || ca || f != x.frame {
        x.frame = f;
    }
    super::widgets::info(ui, &hint);
    if ui.button(format!("{} {tok}", icons::CHECK)).clicked() {
        commit(s);
    }
    if ui.button(format!("{} {tcancel}", icons::CLOSE)).clicked() {
        cancel(s);
    }
    ui.separator();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start() -> Frame {
        Frame::rect(0.0, 0.0, 100.0, 50.0)
    }

    #[test]
    fn corner_scales_proportionally_from_opposite_corner() {
        // The bottom right corner is dragged to (200, 60): proportionally, the top left stays in place.
        let f = scaled(&start(), 1, 1, [200.0, 60.0], false, false);
        assert!((f.half[0] / f.half[1] - 2.0).abs() < 1e-4);
        let tl = f.at(-1.0, -1.0);
        assert!(tl[0].abs() < 1e-3 && tl[1].abs() < 1e-3);
        // Without proportions — exactly to the point.
        let f = scaled(&start(), 1, 1, [200.0, 60.0], true, false);
        let br = f.at(1.0, 1.0);
        assert!((br[0] - 200.0).abs() < 1e-3 && (br[1] - 60.0).abs() < 1e-3);
    }

    #[test]
    fn edge_scales_one_axis_and_centered_keeps_center() {
        let f = scaled(&start(), 1, 0, [150.0, 999.0], false, false);
        assert_eq!(f.half[1], 25.0);
        assert!((f.half[0] - 75.0).abs() < 1e-3);
        assert!((f.at(-1.0, 0.0)[0]).abs() < 1e-3);
        let f = scaled(&start(), 1, 0, [80.0, 0.0], false, true);
        assert_eq!(f.center, start().center);
        assert!((f.half[0] - 30.0).abs() < 1e-3);
    }

    #[test]
    fn dragging_past_the_opposite_edge_flips() {
        let f = scaled(&start(), 1, 0, [-40.0, 0.0], false, false);
        assert!(f.half[0] < 0.0);
    }
}
