//! Меню «Зображення» (поворот, віддзеркалення, обрізання, розмір) і вікно «Розмір зображення».
use crate::{Shell, theme};
use eframe::egui::{self, RichText};
use gc_core::transform::Transform;

/// Відкрите вікно «Розмір зображення».
pub struct ResizeDialog {
    pub w: u32,
    pub h: u32,
    pub keep_ratio: bool,
}

fn item(ui: &mut egui::Ui, text: String, shortcut: &str, enabled: bool) -> bool {
    ui.add_enabled(enabled, egui::Button::new(text).shortcut_text(shortcut))
        .clicked()
}

pub fn menu(ui: &mut egui::Ui, s: &mut Shell) {
    let Some(t) = s.tab() else {
        ui.label(RichText::new(s.tr("image-no-doc")).color(theme::TEXT_DIM));
        return;
    };
    let (w, h) = (t.doc.width, t.doc.height);
    let video = t.video.is_some();
    let has_sel = t.selection.is_some();
    ui.label(
        RichText::new(
            s.i18n
                .tr_args("image-size", &[("w", w.into()), ("h", h.into())]),
        )
        .color(theme::TEXT_DIM),
    );
    if video {
        ui.label(
            RichText::new(s.tr("image-video-note"))
                .color(theme::TEXT_DIM)
                .small(),
        );
    }
    ui.separator();
    let on = !video;
    let run = |s: &mut Shell, t: Transform, label: &str| {
        s.with_tab(|tab| {
            tab.transform(t, label);
        });
    };
    if item(ui, s.tr("image-rot-cw"), "", on) {
        run(s, Transform::Rot90, "Rotate");
    }
    if item(ui, s.tr("image-rot-ccw"), "", on) {
        run(s, Transform::Rot270, "Rotate");
    }
    if item(ui, s.tr("image-rot-180"), "", on) {
        run(s, Transform::Rot180, "Rotate");
    }
    ui.separator();
    if item(ui, s.tr("image-flip-h"), "", on) {
        run(s, Transform::FlipH, "Flip");
    }
    if item(ui, s.tr("image-flip-v"), "", on) {
        run(s, Transform::FlipV, "Flip");
    }
    ui.separator();
    if item(ui, s.tr("image-crop"), "", on && has_sel)
        && let Some((x, y, cw, ch)) = s.tab().and_then(|t| t.selection_bounds())
    {
        run(s, Transform::Crop { x, y, w: cw, h: ch }, "Crop");
    }
    if item(ui, s.tr("image-resize"), "", on) {
        s.resize_dialog = Some(ResizeDialog {
            w,
            h,
            keep_ratio: true,
        });
    }
}

pub fn resize_window(ctx: &egui::Context, s: &mut Shell) {
    let Some((w0, h0)) = s.tab().map(|t| (t.doc.width, t.doc.height)) else {
        s.resize_dialog = None;
        return;
    };
    let Some(d) = s.resize_dialog.as_mut() else {
        return;
    };
    let mut open = true;
    let mut apply = false;
    let mut cancel = false;
    let (tw, th, tk, tok, tcancel) = (
        s.i18n.tr("resize-width"),
        s.i18n.tr("resize-height"),
        s.i18n.tr("resize-keep"),
        s.i18n.tr("resize-apply"),
        s.i18n.tr("exp-cancel"),
    );
    egui::Window::new(s.i18n.tr("image-resize-title"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            let ratio = w0 as f64 / h0 as f64;
            egui::Grid::new("resize-grid")
                .num_columns(2)
                .spacing([12.0, 8.0])
                .show(ui, |ui| {
                    ui.label(tw);
                    if ui
                        .add(
                            egui::DragValue::new(&mut d.w)
                                .range(1..=16384)
                                .suffix(" px"),
                        )
                        .changed()
                        && d.keep_ratio
                    {
                        d.h = ((d.w as f64 / ratio).round() as u32).max(1);
                    }
                    ui.end_row();
                    ui.label(th);
                    if ui
                        .add(
                            egui::DragValue::new(&mut d.h)
                                .range(1..=16384)
                                .suffix(" px"),
                        )
                        .changed()
                        && d.keep_ratio
                    {
                        d.w = ((d.h as f64 * ratio).round() as u32).max(1);
                    }
                    ui.end_row();
                    ui.label("");
                    ui.checkbox(&mut d.keep_ratio, tk);
                    ui.end_row();
                });
            ui.horizontal(|ui| {
                for pct in [25u32, 50, 200] {
                    if ui.small_button(format!("{pct}%")).clicked() {
                        d.w = (w0 * pct / 100).max(1);
                        d.h = (h0 * pct / 100).max(1);
                    }
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                apply = ui.button(RichText::new(tok).strong()).clicked();
                cancel = ui.button(tcancel).clicked();
            });
        });
    if apply {
        let (w, h) = (d.w, d.h);
        s.resize_dialog = None;
        if (w, h) != (w0, h0) {
            s.with_tab(|t| {
                t.transform(Transform::Resize { w, h }, "Image size");
            });
        }
    } else if !open || cancel {
        s.resize_dialog = None;
    }
}
