//! The "Text" tool on the canvas: a click on empty space — new text and a floating input field,
//! a click on text — editing; the selected text's box with handles (corners — font size,
//! the circle above the box — rotation, inside — moving). An editing session is one history step.
use crate::{Shell, Tool, theme};
use eframe::egui::{self, Color32, Pos2, Rect, Stroke, pos2, vec2};
use gc_core::{Layer, LayerId, LayerKind, TextLayer};

/// What is being dragged on the text box.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Grab {
    Move,
    Size,
    Rotate,
}

#[derive(Clone, Copy, Debug)]
pub struct TextDrag {
    id: LayerId,
    grab: Grab,
    /// The layer state at the start: centre, font size, box width, rotation.
    center: [f32; 2],
    size: f32,
    box_width: Option<f32>,
    rotation: f32,
    /// The press point (document px).
    origin: [f32; 2],
}

/// A text editing session in the floating field.
#[derive(Clone, Copy, Debug)]
pub struct TextSession {
    pub id: LayerId,
    /// The first frame: focus and select all the text.
    fresh: bool,
}

fn screen(p: [f32; 2], r: Rect, zoom: f32) -> Pos2 {
    pos2(r.min.x + p[0] * zoom, r.min.y + p[1] * zoom)
}

fn doc(p: Pos2, r: Rect, zoom: f32) -> [f32; 2] {
    [(p.x - r.min.x) / zoom, (p.y - r.min.y) / zoom]
}

fn selected_text(s: &Shell) -> Option<(LayerId, TextLayer)> {
    let t = s.tab()?;
    let l = t.doc.find(t.selected?)?;
    match &l.kind {
        LayerKind::Text(tx) if l.visible => Some((l.id, (**tx).clone())),
        _ => None,
    }
}

/// A point inside a convex quadrilateral (corners in a circle).
fn in_quad(c: &[Pos2; 4], p: Pos2) -> bool {
    let side = |a: Pos2, b: Pos2| (b - a).x * (p - a).y - (b - a).y * (p - a).x;
    let s: Vec<f32> = (0..4).map(|i| side(c[i], c[(i + 1) % 4])).collect();
    s.iter().all(|&v| v >= 0.0) || s.iter().all(|&v| v <= 0.0)
}

/// The topmost visible text layer under a point (document px).
fn text_at(layers: &[Layer], q: [f32; 2]) -> Option<LayerId> {
    layers
        .iter()
        .rev()
        .filter(|l| l.visible)
        .find_map(|l| match &l.kind {
            LayerKind::Text(tx) => {
                let c = gc_algos::typeset::corners(tx).map(|p| pos2(p[0], p[1]));
                in_quad(&c, pos2(q[0], q[1])).then_some(l.id)
            }
            LayerKind::Group { children, .. } => text_at(children, q),
            _ => None,
        })
}

/// The box handles on screen: four corners and rotation.
fn handles(c: &[Pos2; 4]) -> ([Pos2; 4], Pos2) {
    let top = c[0].lerp(c[1], 0.5);
    let bottom = c[3].lerp(c[2], 0.5);
    let up = (top - bottom).normalized();
    let up = if up.is_finite() { up } else { vec2(0.0, -1.0) };
    (*c, top + up * 22.0)
}

fn angle(a: [f32; 2], b: [f32; 2]) -> f32 {
    (b[1] - a[1]).atan2(b[0] - a[0]).to_degrees()
}

