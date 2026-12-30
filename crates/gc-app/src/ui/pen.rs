//! The "Pen" tool, as in Photoshop: a path of corner and smooth nodes (Bézier) → a selection,
//! a path layer or a guide for ornaments.
//!
//! Drawing: a click — a corner node, a drag — a smooth one (Shift — every 45°, Alt — only the
//! outgoing handle, Space moves the node being placed). A click on the first node or Enter
//! closes the path, Backspace removes the last node, Esc cancels. The end of an open path
//! layer is drawn further by a click on it.
//!
//! On any path, the one being drawn too: a click on a line adds a node, a click on a node
//! removes it (Shift — neither, a new node goes there). Ctrl moves nodes, handles and lines (on
//! an empty place — the whole path); Alt turns corners into smooth nodes and back, pulls new
//! handles out of a node and breaks a pair of them. On a finished path nodes and handles are
//! dragged without Ctrl as well.
use crate::selection::{PenNode, Selection, Shape, pen_polyline};
use crate::{Shell, theme};
use eframe::egui::{self, Color32, Modifiers, Pos2, Rect, Stroke, pos2, vec2};
use gc_core::path;
use gc_core::{LayerId, LayerKind};

pub use crate::around::PenDraft;

/// The path the pen works on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PenTarget {
    /// The path being drawn.
    Draft,
    /// The selection path.
    Selection,
    /// A path layer.
    Layer(LayerId),
}

/// What a press of the pen does at a place (the badge at the pointer shows it beforehand).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    /// A new node (without a draft — a new path).
    Add,
    /// Close the draft on its first node.
    Close,
    /// The draft's last node: pull its handles again.
    Last,
    /// Draw an open path layer further from its end (`true` — from the last node).
    Continue(LayerId, bool),
    /// A new node on a segment, at `t`.
    Insert(PenTarget, usize, f32),
    /// A node: a drag moves it, a click removes it.
    Node(PenTarget, usize),
    /// A node taken with Ctrl: only moved.
    Grab(PenTarget, usize),
    /// A node taken with Alt: a click — corner ↔ smooth, a drag pulls new handles out.
    Convert(PenTarget, usize),
    /// A handle (`true` — the outgoing one).
    Handle(PenTarget, usize, bool),
    /// A segment taken with Ctrl, at `t`: it bends.
    Bend(PenTarget, usize, f32),
    /// The whole path.
    Whole(PenTarget),
}

/// What is being dragged with the pen.
#[derive(Clone, Copy, Debug)]
pub struct PenDrag {
    pub act: Act,
    /// The node the drag is about, and as it was at the press.
    node: Option<(PenTarget, usize, PenNode)>,
    /// The press point and the last one (document pixels).
    from: [f32; 2],
    last: [f32; 2],
    /// The pointer went far enough from the press: a drag, not a click.
    moved: bool,
    /// Alt was held at the press.
    alt: bool,
}

/// The node grab radius, screen pixels.
const GRAB: f32 = 8.0;
/// How near to a line a click adds a node to it.
const ON_LINE: f32 = 5.0;
/// A shorter drag is still a click.
const CLICK: f32 = 3.0;

fn to_doc(p: Pos2, r: Rect, zoom: f32) -> [f32; 2] {
    [(p.x - r.min.x) / zoom, (p.y - r.min.y) / zoom]
}

fn to_screen(p: [f32; 2], r: Rect, zoom: f32) -> Pos2 {
    pos2(r.min.x + p[0] * zoom, r.min.y + p[1] * zoom)
}

fn sub(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

fn add(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] + b[0], a[1] + b[1]]
}

fn len(v: [f32; 2]) -> f32 {
    (v[0] * v[0] + v[1] * v[1]).sqrt()
}

