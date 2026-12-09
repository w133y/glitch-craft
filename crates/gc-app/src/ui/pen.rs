//! The "Pen" tool: a path of corner and smooth nodes (Bézier) → a selection.
//! Click — a corner node, drag — a smooth one (we drag the handle).
//! Closing — a click on the first node or Enter; Backspace removes the last node, Esc cancels.
//! Without a draft a finished path (the selection or the selected path layer) is edited: nodes and handles
//! are dragged (Alt — handles independently), with Ctrl the whole path is dragged.
use crate::selection::{PenNode, Selection, Shape, pen_polyline};
use crate::{Shell, theme};
use eframe::egui::{self, Color32, Pos2, Rect, Stroke, pos2, vec2};
use gc_core::{LayerId, LayerKind};

/// The path being drawn now (document coordinates).
#[derive(Clone, Debug, Default)]
pub struct PenDraft {
    pub nodes: Vec<PenNode>,
}

/// The finished path the pen is editing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PenTarget {
    /// The selection path.
    Selection,
    /// A path layer.
    Layer(LayerId),
}

/// What is being dragged with the pen.
#[derive(Clone, Copy, Debug)]
pub enum PenDrag {
    /// The handle of the draft node just placed.
    Handle(usize),
    /// A node of the finished path.
    Node(PenTarget, usize),
    /// A node handle of the finished path (`true` — the outgoing one).
    NodeHandle(PenTarget, usize, bool),
    /// The whole path (with Ctrl); the last cursor point.
    Whole(PenTarget, [f32; 2]),
}

/// The node grab radius, screen pixels.
const GRAB: f32 = 8.0;

fn to_doc(p: Pos2, r: Rect, zoom: f32) -> [f32; 2] {
    [(p.x - r.min.x) / zoom, (p.y - r.min.y) / zoom]
}

fn to_screen(p: [f32; 2], r: Rect, zoom: f32) -> Pos2 {
    pos2(r.min.x + p[0] * zoom, r.min.y + p[1] * zoom)
}

fn near(a: [f32; 2], b: [f32; 2], zoom: f32) -> bool {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt() * zoom <= GRAB
}

/// The finished path to edit: the selected path layer, otherwise the selection path.
pub fn target(s: &Shell) -> Option<(PenTarget, Vec<PenNode>)> {
    let t = s.tab()?;
    if let Some(id) = t.selected
        && let Some(LayerKind::Path(p)) = t.doc.find(id).map(|l| &l.kind)
    {
        return Some((PenTarget::Layer(id), p.nodes.clone()));
    }
    match &t.selection.as_ref()?.shape {
        Shape::Pen { nodes, .. } => Some((PenTarget::Selection, nodes.clone())),
        _ => None,
    }
}

/// Change the target's nodes (a layer — through an "Edit path" history step).
fn modify(s: &mut Shell, tg: PenTarget, f: impl FnOnce(&mut Vec<PenNode>)) {
    s.with_tab(|t| match tg {
        PenTarget::Selection => {
            if let Some(Selection {
                shape: Shape::Pen { nodes, .. },
                ..
            }) = &mut t.selection
            {
                f(nodes);
            }
        }
        PenTarget::Layer(id) => {
            t.edit_path(id, |p| f(&mut p.nodes));
        }
    });
}

/// The end of a node's handle in the document.
fn handle_end(n: &PenNode, out: bool) -> [f32; 2] {
    let h = if out { n.h_out } else { n.h_in };
    [n.p[0] + h[0], n.p[1] + h[1]]
}

/// A path layer from the draft (open) or from the selection path (closed).
pub fn to_layer(s: &mut Shell) -> bool {
    let round = s.pen_round / 100.0;
    let path = if let Some(d) = s.pen.take().filter(|d| d.nodes.len() >= 2) {
        Some(gc_core::PathLayer {
            nodes: d.nodes,
            closed: false,
            round,
            ..Default::default()
        })
    } else {
        match s.tab().and_then(|t| t.selection.clone()) {
            Some(Selection {
                shape: Shape::Pen { nodes, round },
                ..
            }) => Some(gc_core::PathLayer {
                nodes,
                closed: true,
                round,
                ..Default::default()
            }),
            _ => None,
        }
    };
    s.pen_drag = None;
    let Some(path) = path else {
        return false;
    };
    let closed = path.closed;
    let name = s.tr("layer-path");
    s.with_tab(|t| {
        t.add_path(&name, path);
        if closed {
            t.selection = None;
        }
    });
    true
}

