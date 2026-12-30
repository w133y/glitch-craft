//! Tools on the canvas: selection (rectangle / ellipse / lasso), moving layers, the brushes,
//! "marching ants" along the selection outline, a red overlay outside the mask, the cursors.
//!
//! Keys held during a drag do what they do in Photoshop: Ctrl — the Move tool for a moment,
//! Alt with a painting tool — the eyedropper, Space — moves what is being drawn.
use super::brushes;
use crate::selection::{SelOp, Selection, Shape};
use crate::{Shell, Tool, theme};
use eframe::egui::{self, Color32, Pos2, Rect, Stroke, pos2};
use gc_core::LayerKind;
use std::time::Duration;

fn img_rect(s: &Shell, canvas: Rect) -> Option<(Rect, f32)> {
    let t = s.tab()?;
    let img = egui::vec2(t.doc.width as f32, t.doc.height as f32);
    Some((t.view.image_rect(canvas, img), t.view.zoom))
}

fn to_doc(p: Pos2, r: Rect, zoom: f32) -> [f32; 2] {
    [(p.x - r.min.x) / zoom, (p.y - r.min.y) / zoom]
}

fn to_screen(p: [f32; 2], r: Rect, zoom: f32) -> Pos2 {
    pos2(r.min.x + p[0] * zoom, r.min.y + p[1] * zoom)
}

/// An area being selected with the mouse.
#[derive(Clone, Debug)]
pub struct SelDrag {
    /// A frame: the press and the pointer; a lasso: the line drawn.
    pts: Vec<[f32; 2]>,
    /// Where the pointer was: with Space the whole area moves along with it.
    last: [f32; 2],
    /// Shift and Alt held at the press say how selections combine; let go and pressed again
    /// (or at once when there is nothing to combine with) they shape the frame.
    free: [bool; 2],
    /// Shift: a square, a circle.
    even: bool,
    /// Alt: from the centre.
    centre: bool,
}

impl SelDrag {
    fn new(at: [f32; 2], m: &egui::Modifiers, combine: bool) -> Self {
        let mut d = Self {
            pts: vec![at],
            last: at,
            free: [!combine || !m.shift, !combine || !m.alt],
            even: false,
            centre: false,
        };
        d.keys(m);
        d
    }

    fn keys(&mut self, m: &egui::Modifiers) {
        self.free[0] |= !m.shift;
        self.free[1] |= !m.alt;
        self.even = m.shift && self.free[0];
        self.centre = m.alt && self.free[1];
    }

    /// The pointer is at `q` now; `space` — it carries the area, `far` — a lasso takes a point.
    fn to(&mut self, tool: Tool, q: [f32; 2], space: bool, far: f32) {
        if space {
            let d = [q[0] - self.last[0], q[1] - self.last[1]];
            for p in &mut self.pts {
                *p = [p[0] + d[0], p[1] + d[1]];
            }
        } else if tool == Tool::Lasso {
            let l = *self.pts.last().expect("start");
            if (q[0] - l[0]).hypot(q[1] - l[1]) > far {
                self.pts.push(q);
            }
        } else if self.pts.len() < 2 {
            self.pts.push(q);
        } else {
            self.pts[1] = q;
        }
        self.last = q;
    }

    /// The corners of the frame.
    fn frame(&self) -> Option<([f32; 2], [f32; 2])> {
        let (a, b) = (*self.pts.first()?, *self.pts.last()?);
        let mut d = [b[0] - a[0], b[1] - a[1]];
        if self.even {
            let m = d[0].abs().max(d[1].abs());
            d = d.map(|v| m.copysign(v));
        }
        let from = if self.centre {
            [a[0] - d[0], a[1] - d[1]]
        } else {
            a
        };
        Some((from, [a[0] + d[0], a[1] + d[1]]))
    }

    /// The shape on a `w`×`h` picture. A frame and a lasso stop at the picture's edges (they
    /// may start beyond them); an ellipse keeps its form and is cut by the edges.
    fn shape(&self, tool: Tool, (w, h): (f32, f32)) -> Option<Shape> {
        let clamp = |p: [f32; 2]| [p[0].clamp(0.0, w), p[1].clamp(0.0, h)];
        let (a, b) = self.frame()?;
        Some(match tool {
            Tool::RectSelect => Shape::Rect {
                a: clamp(a),
                b: clamp(b),
            },
            Tool::EllipseSelect => Shape::Ellipse { a, b },
            _ => Shape::Lasso(self.pts.iter().copied().map(clamp).collect()),
        })
    }
}

/// The outline of the selection being moved: from where, by how much (document pixels).
#[derive(Clone, Copy, Debug)]
pub struct SelMove {
    from: [f32; 2],
    by: [f32; 2],
}