fn near(a: [f32; 2], b: [f32; 2], zoom: f32) -> bool {
    len(sub(a, b)) * zoom <= GRAB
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

/// The path under the pen: the one being drawn, otherwise the finished one; whether it is closed.
fn current(s: &Shell) -> Option<(PenTarget, Vec<PenNode>, bool)> {
    let t = s.tab()?;
    if let Some(d) = &t.pen {
        return Some((PenTarget::Draft, d.nodes.clone(), false));
    }
    let (tg, nodes) = target(s)?;
    Some((tg, nodes, is_closed(s, tg)))
}

fn is_closed(s: &Shell, tg: PenTarget) -> bool {
    match tg {
        PenTarget::Draft => false,
        PenTarget::Selection => true,
        PenTarget::Layer(id) => s.tab().is_some_and(
            |t| matches!(t.doc.find(id).map(|l| &l.kind), Some(LayerKind::Path(p)) if p.closed),
        ),
    }
}

/// Change the target's nodes (a layer — through an "Edit path" history step).
fn modify(s: &mut Shell, tg: PenTarget, f: impl FnOnce(&mut Vec<PenNode>)) {
    s.with_tab(|t| match tg {
        PenTarget::Draft => {
            if let Some(d) = &mut t.pen {
                f(&mut d.nodes);
            }
        }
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

/// Change one node of the target.
fn modify_node(s: &mut Shell, tg: PenTarget, i: usize, f: impl FnOnce(&mut PenNode)) {
    modify(s, tg, |nodes| {
        if let Some(n) = nodes.get_mut(i) {
            f(n);
        }
    });
}

/// Remove a node; a path keeps at least two (three for a closed one without curves).
fn remove_node(s: &mut Shell, tg: PenTarget, i: usize) {
    if tg == PenTarget::Draft {
        s.with_tab(|t| {
            if let Some(d) = &mut t.pen {
                if i < d.nodes.len() {
                    d.nodes.remove(i);
                }
                if d.nodes.is_empty() {
                    t.pen = None;
                }
            }
        });
        return;
    }
    let closed = is_closed(s, tg);
    modify(s, tg, |nodes| {
        let mut left = nodes.clone();
        if i < left.len() {
            left.remove(i);
        }
        let enough = if closed {
            closable(&left)
        } else {
            left.len() >= 2
        };
        if enough {
            *nodes = left;
        }
    });
}

/// The end of a node's handle in the document.
fn handle_end(n: &PenNode, out: bool) -> [f32; 2] {
    add(n.p, if out { n.h_out } else { n.h_in })
}

/// The handle under the pointer (they are drawn above the nodes, so they win).
fn handle_at(nodes: &[PenNode], q: [f32; 2], zoom: f32) -> Option<(usize, bool)> {
    nodes.iter().enumerate().find_map(|(i, n)| {
        [true, false].into_iter().find_map(|out| {
            let h = if out { n.h_out } else { n.h_in };
            (len(h) * zoom > 1.0 && near(q, handle_end(n, out), zoom)).then_some((i, out))
        })
    })
}

/// What a press at `q` would do with these keys held.
pub fn act_at(s: &Shell, q: [f32; 2], zoom: f32, keys: Modifiers) -> Option<Act> {
    let Some((tg, nodes, closed)) = current(s) else {
        return (!keys.command).then_some(Act::Add);
    };
    let draft = tg == PenTarget::Draft;
    let last = nodes.len().wrapping_sub(1);
    let node = nodes.iter().rposition(|n| near(q, n.p, zoom));
    let line = || path::nearest(&nodes, closed, q).filter(|n| n.dist * zoom <= ON_LINE);
    if keys.command {
        return Some(if let Some((i, out)) = handle_at(&nodes, q, zoom) {
            Act::Handle(tg, i, out)
        } else if let Some(i) = node {
            Act::Grab(tg, i)
        } else if let Some(n) = line() {
            Act::Bend(tg, n.segment, n.t)
        } else {
            Act::Whole(tg)
        });
    }
    if keys.alt {
        if let Some((i, out)) = handle_at(&nodes, q, zoom) {
            return Some(Act::Handle(tg, i, out));
        }
        if let Some(i) = node {
            return Some(if draft && i == last {
                Act::Last
            } else {
                Act::Convert(tg, i)
            });
        }
    }
    if draft {
        if closable(&nodes) && near(q, nodes[0].p, zoom) {
            return Some(Act::Close);
        }
        if node == Some(last) {
            return Some(Act::Last);
        }
    } else if let Some((i, out)) = handle_at(&nodes, q, zoom) {
        return Some(Act::Handle(tg, i, out));
    }
    if keys.shift && draft {
        return Some(Act::Add);
    }
    if let Some(i) = node {
        if let PenTarget::Layer(id) = tg
            && !closed
            && (i == 0 || i == last)
        {
            return Some(Act::Continue(id, i == last));
        }
        return Some(Act::Node(tg, i));
    }
    if let Some(n) = line() {
        return Some(Act::Insert(tg, n.segment, n.t));
    }
    Some(Act::Add)
}

/// A path layer from the draft (open) or from the selection path (closed).
pub fn to_layer(s: &mut Shell) -> bool {
    let round = s.pen_round / 100.0;
    s.pen_drag = None;
    let draft = s
        .tab_mut()
        .and_then(|t| t.pen.take_if(|d| d.nodes.len() >= 2));
    if draft.as_ref().is_some_and(|d| d.layer.is_some()) {
        // The layer drawn further takes its new nodes itself.
        s.with_tab(|t| t.pen = draft);
        finish(s, false);
        return true;
    }
    let path = if let Some(d) = draft {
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
    let t = s.tab()?;
    if let Some(d) = t.pen.as_ref().filter(|d| d.nodes.len() >= 2) {
        return Some((pen_polyline(&d.nodes, round, false), false));
    }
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
        t.pen = None;
    });
    true
}

/// Whether these nodes make a closed path.
fn closable(nodes: &[PenNode]) -> bool {
    nodes.len() >= 3 || (nodes.len() == 2 && nodes.iter().any(|n| !n.is_corner()))
}

/// Finish the draft: into a selection, or into the layer it draws further (`close` — on its
/// first node; Enter leaves a layer's path open).
pub fn finish(s: &mut Shell, close: bool) {
    s.pen_drag = None;
    let Some(d) = s.tab_mut().and_then(|t| t.pen.take()) else {
        return;
    };
    if let Some(id) = d.layer {
        s.with_tab(|t| {
            t.edit_path(id, |p| {
                p.nodes = d.nodes;
                p.closed = close;
            });
            t.commit_edit();
        });
        return;
    }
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

/// Drop the draft (Esc; Ctrl+Z brings it back).
pub fn cancel(s: &mut Shell) {
    s.pen_drag = None;
    s.with_tab(|t| t.pen = None);
}

/// Remove the last draft node (Backspace / Delete).
pub fn undo_node(s: &mut Shell) {
    s.pen_drag = None;
    let n = s
        .tab()
        .and_then(|t| t.pen.as_ref())
        .map_or(0, |d| d.nodes.len());
    remove_node(s, PenTarget::Draft, n.wrapping_sub(1));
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

/// Where a new node goes: every 45° from the last one with Shift, otherwise it sticks to the
/// edges and the centre of the canvas; the guides to draw.
fn place(
    ui: &egui::Ui,
    s: &Shell,
    q: [f32; 2],
    zoom: f32,
    shift: bool,
) -> ([f32; 2], Vec<super::snap::Line>) {
    let Some(t) = s.tab() else {
        return (q, Vec::new());
    };
    if shift {
        let last = t.pen.as_ref().and_then(|d| d.nodes.last());
        return (
            last.map_or(q, |n| add(n.p, path::snap45(sub(q, n.p)))),
            Vec::new(),
        );
    }
    if !super::snap::active(ui, s) {
        return (q, Vec::new());
    }
    let tg = super::snap::Targets::canvas(t.doc.width as f32, t.doc.height as f32);
    let sn = super::snap::snap_box(q, q, &tg, 4.0 / zoom.max(1e-3));
    ([q[0] + sn.dx, q[1] + sn.dy], sn.lines)
}

/// The press: what is taken, and what appears at once.
fn press(ui: &egui::Ui, s: &mut Shell, q: [f32; 2], zoom: f32, keys: Modifiers) {
    let Some(act) = act_at(s, q, zoom, keys) else {
        return;
    };
    let mut taken = match act {
        Act::Node(tg, i) | Act::Grab(tg, i) | Act::Convert(tg, i) | Act::Handle(tg, i, _) => {
            Some((tg, i))
        }
        Act::Close => Some((PenTarget::Draft, 0)),
        _ => None,
    };
    match act {
        Act::Add => {
            let (p, _) = place(ui, s, q, zoom, keys.shift);
            s.with_tab(|t| {
                let d = t.pen.get_or_insert_default();
                d.nodes.push(PenNode::corner(p));
                taken = Some((PenTarget::Draft, d.nodes.len() - 1));
            });
        }
        Act::Last => {
            let n = s
                .tab()
                .and_then(|t| t.pen.as_ref())
                .map_or(0, |d| d.nodes.len());
            taken = Some((PenTarget::Draft, n.wrapping_sub(1)));
        }
        Act::Continue(id, at_end) => s.with_tab(|t| {
            if t.check_locked(id) {
                return;
            }
            let Some(LayerKind::Path(p)) = t.doc.find(id).map(|l| &l.kind) else {
                return;
            };
            let mut nodes = p.nodes.clone();
            if !at_end {
                // Drawn further from the first node: the path turns around.
                nodes.reverse();
                for n in &mut nodes {
                    std::mem::swap(&mut n.h_in, &mut n.h_out);
                }
            }
            taken = Some((PenTarget::Draft, nodes.len() - 1));
            t.pen = Some(PenDraft {
                nodes,
                layer: Some(id),
            });
        }),
        Act::Insert(tg, seg, t) => modify(s, tg, |nodes| {
            taken = Some((tg, path::split(nodes, seg, t)));
        }),
        _ => {}
    }
    let node = taken.and_then(|(tg, i)| {
        let (cur, nodes, _) = current(s)?;
        (cur == tg).then(|| nodes.get(i).map(|n| (tg, i, *n)))?
    });
    s.pen_drag = Some(PenDrag {
        act,
        node,
        from: q,
        last: q,
        moved: false,
        alt: keys.alt,
    });
}

/// The pointer moved with the button down.
fn drag_to(ui: &egui::Ui, s: &mut Shell, q: [f32; 2], zoom: f32) {
    let Some(mut d) = s.pen_drag else { return };
    let (keys, space) = ui.input(|i| (i.modifiers, i.key_down(egui::Key::Space)));
    d.moved |= len(sub(q, d.from)) * zoom >= CLICK;
    if !d.moved {
        return;
    }
    let step = sub(q, d.last);
    d.last = q;
    let to45 = |v: [f32; 2]| if keys.shift { path::snap45(v) } else { v };
    match (d.act, d.node) {
        // Space: the node being placed goes with the pointer, its handles stay.
        (Act::Add | Act::Last | Act::Insert(..), Some((tg, i, start))) if space => {
            modify_node(s, tg, i, |n| n.p = add(n.p, step));
            d.node = Some((
                tg,
                i,
                PenNode {
                    p: add(start.p, step),
                    ..start
                },
            ));
            d.from = add(d.from, step);
        }
        // New handles out of the node.
        (Act::Add | Act::Last | Act::Insert(..) | Act::Convert(..), Some((tg, i, start))) => {
            let h = to45(sub(q, start.p));
            let one = keys.alt && !matches!(d.act, Act::Convert(..));
            modify_node(s, tg, i, |n| {
                if one {
                    n.h_out = h;
                } else {
                    *n = PenNode::smooth(start.p, h);
                }
            });
        }
        (Act::Continue(..), Some((tg, i, _))) => {
            modify_node(s, tg, i, |n| n.h_out = to45(sub(q, n.p)));
        }
        // The first node's incoming handle; a smooth node turns with it.
        (Act::Close, Some((tg, i, start))) => {
            let h = to45(sub(q, start.p));
            modify_node(s, tg, i, |n| {
                *n = start;
                n.h_in = [-h[0], -h[1]];
                let out = len(start.h_out);
                if !keys.alt && out > 1e-3 {
                    let k = out / len(h).max(1e-6);
                    n.h_out = [h[0] * k, h[1] * k];
                }
            });
        }
        (Act::Node(..) | Act::Grab(..), Some((tg, i, start))) => {
            let p = add(start.p, to45(sub(q, d.from)));
            modify_node(s, tg, i, |n| n.p = p);
        }
        (Act::Handle(_, _, out), Some((tg, i, start))) => {
            let h = to45(sub(q, start.p));
            modify_node(s, tg, i, |n| n.set_handle(out, h, keys.alt));
        }
        (Act::Bend(tg, seg, t), _) => modify(s, tg, |nodes| path::bend(nodes, seg, t, step)),
        (Act::Whole(tg), _) => modify(s, tg, |nodes| {
            for n in nodes {
                n.p = add(n.p, step);
            }
        }),
        _ => {}
    }
    s.pen_drag = Some(d);
}

/// The button is up: what a click does, and the end of the history step.
fn release(s: &mut Shell) {
    let Some(d) = s.pen_drag.take() else { return };
    match d.act {
        Act::Close => finish(s, true),
        Act::Node(tg, i) if !d.moved => remove_node(s, tg, i),
        // Alt on the last node: the next line starts straight.
        Act::Last if !d.moved && d.alt => {
            if let Some((tg, i, _)) = d.node {
                modify_node(s, tg, i, |n| n.h_out = [0.0; 2]);
            }
        }
        Act::Convert(tg, i) if !d.moved => {
            let closed = is_closed(s, tg);
            modify(s, tg, |nodes| {
                if i < nodes.len() {
                    path::convert(nodes, i, closed);
                }
            });
        }
        _ => {}
    }
    s.with_tab(|t| t.commit_edit());
}

/// Pen handling on the canvas.
pub fn tool(ui: &egui::Ui, s: &mut Shell, resp: &egui::Response, r: Rect, zoom: f32) {
    let (pressed, down, keys, origin, now) = ui.input(|i| {
        let p = &i.pointer;
        (
            p.primary_pressed(),
            p.primary_down(),
            i.modifiers,
            p.press_origin(),
            p.latest_pos(),
        )
    });
    let on_canvas = resp.is_pointer_button_down_on() || resp.clicked();
    if pressed
        && on_canvas
        && let Some(p) = origin.or(resp.interact_pointer_pos())
    {
        press(ui, s, to_doc(p, r, zoom), zoom, keys);
    }
    if s.pen_drag.is_some() {
        if let Some(p) = now {
            drag_to(ui, s, to_doc(p, r, zoom), zoom);
        }
        if !down {
            release(s);
        }
    }
    if resp.secondary_clicked() {
        s.pen_menu = resp.interact_pointer_pos().and_then(|p| {
            let (tg, nodes, _) = current(s)?;
            let q = to_doc(p, r, zoom);
            let i = nodes.iter().rposition(|n| near(q, n.p, zoom))?;
            Some((tg, i))
        });
    }
}

/// Whether the pen has a path to offer actions for (its right-click menu).
pub fn has_menu(s: &Shell) -> bool {
    current(s).is_some()
}

/// The pen's right-click menu: the node under the pointer, then the path.
pub fn menu(ui: &mut egui::Ui, s: &mut Shell) {
    let item = |ui: &mut egui::Ui, text: String, keys: &str, on: bool| {
        let b = egui::Button::new(text).shortcut_text(super::widgets::keys(keys));
        ui.add_enabled(on, b).clicked()
    };
    let Some((tg, nodes, closed)) = current(s) else {
        return;
    };
    if let Some((mtg, i)) = s.pen_menu.filter(|m| m.0 == tg && m.1 < nodes.len()) {
        let key = if nodes[i].is_corner() {
            "pen-node-smooth"
        } else {
            "pen-node-corner"
        };
        if item(ui, s.tr(key), "", true) {
            modify(s, mtg, |n| path::convert(n, i, closed));
        }
        if item(ui, s.tr("pen-node-remove"), "", true) {
            remove_node(s, mtg, i);
        }
        ui.separator();
    }
    if tg == PenTarget::Draft {
        let layer = s
            .tab()
            .and_then(|t| t.pen.as_ref())
            .is_some_and(|d| d.layer.is_some());
        if !layer && item(ui, s.tr("pen-to-selection"), "Enter", closable(&nodes)) {
            finish(s, true);
        }
        if layer && item(ui, s.tr("pen-finish"), "Enter", true) {
            finish(s, false);
        }
        if !layer && item(ui, s.tr("pen-to-layer"), "", nodes.len() >= 2) {
            to_layer(s);
        }
        if item(ui, s.tr("pen-to-ornament"), "", nodes.len() >= 2) {
            to_ornament_guide(s);
        }
        ui.separator();
        if item(ui, s.tr("pen-undo-node"), "Backspace", true) {
            undo_node(s);
        }
        if item(ui, s.tr("pen-cancel"), "Esc", true) {
            cancel(s);
        }
        return;
    }
    if tg == PenTarget::Selection && item(ui, s.tr("pen-to-layer"), "", true) {
        to_layer(s);
    }
    if item(ui, s.tr("pen-to-ornament"), "", true) {
        to_ornament_guide(s);
    }
    s.with_tab(|t| t.commit_edit());
    ui.separator();
    super::select_menu::canvas_menu(ui, s);
}

fn node_box(painter: &egui::Painter, c: Pos2, filled: bool, hot: bool) {
    let rect = Rect::from_center_size(c, if hot { vec2(9.0, 9.0) } else { vec2(7.0, 7.0) });
    let fill = if filled {
        theme::ACCENT
    } else {
        Color32::WHITE
    };
    painter.rect_filled(rect, 0.0, fill);
    painter.rect_stroke(
        rect,
        0.0,
        Stroke::new(1.0, Color32::BLACK),
        egui::StrokeKind::Middle,
    );
}

fn line(painter: &egui::Painter, pts: Vec<Pos2>, width: f32) {
    painter.add(egui::Shape::line(
        pts.clone(),
        Stroke::new(width + 1.5, Color32::from_black_alpha(200)),
    ));
    painter.add(egui::Shape::line(pts, Stroke::new(width, theme::ACCENT)));
}

/// The sign beside the pointer: what a click here does.
fn badge(painter: &egui::Painter, p: Pos2, act: Act) {
    let c = p + vec2(13.0, 12.0);
    let draw = |w: f32, col: Color32| {
        let st = Stroke::new(w, col);
        let l = |a: egui::Vec2, b: egui::Vec2| {
            painter.line_segment([c + a, c + b], st);
        };
        match act {
            Act::Insert(..) => {
                l(vec2(-4.0, 0.0), vec2(4.0, 0.0));
                l(vec2(0.0, -4.0), vec2(0.0, 4.0));
            }
            Act::Node(..) => l(vec2(-4.0, 0.0), vec2(4.0, 0.0)),
            Act::Close => {
                painter.circle_stroke(c, 4.0, st);
            }
            Act::Convert(..) => {
                l(vec2(-4.0, 3.0), vec2(0.0, -4.0));
                l(vec2(0.0, -4.0), vec2(4.0, 3.0));
            }
            Act::Continue(..) => {
                l(vec2(-4.0, 4.0), vec2(4.0, -4.0));
            }
            _ => {}
        }
    };
    draw(4.0, Color32::BLACK);
    draw(1.8, Color32::WHITE);
}

/// The path, its nodes and handles over the canvas (only with the pen active).
pub fn overlay(
    ui: &egui::Ui,
    s: &Shell,
    painter: &egui::Painter,
    r: Rect,
    zoom: f32,
    p: Option<Pos2>,
) {
    let Some((tg, nodes, closed)) = current(s) else {
        // The first node sticks too: its guides are shown before the press.
        if let Some(p) = p {
            let (_, lines) = place(ui, s, to_doc(p, r, zoom), zoom, false);
            super::snap::draw(painter, &lines, r, zoom);
        }
        return;
    };
    let scr = |p: [f32; 2]| to_screen(p, r, zoom);
    let keys = ui.input(|i| i.modifiers);
    let cur = p.map(|p| to_doc(p, r, zoom));
    let act = match s.pen_drag {
        Some(d) => Some(d.act),
        None => cur.and_then(|q| act_at(s, q, zoom, keys)),
    };
    let draft = tg == PenTarget::Draft;
    let round = match tg {
        PenTarget::Layer(id) => s
            .tab()
            .and_then(|t| match t.doc.find(id).map(|l| &l.kind) {
                Some(LayerKind::Path(p)) => Some(p.round),
                _ => None,
            })
            .unwrap_or(0.0),
        _ => s.pen_round / 100.0,
    };
    let whole: Vec<Pos2> = {
        let mut l: Vec<Pos2> = pen_polyline(&nodes, round, closed)
            .into_iter()
            .map(scr)
            .collect();
        if closed && let Some(&f) = l.first() {
            l.push(f);
        }
        l
    };
    // A selection path already has its marching ants.
    if draft {
        line(painter, whole, 1.5);
    } else if tg != PenTarget::Selection {
        painter.add(egui::Shape::line(whole, Stroke::new(1.0, theme::ACCENT)));
    }
    // The rubber band: the curve a click here would add.
    if draft
        && s.pen_drag.is_none()
        && let (Some(last), Some(q), Some(Act::Add | Act::Close)) = (nodes.last(), cur, act)
    {
        let (to, lines) = if act == Some(Act::Close) {
            (nodes[0].p, Vec::new())
        } else {
            place(ui, s, q, zoom, keys.shift)
        };
        super::snap::draw(painter, &lines, r, zoom);
        let end = if act == Some(Act::Close) {
            nodes[0].h_in
        } else {
            [0.0; 2]
        };
        let to = PenNode {
            p: to,
            h_in: end,
            h_out: [0.0; 2],
        };
        let band: Vec<Pos2> = pen_polyline(&[*last, to], 0.0, false)
            .into_iter()
            .map(scr)
            .collect();
        painter.add(egui::Shape::line(
            band.clone(),
            Stroke::new(2.0, Color32::from_black_alpha(120)),
        ));
        painter.add(egui::Shape::line(band, Stroke::new(1.0, theme::TEXT)));
    }
    // The segment a click would divide or a drag would bend.
    if let Some(Act::Insert(_, seg, _) | Act::Bend(_, seg, _)) = act
        && seg < path::segments(nodes.len(), closed)
        && s.pen_drag.is_none()
    {
        let c = path::segment(&nodes, seg);
        let ends = [
            PenNode {
                p: c[0],
                h_in: [0.0; 2],
                h_out: sub(c[1], c[0]),
            },
            PenNode {
                p: c[3],
                h_in: sub(c[2], c[3]),
                h_out: [0.0; 2],
            },
        ];
        let pts = pen_polyline(&ends, 0.0, false)
            .into_iter()
            .map(scr)
            .collect();
        painter.add(egui::Shape::line(pts, Stroke::new(2.5, theme::TEXT)));
    }
    let dragged = s.pen_drag.and_then(|d| d.node).map(|n| n.1);
    let hot = match act {
        Some(Act::Node(_, i) | Act::Grab(_, i) | Act::Convert(_, i) | Act::Handle(_, i, _)) => {
            Some(i)
        }
        Some(Act::Close) => Some(0),
        Some(Act::Last) => Some(nodes.len().wrapping_sub(1)),
        _ => dragged,
    };
    // While drawing: the handles of the last node and of the one under the pointer (all of
    // them with Ctrl or Alt, which take them); on a finished path — all.
    let all = !draft || keys.command || keys.alt;
    for (i, n) in nodes.iter().enumerate() {
        if !(all || i + 1 == nodes.len() || Some(i) == hot || Some(i) == dragged) {
            continue;
        }
        for out in [false, true] {
            let h = if out { n.h_out } else { n.h_in };
            if len(h) * zoom <= 1.0 {
                continue;
            }
            let e = scr(handle_end(n, out));
            painter.line_segment(
                [scr(n.p), e],
                Stroke::new(2.5, Color32::from_black_alpha(120)),
            );
            painter.line_segment([scr(n.p), e], Stroke::new(1.0, Color32::WHITE));
            let on = act == Some(Act::Handle(tg, i, out));
            painter.circle_filled(e, if on { 5.0 } else { 3.5 }, theme::ACCENT);
            painter.circle_stroke(
                e,
                if on { 5.0 } else { 3.5 },
                Stroke::new(1.0, Color32::BLACK),
            );
        }
    }
    for (i, n) in nodes.iter().enumerate() {
        // Filled: the first node of the draft (the path closes there) and the one taken.
        let filled = (draft && i == 0) || dragged == Some(i);
        node_box(painter, scr(n.p), filled, hot == Some(i));
    }
    if let (Some(p), Some(act), None) = (p, act, s.pen_drag) {
        badge(painter, p, act);
    }
}

/// The pointer over the canvas.
pub fn cursor(ui: &egui::Ui, s: &Shell, q: [f32; 2], zoom: f32) -> egui::CursorIcon {
    let keys = ui.input(|i| i.modifiers);
    let act = match s.pen_drag {
        Some(d) => Some(d.act),
        None => act_at(s, q, zoom, keys),
    };
    match act {
        Some(Act::Grab(..) | Act::Handle(..) | Act::Bend(..)) => egui::CursorIcon::PointingHand,
        Some(Act::Whole(_)) => egui::CursorIcon::Move,
        None => egui::CursorIcon::Default,
        _ => egui::CursorIcon::Crosshair,
    }
}