/// The box and handles of the selected text. `move_inside` — drag by the box (the "Text" tool;
/// in "Move" the layer is dragged from anywhere). Returns `true` if the event was taken.
pub fn frame_handles(
    ui: &egui::Ui,
    s: &mut Shell,
    resp: &egui::Response,
    r: Rect,
    zoom: f32,
    move_inside: bool,
) -> bool {
    let Some((id, tx)) = selected_text(s) else {
        s.text_drag = None;
        return false;
    };
    let c = gc_algos::typeset::corners(&tx).map(|p| screen(p, r, zoom));
    let (corners, rot) = handles(&c);
    let mut consumed = false;
    if resp.drag_started_by(egui::PointerButton::Primary)
        && let Some(p) = ui
            .input(|i| i.pointer.press_origin())
            .or(resp.interact_pointer_pos())
    {
        let near = |q: Pos2| q.distance(p) < 9.0;
        let grab = if near(rot) {
            Some(Grab::Rotate)
        } else if corners.iter().any(|&q| near(q)) {
            Some(Grab::Size)
        } else if move_inside && in_quad(&c, p) {
            Some(Grab::Move)
        } else {
            None
        };
        if let Some(grab) = grab {
            consumed = true;
            let locked = s.tab_mut().is_some_and(|t| t.check_locked(id));
            if !locked {
                s.text_drag = Some(TextDrag {
                    id,
                    grab,
                    center: [tx.x, tx.y],
                    size: tx.size,
                    box_width: tx.box_width,
                    rotation: tx.rotation,
                    origin: doc(p, r, zoom),
                });
            }
        }
    }
    if let Some(d) = s.text_drag.filter(|d| d.id == id) {
        consumed = true;
        if resp.dragged()
            && let Some(p) = resp.interact_pointer_pos()
        {
            let q = doc(p, r, zoom);
            let mut n = tx.clone();
            match d.grab {
                Grab::Move => {
                    n.x = (d.center[0] + q[0] - d.origin[0]).round();
                    n.y = (d.center[1] + q[1] - d.origin[1]).round();
                }
                Grab::Size => {
                    let dist = |a: [f32; 2]| (a[0] - d.center[0]).hypot(a[1] - d.center[1]);
                    let k = dist(q) / dist(d.origin).max(1.0);
                    n.size = (d.size * k).clamp(4.0, 4000.0).round();
                    n.box_width = d.box_width.map(|w| (w * n.size / d.size).max(8.0));
                }
                Grab::Rotate => {
                    let mut a = d.rotation + angle(d.center, q) - angle(d.center, d.origin);
                    if ui.input(|i| i.modifiers.shift) {
                        a = (a / 15.0).round() * 15.0;
                    }
                    n.rotation = (a + 180.0).rem_euclid(360.0) - 180.0;
                }
            }
            if n != tx {
                s.with_tab(|t| {
                    t.begin_edit_as(id, "Transform text");
                    if let Some(LayerKind::Text(v)) = t.doc.find_mut(id).map(|l| &mut l.kind) {
                        **v = n;
                    }
                });
            }
        }
        if resp.drag_stopped() {
            s.text_drag = None;
            s.with_tab(|t| t.commit_edit());
        }
    }
    // Drawing — with the current values.
    if let Some((_, tx)) = selected_text(s) {
        let c = gc_algos::typeset::corners(&tx).map(|p| screen(p, r, zoom));
        let (corners, rot) = handles(&c);
        let painter = ui.painter_at(resp.rect);
        let stroke = Stroke::new(1.0, theme::ACCENT);
        painter.add(egui::Shape::closed_line(c.to_vec(), stroke));
        let top = c[0].lerp(c[1], 0.5);
        painter.line_segment([top, rot], stroke);
        for q in corners {
            let h = Rect::from_center_size(q, vec2(7.0, 7.0));
            painter.rect_filled(h, 0.0, Color32::WHITE);
            painter.rect_stroke(h, 0.0, stroke, egui::StrokeKind::Middle);
        }
        painter.circle(rot, 4.5, Color32::WHITE, stroke);
        if let Some(p) = resp.hover_pos() {
            let near = |q: Pos2| q.distance(p) < 9.0;
            let cursor = if near(rot) {
                Some(egui::CursorIcon::Alias)
            } else if corners.iter().any(|&q| near(q)) {
                Some(egui::CursorIcon::ResizeNwSe)
            } else if move_inside && in_quad(&c, p) {
                Some(egui::CursorIcon::Move)
            } else {
                None
            };
            if let Some(cur) = cursor {
                ui.ctx().set_cursor_icon(cur);
            }
        }
    }
    consumed
}