/// Numbers beside the pointer during a drag.
pub(super) fn hud(painter: &egui::Painter, p: Pos2, text: String) {
    let g = painter.layout_no_wrap(text, egui::FontId::proportional(12.0), theme::TEXT);
    let clip = painter.clip_rect();
    let mut at = p + egui::vec2(16.0, 14.0);
    at.x = at.x.min(clip.right() - g.size().x - 12.0);
    at.y = at.y.min(clip.bottom() - g.size().y - 10.0);
    let bg = Rect::from_min_size(at, g.size()).expand2(egui::vec2(8.0, 5.0));
    painter.rect_filled(bg, 4.0, Color32::from_black_alpha(190));
    painter.galley(at, g, theme::TEXT);
}

/// The tool a key held now takes for a moment: Ctrl — Move, Alt with a painting tool — the
/// eyedropper (as in Photoshop).
fn borrowed(tool: Tool, m: &egui::Modifiers) -> Option<Tool> {
    use Tool::*;
    let keeps_ctrl = matches!(tool, Move | Hand | Zoom | Pen | Crop | Text);
    if m.command && !m.alt && !m.shift && !keeps_ctrl {
        Some(Move)
    } else if m.alt && !m.command && matches!(tool, Paint | Pencil | Bucket) {
        Some(Eyedropper)
    } else {
        None
    }
}

/// Whether a dragged shape takes in some of a `w`×`h` picture (and not only what is beside it).
fn on_picture(sh: &Shape, (w, h): (f32, f32)) -> bool {
    let p = sh.polygon();
    let inside = |i: usize, size: f32| {
        let lo = p.iter().map(|q| q[i]).fold(f32::MAX, f32::min);
        let hi = p.iter().map(|q| q[i]).fold(f32::MIN, f32::max);
        hi.min(size) - lo.max(0.0) >= 1.0
    };
    sh.is_meaningful() && inside(0, w) && inside(1, h)
}

/// The size of the active document's picture.
fn pic_size(s: &Shell) -> (f32, f32) {
    s.tab()
        .map_or((0.0, 0.0), |t| (t.doc.width as f32, t.doc.height as f32))
}

/// Tool handling for the canvas response (after navigation).
pub fn canvas(ui: &mut egui::Ui, s: &mut Shell, resp: &egui::Response, pan_mode: bool) {
    // A tool borrowed with a key stays until the button is up.
    let (m, down, pressed, right) = ui.input(|i| {
        let p = &i.pointer;
        (
            i.modifiers,
            p.any_down(),
            p.any_pressed(),
            p.secondary_down(),
        )
    });
    if !down || pressed {
        let busy = s.tab().is_some_and(|t| t.stroking()) || s.xform.is_some();
        // (Alt with the right button changes the brush itself)
        s.borrowed = borrowed(s.tool, &m).filter(|_| !busy && !pan_mode && !right);
    }
    let own = s.tool;
    if let Some(t) = s.borrowed {
        s.tool = t;
    }
    tools(ui, s, resp, pan_mode);
    if s.borrowed == Some(s.tool) {
        s.tool = own;
    }
}

