//! Інструменти на полотні: виділення (прямокутник / еліпс / ласо), кисть і гумка маски шару,
//! «мурахи» по контуру виділення, червоне накладення поза маскою, курсор-коло кисті.
use crate::selection::{Selection, Shape};
use crate::{Shell, Tool, theme};
use eframe::egui::{self, Color32, Pos2, Rect, Stroke, pos2};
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

fn drag_shape(tool: Tool, pts: &[[f32; 2]]) -> Option<Shape> {
    let (a, b) = (*pts.first()?, *pts.last()?);
    Some(match tool {
        Tool::RectSelect => Shape::Rect { a, b },
        Tool::EllipseSelect => Shape::Ellipse { a, b },
        _ => Shape::Lasso(pts.to_vec()),
    })
}

/// Обробка інструментів для відповіді полотна (після навігації).
pub fn canvas(ui: &mut egui::Ui, s: &mut Shell, resp: &egui::Response, pan_mode: bool) {
    let canvas = resp.rect;
    let Some((r, zoom)) = img_rect(s, canvas) else {
        return;
    };
    let pointer = ui.input(|i| i.pointer.hover_pos());
    let primary_down = ui.input(|i| i.pointer.primary_down());
    let tool = s.tool;
    // Піпетка палітри перехоплює клік будь-яким інструментом.
    if s.palette_editor.eyedropper && !pan_mode {
        resp.clone().on_hover_cursor(egui::CursorIcon::Crosshair);
        if resp.clicked()
            && let Some(p) = resp.interact_pointer_pos()
        {
            s.eyedrop(to_doc(p, r, zoom));
        }
        return;
    }
    if !pan_mode {
        match tool {
            Tool::RectSelect | Tool::EllipseSelect | Tool::Lasso => {
                // Початок — точка натискання, а не місце, де спрацював поріг перетягування.
                if resp.drag_started_by(egui::PointerButton::Primary)
                    && let Some(p) = ui
                        .input(|i| i.pointer.press_origin())
                        .or(resp.interact_pointer_pos())
                {
                    s.sel_drag = Some(vec![to_doc(p, r, zoom)]);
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
                    let feather = s.feather;
                    let shape = drag_shape(tool, &pts).filter(Shape::is_meaningful);
                    s.with_tab(|t| t.selection = shape.map(|sh| Selection::new(sh, feather)));
                }
                if resp.clicked() {
                    s.with_tab(|t| t.selection = None);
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
    overlays(ui, s, canvas, r, zoom, pointer, pan_mode);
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
    let painter = ui.painter_at(canvas);
    // Маска вибраного шару (поза маскою — червоним), коли активна кисть або гумка.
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
    // Виділення: поточне або те, що тягнуть.
    let shape = match &s.sel_drag {
        Some(pts) => drag_shape(s.tool, pts),
        None => s
            .tab()
            .and_then(|t| t.selection.as_ref().map(|x| x.shape.clone())),
    };
    if let Some(shape) = shape {
        let mut pts: Vec<Pos2> = shape
            .polygon()
            .into_iter()
            .map(|p| to_screen(p, r, zoom))
            .collect();
        if let Some(&first) = pts.first() {
            pts.push(first);
        }
        let t = ui.input(|i| i.time) as f32;
        painter.add(egui::Shape::line(
            pts.clone(),
            Stroke::new(1.0, Color32::WHITE),
        ));
        painter.extend(egui::Shape::dashed_line_with_offset(
            &pts,
            Stroke::new(1.0, Color32::BLACK),
            &[4.0],
            &[4.0],
            (t * 16.0) % 8.0,
        ));
        ui.ctx().request_repaint_after(Duration::from_millis(80));
    }
    // Курсор кисті.
    if matches!(s.tool, Tool::Brush | Tool::Eraser)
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
    } else if matches!(s.tool, Tool::RectSelect | Tool::EllipseSelect | Tool::Lasso)
        && !pan_mode
        && pointer.is_some_and(|p| canvas.contains(p))
    {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
    }
}