/// The path polyline for the ornament guide (a draft, a path layer or a selection) and whether it is closed.
pub fn guide_line(s: &Shell) -> Option<(Vec<[f32; 2]>, bool)> {
    let round = s.pen_round / 100.0;
    if let Some(d) = s.pen.as_ref().filter(|d| d.nodes.len() >= 2) {
        return Some((pen_polyline(&d.nodes, round, false), false));
    }
    let t = s.tab()?;
    if let Some(id) = t.selected
        && let Some(LayerKind::Path(p)) = t.doc.find(id).map(|l| &l.kind)
    {
        return Some((p.polyline(), p.closed));
    }
    match &t.selection.as_ref()?.shape {
        Shape::Pen { nodes, round } => Some((pen_polyline(nodes, *round, true), true)),
        _ => None,
    }
}

/// An ornament along a path: the selected ornament layer gets the "Path" guide, otherwise
/// a new ornament layer.
pub fn to_ornament_guide(s: &mut Shell) -> bool {
    let Some((line, closed)) = guide_line(s) else {
        return false;
    };
    let Some((w, h)) = s.tab().map(|t| (t.doc.width as f32, t.doc.height as f32)) else {
        return false;
    };
    let path = gc_algos::motion::encode_guide_path(&line, closed, w, h);
    s.with_tab(|t| {
        let ornament = t.selected.filter(|&id| {
            matches!(t.doc.find(id).map(|l| &l.kind),
                Some(LayerKind::Effect(e)) if e.algo_id == "ornaments")
        });
        let id = ornament.unwrap_or_else(|| t.add_effect("ornaments"));
        if t.check_locked(id) {
            return;
        }
        t.begin_edit_as(id, "Ornament guide");
        if let Some(LayerKind::Effect(e)) = t.doc.find_mut(id).map(|l| &mut l.kind) {
            e.params
                .0
                .insert("guide".into(), gc_core::ParamValue::Text("path".into()));
            e.params
                .0
                .insert("guidePath".into(), gc_core::ParamValue::Text(path));
            // The ornament goes exactly along what was drawn, without a mirror.
            e.params
                .0
                .insert("symmetry".into(), gc_core::ParamValue::Text("none".into()));
        }
        t.commit_edit();
    });
    s.pen = None;
    true
}

/// Whether the draft can be closed by clicking the first node.
fn closable(d: &PenDraft) -> bool {
    d.nodes.len() >= 3 || (d.nodes.len() == 2 && d.nodes.iter().any(|n| !n.is_corner()))
}

/// Close the draft into a selection (Enter or a click on the first node).
pub fn finish(s: &mut Shell) {
    s.pen_drag = None;
    let Some(d) = s.pen.take() else {
        return;
    };
    let shape = Shape::Pen {
        nodes: d.nodes,
        round: s.pen_round / 100.0,
    };
    if !shape.is_meaningful() {
        return;
    }
    let feather = s.feather;
    s.with_tab(|t| t.selection = Some(Selection::new(shape, feather)));
    let msg = s.tr("msg-pen-closed");
    s.notify(msg, false);
}

/// Remove the last draft node (Backspace / Delete).
pub fn undo_node(s: &mut Shell) {
    s.pen_drag = None;
    if let Some(d) = &mut s.pen {
        d.nodes.pop();
        if d.nodes.is_empty() {
            s.pen = None;
        }
    }
}

/// A new rounding (0–100 %) — also for a path already selected with the pen.
pub fn set_round(s: &mut Shell, v: f32) {
    if v == s.pen_round {
        return;
    }
    s.pen_round = v;
    s.with_tab(|t| {
        if let Some(Selection {
            shape: Shape::Pen { round, .. },
            ..
        }) = &mut t.selection
        {
            *round = v / 100.0;
        }
    });
}