fn tools(ui: &mut egui::Ui, s: &mut Shell, resp: &egui::Response, pan_mode: bool) {
    let canvas = resp.rect;
    let Some((r, zoom)) = img_rect(s, canvas) else {
        return;
    };
    let pointer = ui.input(|i| i.pointer.hover_pos());
    let primary_down = ui.input(|i| i.pointer.primary_down());
    let tool = s.tool;
    // The palette eyedropper intercepts a click with any tool.
    if s.palette_editor.eyedropper && !pan_mode {
        resp.clone().on_hover_cursor(egui::CursorIcon::Crosshair);
        if resp.clicked()
            && let Some(p) = resp.interact_pointer_pos()
        {
            s.eyedrop(to_doc(p, r, zoom));
        }
        return;
    }
    // Free transform intercepts the mouse with any tool.
    let xform = !pan_mode && super::xform::canvas(ui, s, resp, r, zoom);
    // Alt with the right button changes the brush.
    let resizing = !pan_mode && !xform && brushes::resize(ui, s, resp, zoom);
    if !pan_mode && !xform && !resizing {
        match tool {
            Tool::Crop => super::crop::canvas(ui, s, resp, r, zoom),
            Tool::RectSelect | Tool::EllipseSelect | Tool::Lasso
                if !move_selection(ui, s, resp, r, zoom, pointer) =>
            {
                let (m, space) = ui.input(|i| (i.modifiers, i.key_down(egui::Key::Space)));
                // The start is the press point, not where the drag threshold triggered.
                if resp.drag_started_by(egui::PointerButton::Primary)
                    && let Some(p) = ui
                        .input(|i| i.pointer.press_origin())
                        .or(resp.interact_pointer_pos())
                {
                    let any = s.tab().is_some_and(|t| t.selection.is_some());
                    s.sel_op = SelOp::from_modifiers(&m, s.sel_mode);
                    if !any {
                        s.sel_op = SelOp::Replace;
                    }
                    s.sel_drag = Some(SelDrag::new(to_doc(p, r, zoom), &m, any));
                }
                if let (Some(d), Some(p)) = (&mut s.sel_drag, pointer)
                    && resp.dragged()
                {
                    d.keys(&m);
                    for p in brushes::trail(ui) {
                        d.to(tool, to_doc(p, r, zoom), space, 2.0 / zoom);
                    }
                    if tool != Tool::Lasso
                        && let Some((a, b)) = d.frame()
                    {
                        let (w, h) = ((b[0] - a[0]).abs(), (b[1] - a[1]).abs());
                        hud(&ui.painter_at(canvas), p, format!("{w:.0} × {h:.0} px"));
                    }
                }
                if resp.drag_stopped()
                    && let Some(d) = s.sel_drag.take()
                {
                    let (feather, op, size) = (s.feather, s.sel_op, pic_size(s));
                    if let Some(sh) = d.shape(tool, size).filter(|sh| on_picture(sh, size)) {
                        s.with_tab(|t| t.set_selection(Selection::new(sh, feather), op));
                    } else if op == SelOp::Replace {
                        s.with_tab(|t| t.selection = None);
                    }
                }
                // A click without modifiers removes the selection (in the "new" mode).
                if resp.clicked()
                    && ui.input(|i| i.modifiers.is_none())
                    && s.sel_mode == SelOp::Replace
                {
                    s.with_tab(|t| t.selection = None);
                }
            }
            Tool::MagicWand if !move_selection(ui, s, resp, r, zoom, pointer) => {
                if resp.clicked()
                    && let Some(p) = resp.interact_pointer_pos()
                {
                    let q = to_doc(p, r, zoom);
                    let op = SelOp::from_modifiers(&ui.input(|i| i.modifiers), s.sel_mode);
                    let (tol, cont, feather) =
                        (s.wand_tolerance.round() as u8, s.wand_contiguous, s.feather);
                    let Some(img) = s.wand_image() else { return };
                    s.with_tab(|t| {
                        if q[0] < 0.0 || q[1] < 0.0 {
                            return;
                        }
                        let at = [q[0] as u32, q[1] as u32];
                        let area = crate::selection::magic_wand(&img, at, tol, cont);
                        let sel = Selection::new(Shape::Pixels(std::sync::Arc::new(area)), feather);
                        t.set_selection(sel, op);
                    });
                }
            }
            Tool::Move => {
                // A click past the picture drops the selection.
                if resp.clicked()
                    && ui.input(|i| i.modifiers.is_none())
                    && resp.interact_pointer_pos().is_some_and(|p| !r.contains(p))
                {
                    s.with_tab(|t| t.selection = None);
                }
                // Blend handles and text box handles take precedence over moving the layer.
                if !super::falloff::canvas_handles(ui, s, resp, r, zoom)
                    && !super::text_tool::frame_handles(ui, s, resp, r, zoom, false)
                    && !super::objects::canvas(ui, s, resp, r, zoom, pointer)
                {
                    move_layers(ui, s, resp, r, zoom, pointer);
                }
            }
            Tool::Text => super::text_tool::tool(ui, s, resp, r, zoom),
            Tool::Shape => super::shapes::tool(ui, s, resp, r, zoom),
            Tool::Bucket | Tool::Eyedropper => {
                resp.clone().on_hover_cursor(egui::CursorIcon::Crosshair);
                let pick = tool == Tool::Eyedropper;
                // The eyedropper follows a drag; the bucket fills once per click.
                let at = if pick && resp.dragged() {
                    pointer
                } else if resp.clicked() {
                    resp.interact_pointer_pos()
                } else {
                    None
                };
                if let Some(p) = at {
                    let q = to_doc(p, r, zoom);
                    if pick {
                        s.pick_color(q);
                    } else {
                        s.bucket(q);
                    }
                }
            }
            Tool::Pen => super::pen::tool(ui, s, resp, r, zoom),
            Tool::Paint | Tool::Pencil => {
                if let Some(start) = brushes::painting(ui, s, resp) {
                    if start {
                        let (tip, opts) = if tool == Tool::Paint {
                            (crate::paint::Tip::Round, s.paint_brush)
                        } else {
                            (crate::paint::Tip::Square, s.pencil)
                        };
                        let grid = s
                            .pencil_grid
                            .then(|| s.pencil_grid_now())
                            .flatten()
                            .map(|g| g.0);
                        let (color, name) = (s.color, s.tr("layer-paint"));
                        let ok = s
                            .tab_mut()
                            .is_some_and(|t| t.begin_paint(tip, opts, color, grid, &name));
                        if !ok {
                            let msg = s.tr("msg-paint-layer");
                            s.notify(msg, true);
                        }
                    }
                    let pts = brushes::stroke_points(ui, s, start, r, zoom);
                    s.with_tab(|t| pts.iter().for_each(|&p| t.paint_to(p)));
                }
            }
            Tool::Brush | Tool::Eraser => {
                if let Some(start) = brushes::painting(ui, s, resp) {
                    let m = ui.input(|i| i.modifiers);
                    if start {
                        let brush = s.brush;
                        // Alt: the other way — the mask brush hides, the eraser of a mask shows.
                        let show = (tool == Tool::Brush) != m.alt;
                        let ok = s.tab_mut().is_some_and(|t| t.begin_stroke(show, brush));
                        if !ok {
                            let msg = s.tr("msg-select-layer");
                            s.notify(msg, true);
                        }
                    }
                    let pts = brushes::stroke_points(ui, s, start, r, zoom);
                    s.with_tab(|t| pts.iter().for_each(|&p| t.stroke_to(p)));
                }
            }
            Tool::Dodge | Tool::Burn | Tool::Liquify => {
                if let Some(start) = brushes::painting(ui, s, resp) {
                    brushes::retouch(ui, s, start, r, zoom);
                }
            }
            _ => {}
        }
    }
    if !primary_down {
        s.with_tab(|t| t.end_stroke());
    }
    super::xform::follow(s, ui.ctx());
    super::text_tool::session_ui(ui, s, r, zoom);
    // The tool's outline (in place of the mouse) only over the canvas itself: not over a
    // window or a menu on top of it, unless a stroke started on the canvas goes there.
    let over = pointer.filter(|_| resp.contains_pointer() || resp.dragged());
    overlays(ui, s, canvas, r, zoom, over, pan_mode);
}

