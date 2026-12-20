//! The tone band editor ("Tone Shapes"): a bar from black to white split into bands, each
//! with its shape; drag a boundary to move it, click a band to pick it, then set its shape,
//! size and width below.
use super::icons;
use super::widgets;
use crate::i18n::I18n;
use crate::theme;
use eframe::egui::{self, Color32, RichText, Sense, Stroke, pos2, vec2};
use gc_core::bands;
use gc_core::{ControlDef, EffectInstance, ParamValue};

/// The shapes a band can take (a font symbol is not one of them).
fn shape_options() -> Vec<&'static str> {
    gc_algos::motion::shapes::SHAPES_OR_NONE
        .iter()
        .copied()
        .filter(|s| *s != "symbol")
        .collect()
}

pub fn editor(ui: &mut egui::Ui, t: &I18n, c: &ControlDef, e: &mut EffectInstance) {
    let mut b = bands::parse(e.params.text(c.id));
    let sel_id = egui::Id::unique("bands-sel").with(c.id);
    let drag_id = egui::Id::unique("bands-drag").with(c.id);
    let mut sel = ui
        .data(|d| d.get_temp::<usize>(sel_id))
        .unwrap_or(1.min(b.len() - 1))
        .min(b.len() - 1);

    ui.label(widgets::ctl_label(t, c.label));
    let (rect, resp) = ui.allocate_exact_size(
        vec2(ui.available_width().max(120.0), 40.0),
        Sense::click_and_drag(),
    );
    let tip = t.tr("bands-bar-tip");
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, &tip));
    let resp = resp.on_hover_text(&tip);
    let x_of = |tone: f32| rect.left() + rect.width() * tone / 256.0;
    let tone_of = |x: f32| ((x - rect.left()) / rect.width() * 256.0).clamp(0.0, 255.0);

    // Dragging the nearest boundary (band starts 1…), or picking a band with a click.
    if resp.drag_started()
        && let Some(p) = resp.interact_pointer_pos()
    {
        let near = (1..b.len())
            .map(|i| (i, (x_of(b[i].start as f32) - p.x).abs()))
            .filter(|(_, d)| *d < 8.0)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i);
        ui.data_mut(|d| match near {
            Some(i) => {
                d.insert_temp(drag_id, i);
            }
            None => d.remove::<usize>(drag_id),
        });
    }
    let dragging = ui.data(|d| d.get_temp::<usize>(drag_id));
    if resp.dragged()
        && let (Some(i), Some(p)) = (dragging, resp.interact_pointer_pos())
        && i < b.len()
    {
        bands::set_start(&mut b, i, tone_of(p.x));
    }
    if resp.drag_stopped() {
        ui.data_mut(|d| d.remove::<usize>(drag_id));
    }
    if resp.clicked()
        && let Some(p) = resp.interact_pointer_pos()
    {
        sel = bands::band_at(&b, tone_of(p.x));
    }
    if resp.hovered() || dragging.is_some() {
        let over_edge = resp
            .hover_pos()
            .is_some_and(|p| (1..b.len()).any(|i| (x_of(b[i].start as f32) - p.x).abs() < 8.0));
        if over_edge || dragging.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
    }

    // The bar: a grey ramp, the band shapes on top, the picked band outlined.
    let painter = ui.painter_at(rect.expand(2.0));
    let mut mesh = egui::Mesh::default();
    for (i, v) in [0u8, 255].into_iter().enumerate() {
        let x = if i == 0 { rect.left() } else { rect.right() };
        let col = Color32::from_gray(v);
        mesh.colored_vertex(pos2(x, rect.top()), col);
        mesh.colored_vertex(pos2(x, rect.bottom()), col);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 2, 3);
    painter.add(mesh);
    for (i, band) in b.iter().enumerate() {
        let (x0, x1) = (
            x_of(band.start as f32),
            x_of(bands::end(&b, i) as f32 + 1.0),
        );
        let seg = egui::Rect::from_x_y_ranges(x0..=x1, rect.y_range());
        let mid = (band.start as f32 + bands::end(&b, i) as f32) / 2.0;
        let fg = if mid > 128.0 {
            Color32::from_gray(20)
        } else {
            Color32::from_gray(235)
        };
        let side = (seg.width() - 4.0).min(rect.height() - 8.0);
        if band.shape == "none" && side >= 8.0 {
            // An empty band: a thin cross, light on dark tones and dark on light ones.
            let r = side * 0.22;
            let c = seg.center();
            let st = Stroke::new(1.5, fg.gamma_multiply(0.8));
            painter.line_segment([c + vec2(-r, -r), c + vec2(r, r)], st);
            painter.line_segment([c + vec2(-r, r), c + vec2(r, -r)], st);
        }
        if band.shape != "none" && side >= 8.0 {
            let tex = super::inspector::shape_texture(ui.ctx(), &band.shape, 40);
            painter.image(
                tex.id(),
                egui::Rect::from_center_size(seg.center(), vec2(side, side)),
                egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                fg,
            );
        }
        if i > 0 {
            painter.line_segment(
                [pos2(x0, rect.top()), pos2(x0, rect.bottom())],
                Stroke::new(2.0, theme::ACCENT),
            );
        }
        if i == sel {
            painter.rect_stroke(
                seg.shrink(1.0),
                2.0,
                Stroke::new(2.0, theme::ACCENT),
                egui::StrokeKind::Inside,
            );
        }
    }

    // Whole-set operations.
    ui.horizontal(|ui| {
        if ui
            .add_enabled(
                b.len() < bands::MAX_BANDS,
                egui::Button::new(t.tr("bands-split")),
            )
            .on_hover_text(t.tr("bands-split-tip"))
            .clicked()
            && bands::split(&mut b, sel)
        {
            sel += 1;
        }
        if ui
            .button(t.tr("bands-distribute"))
            .on_hover_text(t.tr("bands-distribute-tip"))
            .clicked()
        {
            bands::distribute(&mut b);
        }
        if ui
            .button(t.tr("bands-reverse"))
            .on_hover_text(t.tr("bands-reverse-tip"))
            .clicked()
        {
            bands::reverse(&mut b);
        }
    });

    // The picked band.
    let end = bands::end(&b, sel);
    let many = b.len() > 1;
    let band = &mut b[sel];
    ui.label(
        RichText::new(t.tr_args(
            "bands-picked",
            &[
                ("n", (sel + 1).into()),
                ("from", band.start.into()),
                ("to", end.into()),
            ],
        ))
        .color(theme::TEXT_DIM),
    );
    let mut removed = false;
    widgets::grid(ui, ("bands-band", c.id), |ui| {
        ui.label(t.tr("bands-shape"));
        ui.horizontal(|ui| {
            let mut v = band.shape.clone();
            egui::ComboBox::from_id_salt(("bands-shape", c.id))
                .selected_text(widgets::opt_label(t, &v))
                .width((ui.available_width() - 30.0).max(60.0))
                .show_ui(ui, |ui| {
                    super::inspector::shape_grid(ui, t, &shape_options(), &mut v);
                });
            band.shape = v;
            removed = ui
                .add_enabled(many, egui::Button::new(icons::CLOSE).small())
                .on_hover_text(t.tr("bands-remove"))
                .clicked();
        });
        ui.end_row();
        widgets::slider_d(
            ui,
            &t.tr("bands-size"),
            &mut band.size,
            0.0..=300.0,
            1.0,
            100.0,
        );
        widgets::slider_d(
            ui,
            &t.tr("bands-width"),
            &mut band.width,
            10.0..=300.0,
            1.0,
            100.0,
        );
    });
    if removed && bands::remove(&mut b, sel) {
        sel = sel.saturating_sub(1);
    }

    ui.data_mut(|d| d.insert_temp(sel_id, sel));
    let v = bands::format(&bands::normalize(b));
    e.params.0.insert(c.id.into(), ParamValue::Text(v));
}
