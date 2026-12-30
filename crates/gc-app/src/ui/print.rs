//! The "Print" window: the page with the picture on it, paper, orientation, size, margins
//! and (with CUPS) the printer and copies.
use crate::print::{Fit, Orient, Paper, PrintOptions, layout};
use crate::{Shell, theme};
use eframe::egui::{self, RichText, TextureHandle};
use std::sync::{Arc, Weak};

pub struct PrintDialog {
    pub opts: PrintOptions,
    /// CUPS printers (none on Windows: its own window asks).
    pub printers: Vec<String>,
    /// The picture's texture and what it was made from.
    tex: Option<(Weak<gc_core::Image>, TextureHandle)>,
}

impl PrintDialog {
    pub fn new() -> Self {
        Self {
            opts: PrintOptions::default(),
            printers: crate::print::printers(),
            tex: None,
        }
    }
}

impl Default for PrintDialog {
    fn default() -> Self {
        Self::new()
    }
}

/// The page preview box, points.
const PAGE_BOX: egui::Vec2 = egui::vec2(260.0, 330.0);

pub fn window(ctx: &egui::Context, s: &mut Shell) {
    if s.print.is_none() {
        return;
    }
    let Some(img) = s.result_image() else {
        s.print = None;
        return;
    };
    let tr = |k: &str| s.i18n.tr(k);
    let (tpaper, torient, tsize, tmargins, tprinter, tcopies, tdefault) = (
        tr("print-paper"),
        tr("print-orient"),
        tr("print-size"),
        tr("print-margins"),
        tr("print-printer"),
        tr("print-copies"),
        tr("print-default"),
    );
    let orients = [
        (Orient::Auto, tr("print-auto")),
        (Orient::Portrait, tr("new-portrait")),
        (Orient::Landscape, tr("new-landscape")),
    ];
    let fits = [
        (Fit::Fit, tr("print-fit"), tr("print-fit-tip")),
        (Fit::Fill, tr("print-fill"), tr("print-fill-tip")),
        (Fit::Actual, tr("print-actual"), tr("print-actual-tip")),
    ];
    let (tok, tcancel, title, twin) = (
        tr("print-go"),
        tr("exp-cancel"),
        tr("print-title"),
        tr("print-windows"),
    );
    let d = s.print.as_mut().expect("open");
    let key = Arc::downgrade(&img);
    if d.tex.as_ref().is_none_or(|t| !t.0.ptr_eq(&key)) {
        let tex = ctx.load_texture(
            "print-picture",
            crate::color_image(&img),
            egui::TextureOptions::NEAREST,
        );
        d.tex = Some((key, tex));
    }
    let (iw, ih) = img.dimensions();
    let mut open = true;
    let (mut go, mut cancel) = (false, false);
    egui::Window::new(title)
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            ui.horizontal_top(|ui| {
                page_preview(ui, d, iw, ih);
                ui.vertical(|ui| {
                    let o = &mut d.opts;
                    egui::Grid::new("print-grid")
                        .num_columns(2)
                        .spacing([10.0, 8.0])
                        .show(ui, |ui| {
                            ui.label(&tpaper);
                            egui::ComboBox::from_id_salt("print-paper")
                                .width(200.0)
                                .selected_text(o.paper.label())
                                .show_ui(ui, |ui| {
                                    for p in Paper::ALL {
                                        ui.selectable_value(&mut o.paper, p, p.label());
                                    }
                                });
                            ui.end_row();
                            ui.label(&torient);
                            ui.horizontal(|ui| {
                                for (v, n) in &orients {
                                    ui.selectable_value(&mut o.orient, *v, n);
                                }
                            });
                            ui.end_row();
                            ui.label(&tsize);
                            ui.horizontal(|ui| {
                                for (v, n, tip) in &fits {
                                    ui.selectable_value(&mut o.fit, *v, n).on_hover_text(tip);
                                }
                            });
                            ui.end_row();
                            if o.fit == Fit::Actual {
                                ui.label(tr("new-dpi"));
                                ui.horizontal(|ui| {
                                    ui.add(
                                        egui::DragValue::new(&mut o.dpi)
                                            .range(36..=1200)
                                            .suffix(" dpi"),
                                    );
                                    for v in [72, 150, 300] {
                                        ui.selectable_value(&mut o.dpi, v, v.to_string());
                                    }
                                });
                                ui.end_row();
                            }
                            ui.label(&tmargins);
                            ui.add(
                                egui::Slider::new(&mut o.margin_mm, 0.0..=30.0)
                                    .step_by(1.0)
                                    .suffix(" mm"),
                            );
                            ui.end_row();
                            if !cfg!(windows) {
                                ui.label(&tprinter);
                                let cur = o.printer.clone().unwrap_or_else(|| tdefault.clone());
                                egui::ComboBox::from_id_salt("print-printer")
                                    .width(200.0)
                                    .selected_text(cur)
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(&mut o.printer, None, &tdefault);
                                        for p in &d.printers {
                                            ui.selectable_value(&mut o.printer, Some(p.clone()), p);
                                        }
                                    });
                                ui.end_row();
                                ui.label(&tcopies);
                                ui.add(egui::DragValue::new(&mut o.copies).range(1..=99));
                                ui.end_row();
                            }
                        });
                    ui.add_space(6.0);
                    // How large and how sharp the picture comes out.
                    let l = layout(iw, ih, o);
                    let cm = |px: u32| px as f64 / crate::print::PAGE_DPI as f64 * 2.54;
                    let dpi = iw as f64 / (l.rect.2 as f64 / crate::print::PAGE_DPI as f64);
                    let line = s.i18n.tr_args(
                        "print-summary",
                        &[
                            (
                                "size",
                                format!("{:.1} × {:.1} cm", cm(l.rect.2), cm(l.rect.3)).into(),
                            ),
                            ("dpi", format!("{dpi:.0}").into()),
                        ],
                    );
                    ui.label(RichText::new(line).small().color(theme::TEXT_DIM));
                    if dpi < 150.0 {
                        ui.label(
                            RichText::new(s.i18n.tr("print-low-dpi"))
                                .small()
                                .color(theme::WARN),
                        );
                    }
                    if cfg!(windows) {
                        ui.label(RichText::new(&twin).small().color(theme::TEXT_DIM));
                    }
                });
            });
            ui.separator();
            ui.horizontal(|ui| {
                go = ui
                    .add(egui::Button::new(RichText::new(&tok).strong()))
                    .clicked();
                cancel = ui.button(&tcancel).clicked();
            });
        });
    let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    if go {
        let opts = d.opts.clone();
        s.print = None;
        let page = crate::print::page(&img, &opts);
        match crate::print::send(&page, &opts) {
            Ok(()) => {
                let t = s.tr("print-sent");
                s.notify(t, false);
            }
            Err(e) => {
                let t = s.tr1("print-failed", "err", e);
                s.notify(t, true);
            }
        }
    } else if !open || cancel || esc {
        s.print = None;
    }
}