/// [`layer_frame`], and for an effect layer the canvas where its result is drawn — as shown
/// at the current animation frame (a keyed position is where the layer is now).
pub(super) fn frame_of(t: &crate::state::DocTab, l: &gc_core::Layer) -> Option<[[f32; 2]; 4]> {
    let (w, h) = (t.doc.width, t.doc.height);
    let keyed = !l.tracks.is_empty()
        || matches!(&l.kind, LayerKind::Effect(e) if !e.motion.tracks.is_empty());
    if keyed && t.is_animated() {
        let mut now = l.clone();
        gc_algos::anim::apply_frame(std::slice::from_mut(&mut now), t.doc.anim, t.anim.frame);
        return frame_at(&now, w, h);
    }
    frame_at(l, w, h)
}

fn frame_at(l: &gc_core::Layer, w: u32, h: u32) -> Option<[[f32; 2]; 4]> {
    if let LayerKind::Effect(e) = &l.kind {
        let (wf, hf) = (w as f32, h as f32);
        let c = [[0.0, 0.0], [wf, 0.0], [wf, hf], [0.0, hf]];
        return Some(c.map(|p| e.place.apply(p, wf, hf)));
    }
    layer_frame(l)
}

/// The layer box in document px: four corners clockwise.
pub(super) fn layer_frame(l: &gc_core::Layer) -> Option<[[f32; 2]; 4]> {
    match &l.kind {
        LayerKind::Image(im) => Some(im.corners()),
        LayerKind::Text(t) => Some(gc_algos::typeset::corners(t)),
        LayerKind::Path(p) => {
            let line = p.polyline();
            let first = *line.first()?;
            let (mut lo, mut hi) = (first, first);
            for q in &line {
                lo = [lo[0].min(q[0]), lo[1].min(q[1])];
                hi = [hi[0].max(q[0]), hi[1].max(q[1])];
            }
            Some([lo, [hi[0], lo[1]], hi, [lo[0], hi[1]]])
        }
        _ => None,
    }
}

/// A selection tool pressed inside the selection (a new one, no keys) moves its outline.
/// Returns whether that is going on.
fn move_selection(
    ui: &egui::Ui,
    s: &mut Shell,
    resp: &egui::Response,
    r: Rect,
    zoom: f32,
    pointer: Option<Pos2>,
) -> bool {
    let (m, press) = ui.input(|i| (i.modifiers, i.pointer.press_origin()));
    let inside = |s: &Shell, p: Pos2| {
        s.sel_mode == SelOp::Replace
            && s.tab()
                .and_then(|t| t.selection.as_ref())
                .is_some_and(|x| x.contains(to_doc(p, r, zoom)))
    };
    if resp.drag_started_by(egui::PointerButton::Primary)
        && !m.any()
        && let Some(p) = press.filter(|&p| inside(s, p))
    {
        s.sel_move = Some(SelMove {
            from: to_doc(p, r, zoom),
            by: [0.0; 2],
        });
    }
    let Some(mut mv) = s.sel_move else {
        // The cursor tells what a drag from here would do.
        if !m.any()
            && s.sel_drag.is_none()
            && pointer.is_some_and(|p| resp.contains_pointer() && inside(s, p))
        {
            // (read first: the context is locked while its data is open)
            let now = ui.input(|i| i.time);
            ui.ctx().data_mut(|d| d.insert_temp(over_sel(), now));
        }
        return false;
    };
    if let Some(p) = pointer {
        let q = to_doc(p, r, zoom);
        mv.by = [(q[0] - mv.from[0]).round(), (q[1] - mv.from[1]).round()];
        if m.shift {
            mv.by[usize::from(mv.by[0].abs() > mv.by[1].abs())] = 0.0;
        }
        hud(&ui.painter_at(resp.rect), p, shift_text(mv.by));
        s.sel_move = Some(mv);
    }
    if !resp.dragged() || resp.drag_stopped() {
        s.sel_move = None;
        s.with_tab(|t| t.move_selection(mv.by));
    }
    true
}