/// Pen handling on the canvas.
pub fn tool(ui: &egui::Ui, s: &mut Shell, resp: &egui::Response, r: Rect, zoom: f32) {
    let started = resp.drag_started_by(egui::PointerButton::Primary);
    if (started || resp.clicked())
        && let Some(p) = ui
            .input(|i| i.pointer.press_origin())
            .or(resp.interact_pointer_pos())
    {
        let q = to_doc(p, r, zoom);
        let close = s
            .pen
            .as_ref()
            .is_some_and(|d| closable(d) && near(q, d.nodes[0].p, zoom));
        let edit = if s.pen.is_none() && started {
            target(s).and_then(|(tg, n)| {
                if ui.input(|i| i.modifiers.command) {
                    return Some(PenDrag::Whole(tg, q));
                }
                // Smooth node handles take precedence (they are above the nodes).
                let handle = n.iter().enumerate().find_map(|(i, v)| {
                    (!v.is_corner())
                        .then(|| {
                            [true, false]
                                .into_iter()
                                .find(|&out| near(q, handle_end(v, out), zoom))
                                .map(|out| PenDrag::NodeHandle(tg, i, out))
                        })
                        .flatten()
                });
                handle.or_else(|| {
                    n.iter()
                        .position(|v| near(q, v.p, zoom))
                        .map(|i| PenDrag::Node(tg, i))
                })
            })
        } else {
            None
        };
        if close {
            finish(s);
        } else if let Some(d) = edit {
            s.pen_drag = Some(d);
        } else {
            let d = s.pen.get_or_insert_with(PenDraft::default);
            d.nodes.push(PenNode::corner(q));
            let last = d.nodes.len() - 1;
            if started {
                s.pen_drag = Some(PenDrag::Handle(last));
            }
        }
    }
    if resp.dragged()
        && let (Some(drag), Some(p)) = (s.pen_drag, ui.input(|i| i.pointer.hover_pos()))
    {
        let q = to_doc(p, r, zoom);
        match drag {
            PenDrag::Handle(i) => {
                if let Some(n) = s.pen.as_mut().and_then(|d| d.nodes.get_mut(i)) {
                    let h = [q[0] - n.p[0], q[1] - n.p[1]];
                    // A short jerk of the mouse is still a corner node.
                    *n = if (h[0] * h[0] + h[1] * h[1]).sqrt() * zoom < 3.0 {
                        PenNode::corner(n.p)
                    } else {
                        PenNode::smooth(n.p, h)
                    };
                }
            }
            PenDrag::Node(tg, i) => modify(s, tg, |nodes| {
                if let Some(n) = nodes.get_mut(i) {
                    n.p = q;
                }
            }),
            PenDrag::NodeHandle(tg, i, out) => {
                let free = ui.input(|i| i.modifiers.alt);
                modify(s, tg, |nodes| {
                    if let Some(n) = nodes.get_mut(i) {
                        let h = [q[0] - n.p[0], q[1] - n.p[1]];
                        let (this, other) = if out {
                            (&mut n.h_out, &mut n.h_in)
                        } else {
                            (&mut n.h_in, &mut n.h_out)
                        };
                        *this = h;
                        if !free {
                            *other = [-h[0], -h[1]];
                        }
                    }
                });
            }
            PenDrag::Whole(tg, last) => {
                let d = [q[0] - last[0], q[1] - last[1]];
                modify(s, tg, |nodes| {
                    for n in nodes {
                        n.p = [n.p[0] + d[0], n.p[1] + d[1]];
                    }
                });
                s.pen_drag = Some(PenDrag::Whole(tg, q));
            }
        }
    }
    if resp.drag_stopped() {
        if let Some(
            PenDrag::Node(PenTarget::Layer(_), _)
            | PenDrag::NodeHandle(PenTarget::Layer(_), ..)
            | PenDrag::Whole(PenTarget::Layer(_), _),
        ) = s.pen_drag
        {
            s.with_tab(|t| t.commit_edit());
        }
        s.pen_drag = None;
    }
}