/// The page scaled into the preview box: paper, margins and the picture where it prints.
fn page_preview(ui: &mut egui::Ui, d: &PrintDialog, iw: u32, ih: u32) {
    let l = layout(iw, ih, &d.opts);
    let (rect, _) = ui.allocate_exact_size(PAGE_BOX, egui::Sense::hover());
    let k = (PAGE_BOX.x / l.page.0 as f32).min(PAGE_BOX.y / l.page.1 as f32);
    let page = egui::Rect::from_center_size(
        rect.center(),
        egui::vec2(l.page.0 as f32 * k, l.page.1 as f32 * k),
    );
    let p = ui.painter();
    p.rect_filled(
        page.translate(egui::vec2(3.0, 3.0)),
        2.0,
        egui::Color32::from_black_alpha(90),
    );
    p.rect_filled(page, 2.0, egui::Color32::WHITE);
    let at = |x: f32, y: f32| page.min + egui::vec2(x * k, y * k);
    let area = egui::Rect::from_min_size(
        at(l.area.0 as f32, l.area.1 as f32),
        egui::vec2(l.area.2 as f32 * k, l.area.3 as f32 * k),
    );
    let pic = egui::Rect::from_min_size(
        at(l.rect.0 as f32, l.rect.1 as f32),
        egui::vec2(l.rect.2 as f32 * k, l.rect.3 as f32 * k),
    );
    if let Some((_, tex)) = &d.tex {
        p.with_clip_rect(area).image(
            tex.id(),
            pic,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
    }
    p.rect_stroke(
        area,
        0.0,
        egui::Stroke::new(1.0, egui::Color32::from_gray(200)),
        egui::StrokeKind::Outside,
    );
}