/// The pointer was over the inside of the selection at this time.
fn over_sel() -> egui::Id {
    egui::Id::unique("over-selection")
}

fn shift_text(by: [f32; 2]) -> String {
    format!("X {:+.0}  Y {:+.0} px", by[0], by[1])
}

/// Layers being dragged with the Move tool.
#[derive(Clone, Copy, Debug)]
pub struct MoveDrag {
    /// Where the press was (document pixels).
    from: [f32; 2],
    /// The box of what is dragged, as it was.
    lo: [f32; 2],
    hi: [f32; 2],
}

/// The layer a press at `q` is about when the tool picks layers by itself: one of the selected
/// ones if it is there, otherwise the topmost one.
fn layer_for_press(t: &crate::state::DocTab, q: [f32; 2]) -> Option<gc_core::LayerId> {
    let hits = t.layers_at(q);
    let own = t.selected.filter(|&id| {
        hits.iter()
            .any(|&h| t.is_selected(h) || t.ancestors(h).iter().any(|&a| t.is_selected(a)))
            || t.doc
                .find(id)
                .and_then(|l| frame_of(t, l))
                .is_some_and(|c| in_quad(&c, q))
    });
    own.or(hits.first().copied())
}

fn in_quad(c: &[[f32; 2]; 4], q: [f32; 2]) -> bool {
    let side =
        |a: [f32; 2], b: [f32; 2]| (b[0] - a[0]) * (q[1] - a[1]) - (b[1] - a[1]) * (q[0] - a[0]);
    let s: Vec<f32> = (0..4).map(|i| side(c[i], c[(i + 1) % 4])).collect();
    s.iter().all(|&v| v >= 0.0) || s.iter().all(|&v| v <= 0.0)
}

/// "Move": drags the selected layers (one history step), with a box around them. A click picks
/// the layer under the pointer, Shift + click adds it; during a drag Shift keeps to one axis;
/// Alt drags a copy.
fn move_layers(
    ui: &egui::Ui,
    s: &mut Shell,
    resp: &egui::Response,
    r: Rect,
    zoom: f32,
    pointer: Option<Pos2>,
) {
    let m = ui.input(|i| i.modifiers);
    // Ctrl with the Move tool itself: the other way round.
    let auto = s.prefs.auto_select != (m.command && s.borrowed.is_none());
    if auto
        && resp.clicked()
        && let Some(p) = resp.interact_pointer_pos()
    {
        let q = to_doc(p, r, zoom);
        s.with_tab(|t| {
            if let Some(&id) = t.layers_at(q).first() {
                if m.shift {
                    t.toggle_selected(id);
                } else if t.selected != Some(id) || !t.extra.is_empty() {
                    t.select_only(id);
                }
            }
        });
    }
    if resp.drag_started_by(egui::PointerButton::Primary) {
        let from = ui
            .input(|i| i.pointer.press_origin())
            .or(resp.interact_pointer_pos())
            .map(|p| to_doc(p, r, zoom));
        let copy = m.alt.then(|| s.tr("layer-name-copy"));
        let mut started = None;
        let mut locked = false;
        if let (Some(from), Some(t)) = (from, s.tab_mut()) {
            if auto
                && let Some(id) = layer_for_press(t, from)
                && !t.is_selected(id)
                && t.selected.is_none_or(|x| x != id)
                && !t.ancestors(id).iter().any(|&a| t.is_selected(a))
            {
                t.select_only(id);
            }
            if t.begin_move(copy.as_deref()) {
                let b = t.moving_bounds(frame_of);
                started = b.map(|(lo, hi)| MoveDrag { from, lo, hi });
            } else {
                locked = t.notice.is_some();
            }
        }
        if started.is_none() && !locked {
            let msg = s.tr("msg-move-image-only");
            s.notify(msg, false);
        }
        s.move_drag = started;
    }
    let painter = ui.painter_at(resp.rect);
    if let (Some(d), Some(p)) = (s.move_drag, pointer)
        && resp.dragged()
    {
        let q = to_doc(p, r, zoom);
        let mut by = [(q[0] - d.from[0]).round(), (q[1] - d.from[1]).round()];
        // Shift: only along one axis.
        let still = m.shift.then(|| usize::from(by[0].abs() > by[1].abs()));
        if let Some(k) = still {
            by[k] = 0.0;
        }
        // Smart guides: the box at the wanted place sticks to the canvas and other layers.
        if super::snap::active(ui, s)
            && let Some(t) = s.tab()
        {
            let tg = super::snap::targets_without(t, &t.moving_ids());
            let mut sn = super::snap::snap_box(
                [d.lo[0] + by[0], d.lo[1] + by[1]],
                [d.hi[0] + by[0], d.hi[1] + by[1]],
                &tg,
                super::snap::tolerance(zoom),
            );
            match still {
                Some(0) => sn.dx = 0.0,
                Some(_) => sn.dy = 0.0,
                None => {}
            }
            by = [by[0] + sn.dx.round(), by[1] + sn.dy.round()];
            if still.is_none() {
                super::snap::draw(&painter, &sn.lines, r, zoom);
            }
        }
        s.with_tab(|t| t.move_to(by[0] as i32, by[1] as i32));
        hud(&painter, p, shift_text(by));
    }
    if (resp.drag_stopped() || !resp.dragged()) && s.move_drag.take().is_some() {
        s.with_tab(|t| t.end_move());
    }
    let Some(t) = s.tab() else { return };
    let boxed = |c: [[f32; 2]; 4], stroke: Stroke| {
        let pts: Vec<Pos2> = c.iter().map(|&p| to_screen(p, r, zoom)).collect();
        painter.add(egui::Shape::closed_line(pts, stroke));
    };
    // What a click would pick.
    if auto
        && s.move_drag.is_none()
        && let Some(p) = pointer.filter(|_| resp.contains_pointer())
        && let Some(&id) = t.layers_at(to_doc(p, r, zoom)).first()
        && !t.is_selected(id)
        && let Some(c) = t.doc.find(id).and_then(|l| frame_of(t, l))
    {
        boxed(c, Stroke::new(1.0, theme::ACCENT.gamma_multiply(0.55)));
    }
    // The boxes of the selected layers (already after this frame's move).
    let mut any = false;
    for id in t.selected.iter().chain(&t.extra) {
        if let Some(c) = t.doc.find(*id).and_then(|l| frame_of(t, l)) {
            boxed(c, Stroke::new(1.0, theme::ACCENT));
            any = true;
        }
    }
    if any && resp.hovered() {
        let icon = if m.alt {
            egui::CursorIcon::Copy
        } else {
            egui::CursorIcon::Move
        };
        resp.clone().on_hover_cursor(icon);
    }
}

