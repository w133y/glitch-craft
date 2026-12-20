//! Tools on the canvas: selection (rectangle / ellipse / lasso), the layer mask brush and eraser,
//! "marching ants" along the selection outline, a red overlay outside the mask, the brush circle cursor.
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

/// The shape being dragged on a `w`×`h` picture. A frame and a lasso stop at the picture's
/// edges (they may start beyond them); an ellipse keeps its form and is cut by the edges.
fn drag_shape(tool: Tool, pts: &[[f32; 2]], (w, h): (f32, f32)) -> Option<Shape> {
    let clamp = |p: [f32; 2]| [p[0].clamp(0.0, w), p[1].clamp(0.0, h)];
    let (a, b) = (*pts.first()?, *pts.last()?);
    Some(match tool {
        Tool::RectSelect => Shape::Rect {
            a: clamp(a),
            b: clamp(b),
        },
        Tool::EllipseSelect => Shape::Ellipse { a, b },
        _ => Shape::Lasso(pts.iter().copied().map(clamp).collect()),
    })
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
    if !pan_mode && !xform {
        match tool {
            Tool::Crop => super::crop::canvas(ui, s, resp, r, zoom),
            Tool::RectSelect | Tool::EllipseSelect | Tool::Lasso => {
                // The start is the press point, not where the drag threshold triggered.
                if resp.drag_started_by(egui::PointerButton::Primary)
                    && let Some(p) = ui
                        .input(|i| i.pointer.press_origin())
                        .or(resp.interact_pointer_pos())
                {
                    s.sel_drag = Some(vec![to_doc(p, r, zoom)]);
                    s.sel_op = SelOp::from_modifiers(&ui.input(|i| i.modifiers), s.sel_mode);
                }
                if let (Some(pts), Some(p)) = (&mut s.sel_drag, pointer)
                    && resp.dragged()
                {
                    let q = to_doc(p, r, zoom);
                    if tool == Tool::Lasso {
                        let last = *pts.last().expect("start");
                        if ((q[0] - last[0]).powi(2) + (q[1] - last[1]).powi(2)).sqrt() * zoom > 2.0
                        {
                            pts.push(q);
                        }
                    } else if pts.len() < 2 {
                        pts.push(q);
                    } else {
                        *pts.last_mut().expect("end") = q;
                    }
                }
                if resp.drag_stopped()
                    && let Some(pts) = s.sel_drag.take()
                {
                    let (feather, op, size) = (s.feather, s.sel_op, pic_size(s));
                    if let Some(sh) = drag_shape(tool, &pts, size).filter(|sh| on_picture(sh, size))
                    {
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
            Tool::MagicWand => {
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
                    move_image(ui, s, resp, r, zoom, pointer);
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
                let on_canvas = resp.is_pointer_button_down_on() && primary_down;
                if on_canvas && let Some(p) = pointer {
                    let q = to_doc(p, r, zoom);
                    if !s.tab().is_some_and(|t| t.stroking()) {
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
                    s.with_tab(|t| t.paint_to(q));
                }
            }
            Tool::Brush | Tool::Eraser => {
                let on_canvas = resp.is_pointer_button_down_on() && primary_down;
                if on_canvas && let Some(p) = pointer {
                    let q = to_doc(p, r, zoom);
                    let stroking = s.tab().is_some_and(|t| t.stroking());
                    if !stroking {
                        let brush = s.brush;
                        let ok = s
                            .tab_mut()
                            .is_some_and(|t| t.begin_stroke(tool == Tool::Brush, brush));
                        if !ok {
                            let msg = s.tr("msg-select-layer");
                            s.notify(msg, true);
                        }
                    }
                    s.with_tab(|t| t.stroke_to(q));
                }
            }
            _ => {}
        }
    }
    if !primary_down {
        s.with_tab(|t| t.end_stroke());
    }
    super::xform::update(s);
    super::text_tool::session_ui(ui, s, r, zoom);
    // The tool's outline (in place of the mouse) only over the canvas itself: not over a
    // window or a menu on top of it, unless a stroke started on the canvas goes there.
    let over = pointer.filter(|_| resp.contains_pointer() || resp.dragged());
    overlays(ui, s, canvas, r, zoom, over, pan_mode);
}

/// The position of the layer "Move" drags (a picture — the corner, text — the centre, rounded;
/// an effect — the shift of its result in document px).
fn movable_pos(l: &gc_core::Layer, w: u32, h: u32) -> Option<(i32, i32)> {
    match &l.kind {
        LayerKind::Effect(e) => Some((
            (e.place.x * w as f32).round() as i32,
            (e.place.y * h as f32).round() as i32,
        )),
        LayerKind::Image(im) => Some((im.x, im.y)),
        LayerKind::Text(t) => Some((t.x.round() as i32, t.y.round() as i32)),
        LayerKind::Path(p) => p
            .nodes
            .first()
            .map(|n| (n.p[0].round() as i32, n.p[1].round() as i32)),
        _ => None,
    }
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

/// "Move": drag the selected image or text layer (one history step), with a box around it.
fn move_image(
    ui: &egui::Ui,
    s: &mut Shell,
    resp: &egui::Response,
    r: Rect,
    zoom: f32,
    pointer: Option<Pos2>,
) {
    let image = s.tab().and_then(|t| {
        let l = t.doc.find(t.selected?)?;
        movable_pos(l, t.doc.width, t.doc.height).map(|(x, y)| (l.id, x, y))
    });
    if resp.drag_started_by(egui::PointerButton::Primary) {
        let origin = ui
            .input(|i| i.pointer.press_origin())
            .or(resp.interact_pointer_pos())
            .map(|p| to_doc(p, r, zoom));
        match (image, origin) {
            (Some((id, x, y)), Some(o)) => {
                let locked = s.tab_mut().is_some_and(|t| t.check_locked(id));
                if !locked {
                    s.move_drag = Some((id, [x, y], o));
                }
            }
            _ => {
                let msg = s.tr("msg-move-image-only");
                s.notify(msg, false);
            }
        }
    }
    if let (Some((id, start, origin)), Some(p), Some((cur, x, y))) = (s.move_drag, pointer, image)
        && cur == id
        && resp.dragged()
    {
        let q = to_doc(p, r, zoom);
        let mut want = [
            start[0] + (q[0] - origin[0]).round() as i32,
            start[1] + (q[1] - origin[1]).round() as i32,
        ];
        // Smart guides: the layer box at the wanted place sticks to the canvas and other layers.
        let snapped = if super::snap::active(ui, s) {
            s.tab().and_then(|t| {
                let l = t.doc.find(id)?;
                let (lo, hi) = super::snap::bounds(&frame_of(t, l)?);
                let (ox, oy) = ((want[0] - x) as f32, (want[1] - y) as f32);
                let tg = super::snap::layer_targets(t, id);
                Some(super::snap::snap_box(
                    [lo[0] + ox, lo[1] + oy],
                    [hi[0] + ox, hi[1] + oy],
                    &tg,
                    super::snap::tolerance(zoom),
                ))
            })
        } else {
            None
        };
        if let Some(sn) = &snapped {
            want[0] += sn.dx.round() as i32;
            want[1] += sn.dy.round() as i32;
            super::snap::draw(&ui.painter_at(resp.rect), &sn.lines, r, zoom);
        }
        if want != [x, y] {
            s.with_tab(|t| {
                t.nudge(want[0] - x, want[1] - y);
            });
        }
    }
    if resp.drag_stopped() && s.move_drag.take().is_some() {
        s.with_tab(|t| t.commit_edit());
    }
    // The layer box (the position is already after this frame's move).
    let frame = s.tab().and_then(|t| frame_of(t, t.doc.find(t.selected?)?));
    if let Some(c) = frame {
        let pts: Vec<Pos2> = c.iter().map(|&p| to_screen(p, r, zoom)).collect();
        ui.painter_at(resp.rect).add(egui::Shape::closed_line(
            pts,
            Stroke::new(1.0, theme::ACCENT),
        ));
        if resp.hovered() {
            resp.clone().on_hover_cursor(egui::CursorIcon::Move);
        }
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
    let dragged = s
        .sel_drag
        .as_ref()
        .and_then(|pts| drag_shape(s.tool, pts, size));
    // During crop with straighten the selection outline would not match the rotated image.
    let current = current.filter(|_| super::crop::view_angle(s) == 0.0);
    let shapes = match (current, dragged) {
        (c, Some(d)) if s.sel_op != SelOp::Replace => vec![c, Some(d)],
        (c, None) => vec![c],
        (_, d) => vec![d],
    };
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
        super::pen::overlay(s, &painter, r, zoom, pointer);
    }
    // The colour brush: a circle; the pencil: the square of pixels (cells) it would paint.
    if matches!(s.tool, Tool::Paint | Tool::Pencil)
        && !pan_mode
        && let Some(p) = pointer
        && canvas.contains(p)
    {
        let line = |sh: egui::Shape| painter.add(sh);
        if s.tool == Tool::Paint {
            let b = s.paint_brush;
            let rad = (b.size / 2.0 * zoom).max(1.0);
            line(egui::Shape::circle_stroke(
                p,
                rad,
                Stroke::new(2.0, Color32::BLACK),
            ));
            line(egui::Shape::circle_stroke(
                p,
                rad,
                Stroke::new(1.0, Color32::WHITE),
            ));
            if b.hardness < 0.95 && rad * b.hardness > 2.0 {
                painter.circle_stroke(p, rad * b.hardness, Stroke::new(1.0, theme::TEXT_DIM));
            }
        } else {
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
    } else if matches!(s.tool, Tool::Brush | Tool::Eraser)
        && !pan_mode
        && let Some(p) = pointer
        && canvas.contains(p)
    {
        let rad = (s.brush.radius * zoom).max(1.0);
        painter.circle_stroke(p, rad, Stroke::new(2.0, Color32::BLACK));
        painter.circle_stroke(p, rad, Stroke::new(1.0, Color32::WHITE));
        if s.brush.hardness < 0.95 {
            painter.circle_stroke(
                p,
                rad * s.brush.hardness.max(0.05),
                Stroke::new(1.0, theme::TEXT_DIM),
            );
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::None);
    } else if matches!(
        s.tool,
        Tool::RectSelect | Tool::EllipseSelect | Tool::Lasso | Tool::Pen | Tool::MagicWand
    ) && !pan_mode
        && pointer.is_some_and(|p| canvas.contains(p))
    {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
    }
}