/// The "Text" tool: handles, click — new text or editing an existing one.
pub fn tool(ui: &egui::Ui, s: &mut Shell, resp: &egui::Response, r: Rect, zoom: f32) {
    if frame_handles(ui, s, resp, r, zoom, true) {
        return;
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
    }
    if !resp.clicked_by(egui::PointerButton::Primary) {
        return;
    }
    let Some(p) = resp.interact_pointer_pos() else {
        return;
    };
    let q = doc(p, r, zoom);
    let hit = s.tab().and_then(|t| text_at(&t.doc.layers, q));
    if let Some(id) = hit {
        end_session(s);
        s.with_tab(|t| t.select_only(id));
        s.text_session = Some(TextSession { id, fresh: true });
    } else if s.text_session.is_some() {
        end_session(s);
    } else {
        s.add_text_layer(Some([q[0].round(), q[1].round()]));
        if let Some(id) = s.tab().and_then(|t| t.selected) {
            s.text_session = Some(TextSession { id, fresh: true });
        }
    }
}

/// Finish the session: one history step; empty text is deleted.
pub fn end_session(s: &mut Shell) {
    let Some(sess) = s.text_session.take() else {
        return;
    };
    s.with_tab(|t| {
        t.commit_edit();
        let empty = t
            .doc
            .find(sess.id)
            .is_some_and(|l| matches!(&l.kind, LayerKind::Text(tx) if tx.text.trim().is_empty()));
        if empty {
            t.select_only(sess.id);
            t.delete_targets();
        }
    });
}

/// The floating input field under the box of the text being edited.
pub fn session_ui(ui: &egui::Ui, s: &mut Shell, r: Rect, zoom: f32) {
    let Some(sess) = s.text_session else {
        return;
    };
    let current = s.tab().and_then(|t| {
        (t.selected == Some(sess.id)).then_some(())?;
        match &t.doc.find(sess.id)?.kind {
            LayerKind::Text(tx) => Some((**tx).clone()),
            _ => None,
        }
    });
    let Some(tx) = current.filter(|_| s.tool == Tool::Text) else {
        end_session(s);
        return;
    };
    let c = gc_algos::typeset::corners(&tx).map(|p| screen(p, r, zoom));
    let left = c.iter().map(|p| p.x).fold(f32::MAX, f32::min);
    let bottom = c.iter().map(|p| p.y).fold(f32::MIN, f32::max);
    let mut text = tx.text.clone();
    let edit_id = egui::Id::unique(("text-session", sess.id));
    let mut lost = false;
    egui::Area::new(egui::Id::unique("text-session-area"))
        .order(egui::Order::Foreground)
        .fixed_pos(pos2(left, bottom + 12.0))
        .constrain_to(r.expand(400.0))
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                let out = egui::TextEdit::multiline(&mut text)
                    .id(edit_id)
                    .desired_rows(2)
                    .desired_width(260.0)
                    .show(ui);
                if sess.fresh {
                    out.response.request_focus();
                    let mut st = out.state.clone();
                    let n = text.chars().count();
                    st.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                        egui::text::CCursor::new(0),
                        egui::text::CCursor::new(n),
                    )));
                    st.store(ui.ctx(), edit_id);
                }
                lost = out.response.lost_focus();
                ui.label(
                    egui::RichText::new(s.i18n.tr("text-session-hint"))
                        .small()
                        .color(theme::TEXT_DIM),
                );
            });
        });
    if let Some(ss) = &mut s.text_session {
        ss.fresh = false;
    }
    if text != tx.text {
        s.with_tab(|t| {
            t.begin_edit_as(sess.id, "Edit text");
            if let Some(LayerKind::Text(v)) = t.doc.find_mut(sess.id).map(|l| &mut l.kind) {
                v.text = text;
            }
        });
    }
    if lost {
        end_session(s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quad_hit() {
        let c = [
            pos2(0.0, 0.0),
            pos2(10.0, 0.0),
            pos2(10.0, 5.0),
            pos2(0.0, 5.0),
        ];
        assert!(in_quad(&c, pos2(5.0, 2.0)));
        assert!(!in_quad(&c, pos2(11.0, 2.0)));
    }
}