/// The stroke being painted (and the last one, until the render with it is shown) over the
/// picture at once, in its colour: the effects above it come with the render.
fn paint_overlay(ui: &egui::Ui, s: &mut Shell, canvas: Rect, r: Rect, zoom: f32) {
    let Some(t) = s.tabs.get_mut(s.active) else {
        return;
    };
    // The render with the whole stroke is shown (at full resolution): no longer needed.
    if t.paint.is_none()
        && let Some(o) = &t.paint_overlay
        && s.renders
            .get(&t.uid)
            .is_some_and(|rr| rr.shown_generation >= o.until && !rr.preview)
    {
        t.paint_overlay = None;
    }
    let uid = t.uid;
    let (owner, tex) = &mut s.overlay_tex;
    let now = t.generation;
    let has_it = |rr: &crate::TabRender| rr.shown_generation == now && !rr.preview;
    if t.paint.is_some()
        && s.renders.get(&uid).is_some_and(has_it)
        && let Some(o) = t.paint_overlay_mut()
        && !o.tiles.is_empty()
    {
        o.taken();
        tex.clear();
    }
    let Some(o) = t.paint_overlay_mut() else {
        tex.clear();
        return;
    };
    if *owner != uid {
        tex.clear();
        *owner = uid;
        o.dirty.extend(o.tiles.keys().copied());
    }
    let side = crate::paint::OVERLAY_TILE as usize;
    for key in o.dirty.drain() {
        let Some(img) = o.tiles.get(&key) else {
            continue;
        };
        let ci = egui::ColorImage::from_rgba_unmultiplied([side, side], img.as_raw());
        // Nearest: the pencil's pixels stay sharp.
        let opts = egui::TextureOptions::NEAREST;
        match tex.get_mut(&key) {
            Some(h) => h.set(ci, opts),
            None => {
                let name = format!("paint-overlay/{uid}/{}/{}", key.0, key.1);
                tex.insert(key, ui.ctx().load_texture(name, ci, opts));
            }
        }
    }
    let painter = ui.painter_at(canvas.intersect(r));
    let t = side as f32;
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    for (key, h) in tex.iter() {
        let min = to_screen([key.0 as f32 * t, key.1 as f32 * t], r, zoom);
        let rect = Rect::from_min_size(min, egui::vec2(t * zoom, t * zoom));
        painter.image(h.id(), rect, uv, Color32::WHITE);
    }
}