fn node_box(painter: &egui::Painter, c: Pos2, filled: bool, hot: bool) {
    let rect = Rect::from_center_size(c, vec2(7.0, 7.0));
    let fill = if filled {
        theme::ACCENT
    } else {
        Color32::WHITE
    };
    painter.rect_filled(rect, 0.0, fill);
    let w = if hot { 2.0 } else { 1.0 };
    painter.rect_stroke(
        rect,
        0.0,
        Stroke::new(w, Color32::BLACK),
        egui::StrokeKind::Middle,
    );
}

/// The draft, handles and nodes over the canvas (only with the pen active).
pub fn overlay(s: &Shell, painter: &egui::Painter, r: Rect, zoom: f32, pointer: Option<Pos2>) {
    let scr = |p: [f32; 2]| to_screen(p, r, zoom);
    let cur = pointer.map(|p| to_doc(p, r, zoom));
    if let Some(d) = &s.pen {
        let line: Vec<Pos2> = pen_polyline(&d.nodes, s.pen_round / 100.0, false)
            .into_iter()
            .map(scr)
            .collect();
        painter.add(egui::Shape::line(
            line.clone(),
            Stroke::new(3.0, Color32::BLACK),
        ));
        painter.add(egui::Shape::line(line, Stroke::new(1.5, theme::ACCENT)));
        // The rubber line to the cursor.
        if let (Some(last), Some(c), None) = (d.nodes.last(), cur, s.pen_drag) {
            painter.line_segment([scr(last.p), scr(c)], Stroke::new(1.0, theme::TEXT_DIM));
        }
        // The last node's handles.
        if let Some(n) = d.nodes.last().filter(|n| !n.is_corner()) {
            for h in [n.h_in, n.h_out] {
                let e = scr([n.p[0] + h[0], n.p[1] + h[1]]);
                painter.line_segment([scr(n.p), e], Stroke::new(1.0, Color32::WHITE));
                painter.circle_filled(e, 3.5, theme::ACCENT);
                painter.circle_stroke(e, 3.5, Stroke::new(1.0, Color32::BLACK));
            }
        }
        let hot_first = closable(d) && cur.is_some_and(|c| near(c, d.nodes[0].p, zoom));
        for (i, n) in d.nodes.iter().enumerate() {
            node_box(painter, scr(n.p), i == 0, i == 0 && hot_first);
        }
        if hot_first && let Some(p) = pointer {
            // The close icon next to the cursor.
            painter.circle_stroke(p + vec2(10.0, 10.0), 4.0, Stroke::new(1.5, theme::ACCENT));
        }
    } else if let Some((tg, nodes)) = target(s) {
        if let PenTarget::Layer(_) = tg {
            // The layer path as a thin line (visible even without a stroke).
            let p = s
                .tab()
                .and_then(|t| match t.doc.find(t.selected?).map(|l| &l.kind) {
                    Some(LayerKind::Path(p)) => Some(p.polyline()),
                    _ => None,
                });
            if let Some(line) = p {
                let pts: Vec<Pos2> = line.into_iter().map(scr).collect();
                painter.add(egui::Shape::line(pts, Stroke::new(1.0, theme::ACCENT)));
            }
        }
        for n in nodes.iter().filter(|n| !n.is_corner()) {
            for out in [false, true] {
                let e = scr(handle_end(n, out));
                painter.line_segment([scr(n.p), e], Stroke::new(1.0, Color32::WHITE));
                let hot = cur.is_some_and(|c| near(c, handle_end(n, out), zoom));
                painter.circle_filled(e, if hot { 4.5 } else { 3.5 }, theme::ACCENT);
                painter.circle_stroke(e, 3.5, Stroke::new(1.0, Color32::BLACK));
            }
        }
        for n in &nodes {
            let hot = cur.is_some_and(|c| near(c, n.p, zoom));
            node_box(painter, scr(n.p), false, hot);
        }
    }
}