fn overlays(
    ui: &mut egui::Ui,
    s: &mut Shell,
    canvas: Rect,
    r: Rect,
    zoom: f32,
    pointer: Option<Pos2>,
    pan_mode: bool,
) {
    paint_overlay(ui, s, canvas, r, zoom);
    let painter = ui.painter_at(canvas);
    // The selected layer's mask (outside the mask — in red), when the brush or eraser is active.
    if matches!(s.tool, Tool::Brush | Tool::Eraser)
        && let Some(tex) = s.mask_overlay(ui.ctx())
    {
        painter.image(
            tex.id(),
            r,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    }
    // Selection: the current one and the one being dragged (with Shift / Alt both are visible).
    let current = s
        .tab()
        .and_then(|t| t.selection.as_ref().map(|x| x.shape.clone()));
    let size = pic_size(s);
    let dragged = s.sel_drag.as_ref().and_then(|d| d.shape(s.tool, size));
    // During crop with straighten the selection outline would not match the rotated image.
    let current = current.filter(|_| super::crop::view_angle(s) == 0.0);
    let shapes = match (current, dragged) {
        (c, Some(d)) if s.sel_op != SelOp::Replace => vec![c, Some(d)],
        (c, None) => vec![c],
        (_, d) => vec![d],
    };
    // The outline being moved is drawn where it will be.
    let by = s.sel_move.map_or([0.0; 2], |m| m.by);
    let to_screen = |p: [f32; 2], r: Rect, z: f32| to_screen([p[0] + by[0], p[1] + by[1]], r, z);
    let t = ui.input(|i| i.time) as f32;
    let ants = |pts: &[Pos2]| {
        painter.add(egui::Shape::line(
            pts.to_vec(),
            Stroke::new(1.0, Color32::WHITE),
        ));
        painter.extend(egui::Shape::dashed_line_with_offset(
            pts,
            Stroke::new(1.0, Color32::BLACK),
            &[4.0],
            &[4.0],
            (t * 16.0) % 8.0,
        ));
    };
    for shape in shapes.into_iter().flatten() {
        if let Shape::Pixels(a) = &shape {
            for seg in &a.outline {
                ants(&[to_screen(seg[0], r, zoom), to_screen(seg[1], r, zoom)]);
            }
            ui.ctx().request_repaint_after(Duration::from_millis(80));
            continue;
        }
        let mut pts: Vec<Pos2> = shape
            .polygon()
            .into_iter()
            .map(|p| to_screen(p, r, zoom))
            .collect();
        if let Some(&first) = pts.first() {
            pts.push(first);
        }
        ants(&pts);
        ui.ctx().request_repaint_after(Duration::from_millis(80));
    }
    super::shapes::overlay(ui, s, &painter, r, zoom);
    if s.tool == Tool::Pen {
        super::pen::overlay(ui, s, &painter, r, zoom, pointer);
    }
    let pointer = pointer.filter(|p| canvas.contains(*p));
    if brushes::is_brush(s.tool)
        && !pan_mode
        && let Some(p) = pointer.or(s.brush_resize.map(|d| d.at))
    {
        brushes::line_hint(ui, s, &painter, p, r, zoom);
        // A circle; the pencil: the square of pixels (cells) it would paint.
        if !brushes::cursor(s, &painter, Some(p), zoom) {
            let q = to_doc(p, r, zoom);
            // The grid of the last picture or effect selected.
            s.pencil_hover = s.pencil_grid_now();
            let grid = s
                .pencil_hover
                .as_ref()
                .map(|g| g.0)
                .filter(|_| s.pencil_grid);
            let [x0, y0, x1, y1] = crate::paint::square_at(
                q,
                s.pencil.size,
                grid.unwrap_or(crate::paint::Grid::PIXELS),
            );
            let rect = Rect::from_min_max(
                to_screen([x0 as f32, y0 as f32], r, zoom),
                to_screen([x1 as f32, y1 as f32], r, zoom),
            );
            // At least a few screen pixels, so a 1-pixel pencil can be seen zoomed out.
            let rect = if rect.width() < 4.0 {
                Rect::from_center_size(rect.center(), egui::vec2(4.0, 4.0))
            } else {
                rect
            };
            let c = egui::Color32::from_rgb(s.color.0, s.color.1, s.color.2);
            painter.rect_filled(rect, 0.0, c.gamma_multiply(0.45));
            painter.rect_stroke(
                rect,
                0.0,
                Stroke::new(2.0, Color32::BLACK),
                egui::StrokeKind::Outside,
            );
            painter.rect_stroke(
                rect,
                0.0,
                Stroke::new(1.0, Color32::WHITE),
                egui::StrokeKind::Outside,
            );
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::None);
    } else if matches!(
        s.tool,
        Tool::RectSelect | Tool::EllipseSelect | Tool::Lasso | Tool::MagicWand
    ) && !pan_mode
        && pointer.is_some()
    {
        let now = ui.input(|i| i.time);
        let inside = ui.ctx().data(|d| d.get_temp::<f64>(over_sel())) == Some(now);
        ui.ctx().set_cursor_icon(if inside || s.sel_move.is_some() {
            egui::CursorIcon::Move
        } else {
            egui::CursorIcon::Crosshair
        });
    } else if s.tool == Tool::Eyedropper
        && !pan_mode
        && let Some(p) = pointer
    {
        picker_ring(ui, s, &painter, p, to_doc(p, r, zoom));
    } else if s.tool == Tool::Pen
        && !pan_mode
        && let Some(p) = pointer.filter(|p| canvas.contains(*p))
    {
        let icon = super::pen::cursor(ui, s, to_doc(p, r, zoom), zoom);
        ui.ctx().set_cursor_icon(icon);
    }
}

/// The eyedropper while it is pressed: the new colour over the one it replaces, in a ring.
fn picker_ring(ui: &egui::Ui, s: &mut Shell, painter: &egui::Painter, p: Pos2, q: [f32; 2]) {
    if !ui.input(|i| i.pointer.primary_down()) {
        s.picked_over = Some(s.color);
        return;
    }
    let Some(new) = s.color_at(q) else { return };
    let old = s.picked_over.unwrap_or(s.color);
    let arc = |from: f32, r: f32, c: Color32, w: f32| {
        let pts: Vec<Pos2> = (0..=32)
            .map(|i| {
                let a = from + i as f32 / 32.0 * std::f32::consts::PI;
                p + egui::vec2(a.cos(), a.sin()) * r
            })
            .collect();
        painter.add(egui::Shape::line(pts, Stroke::new(w, c)));
    };
    let c = |c: gc_palette::Rgb| Color32::from_rgb(c.0, c.1, c.2);
    painter.circle_stroke(p, 41.0, Stroke::new(10.0, Color32::from_gray(150)));
    arc(std::f32::consts::PI, 30.0, c(new), 14.0);
    arc(0.0, 30.0, c(old), 14.0);
    painter.circle_stroke(p, 22.5, Stroke::new(1.0, Color32::from_black_alpha(120)));
    painter.circle_stroke(p, 46.5, Stroke::new(1.0, Color32::from_black_alpha(120)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Modifiers;

    #[test]
    fn keys_shape_a_frame_and_space_carries_it() {
        let none = Modifiers::NONE;
        let mut d = SelDrag::new([10.0, 10.0], &none, true);
        d.to(Tool::RectSelect, [40.0, 20.0], false, 1.0);
        assert_eq!(d.frame(), Some(([10.0, 10.0], [40.0, 20.0])));
        d.keys(&Modifiers::SHIFT);
        assert_eq!(d.frame(), Some(([10.0, 10.0], [40.0, 40.0])));
        d.keys(&Modifiers::ALT);
        assert_eq!(d.frame(), Some(([-20.0, 0.0], [40.0, 20.0])));
        // Space: the whole frame moves, then it goes on growing.
        d.keys(&none);
        d.to(Tool::RectSelect, [45.0, 30.0], true, 1.0);
        assert_eq!(d.frame(), Some(([15.0, 20.0], [45.0, 30.0])));
        d.to(Tool::RectSelect, [50.0, 60.0], false, 1.0);
        assert_eq!(d.frame(), Some(([15.0, 20.0], [50.0, 60.0])));
    }

    #[test]
    fn shift_at_the_press_adds_and_later_makes_a_square() {
        // Held from the press with a selection there: it only combines…
        let mut d = SelDrag::new([0.0, 0.0], &Modifiers::SHIFT, true);
        d.to(Tool::RectSelect, [30.0, 10.0], false, 1.0);
        d.keys(&Modifiers::SHIFT);
        assert_eq!(d.frame(), Some(([0.0, 0.0], [30.0, 10.0])));
        // …let go and pressed again: a square.
        d.keys(&Modifiers::NONE);
        d.keys(&Modifiers::SHIFT);
        assert_eq!(d.frame(), Some(([0.0, 0.0], [30.0, 30.0])));
        // Nothing to add to: a square at once.
        let mut d = SelDrag::new([0.0, 0.0], &Modifiers::SHIFT, false);
        d.to(Tool::RectSelect, [30.0, 10.0], false, 1.0);
        assert_eq!(d.frame(), Some(([0.0, 0.0], [30.0, 30.0])));
    }

    #[test]
    fn keys_borrow_a_tool() {
        assert_eq!(
            borrowed(Tool::Paint, &Modifiers::ALT),
            Some(Tool::Eyedropper)
        );
        assert_eq!(
            borrowed(Tool::Brush, &Modifiers::ALT),
            None,
            "it hides then"
        );
        assert_eq!(borrowed(Tool::Lasso, &Modifiers::COMMAND), Some(Tool::Move));
        assert_eq!(borrowed(Tool::Pen, &Modifiers::COMMAND), None);
        assert_eq!(borrowed(Tool::Paint, &Modifiers::NONE), None);
    }
}
