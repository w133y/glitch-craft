//! The settings window: sections on the left, their settings on the right. Every change is put
//! in force at once and remembered in `settings.json` (nowhere in tests).
use crate::Shell;
use crate::i18n::Lang;
use crate::image_export::ImageFormat;
use crate::settings::{self, Checker};
use crate::theme;
use crate::ui::new_doc::Background;
use eframe::egui::{self, RichText};

/// The sections, in the order of the list.
const PAGES: [&str; 5] = [
    "set-p-general",
    "set-p-interface",
    "set-p-canvas",
    "set-p-speed",
    "set-p-files",
];

fn checker_key(c: Checker) -> &'static str {
    match c {
        Checker::Gray => "set-checker-gray",
        Checker::Light => "set-checker-light",
        Checker::Dark => "set-checker-dark",
        Checker::Plain => "set-checker-plain",
    }
}

pub fn window(ctx: &egui::Context, s: &mut Shell) {
    if !s.show_settings {
        return;
    }
    let before = s.prefs.clone();
    let page_id = egui::Id::unique("settings-page");
    let mut page: usize = ctx.data(|d| d.get_temp(page_id)).unwrap_or(0);
    let mut open = true;
    let mut reset = false;
    egui::Window::new(s.tr("settings-title"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(150.0);
                    for (i, k) in PAGES.iter().enumerate() {
                        if ui.selectable_label(page == i, s.tr(k)).clicked() {
                            page = i;
                        }
                    }
                });
                ui.add_sized([8.0, PAGE.y], egui::Separator::default().vertical());
                // One size for every section: the window does not jump under the mouse.
                ui.vertical(|ui| {
                    ui.set_width(PAGE.x);
                    egui::ScrollArea::vertical()
                        .id_salt(("settings-page", page))
                        .max_height(PAGE.y)
                        .min_scrolled_height(PAGE.y)
                        .auto_shrink(false)
                        .show(ui, |ui| {
                            egui::Grid::new(("settings-grid", page))
                                .num_columns(2)
                                .spacing([12.0, 8.0])
                                .show(ui, |ui| match page {
                                    0 => general(ui, s),
                                    1 => interface(ui, s),
                                    2 => canvas(ui, s),
                                    3 => speed(ui, s),
                                    _ => files(ui, s),
                                });
                        });
                });
            });
            ui.separator();
            ui.horizontal(|ui| {
                if ui
                    .button(s.tr("set-reset"))
                    .on_hover_text(s.tr("set-reset-tip"))
                    .clicked()
                {
                    reset = true;
                }
            });
        });
    ctx.data_mut(|d| d.insert_temp(page_id, page));
    if reset {
        s.prefs.reset();
        s.toolbar = crate::toolbar::Layout::default();
    }
    if s.prefs != before {
        if (s.prefs.export_format, s.prefs.export_scale)
            != (before.export_format, before.export_scale)
        {
            s.export.image.format = s.prefs.export_format;
            s.export.image.scale = s.prefs.export_scale;
        }
        s.apply_prefs(ctx);
        s.save_prefs();
    }
    if !open {
        s.show_settings = false;
    }
}

/// The settings side of the window.
const PAGE: egui::Vec2 = egui::vec2(420.0, 340.0);

/// How wide a note under a setting may be.
const NOTE_W: f32 = 260.0;

/// A grey note under a setting.
fn note(ui: &mut egui::Ui, text: String) {
    ui.label("");
    ui.scope(|ui| {
        ui.set_max_width(NOTE_W);
        ui.add(egui::Label::new(RichText::new(text).small().color(theme::TEXT_DIM)).wrap());
    });
    ui.end_row();
}

fn general(ui: &mut egui::Ui, s: &mut Shell) {
    ui.label(s.tr("menu-language"));
    let cur = s.i18n.lang();
    let mut pick = cur;
    egui::ComboBox::from_id_salt("settings-lang")
        .selected_text(cur.native_name())
        .show_ui(ui, |ui| {
            for l in Lang::ALL {
                ui.selectable_value(&mut pick, l, l.native_name());
            }
        });
    if pick != cur {
        s.choose_lang(pick);
    }
    ui.end_row();
    ui.label(s.tr("settings-memory"));
    if ui.button(s.tr("mem-menu")).clicked() {
        s.show_memory = true;
    }
    ui.end_row();
}

fn interface(ui: &mut egui::Ui, s: &mut Shell) {
    ui.label(s.tr("set-ui-scale"));
    // In force when the slider is let go: the window would otherwise move under the mouse.
    let mut pct = (s.prefs.ui_scale * 100.0).round();
    let r = ui.add(
        egui::Slider::new(
            &mut pct,
            settings::UI_SCALE.start() * 100.0..=settings::UI_SCALE.end() * 100.0,
        )
        .step_by(5.0)
        .suffix(" %"),
    );
    let pending = egui::Id::unique("settings-ui-scale");
    if r.changed() {
        ui.data_mut(|d| d.insert_temp(pending, pct / 100.0));
    }
    if !r.dragged()
        && let Some(v) = ui.data_mut(|d| d.remove_temp::<f32>(pending))
    {
        s.prefs.ui_scale = v;
    }
    ui.end_row();

    ui.label(s.tr("set-canvas-bg"));
    ui.color_edit_button_srgb(&mut s.prefs.canvas_bg);
    ui.end_row();

    ui.label(s.tr("set-checker"));
    let cur = s.prefs.checker;
    egui::ComboBox::from_id_salt("settings-checker")
        .selected_text(s.tr(checker_key(cur)))
        .show_ui(ui, |ui| {
            for c in Checker::ALL {
                ui.selectable_value(&mut s.prefs.checker, c, s.i18n.tr(checker_key(c)));
            }
        });
    ui.end_row();

    ui.label(s.tr("set-checker-cell"));
    ui.add_enabled(
        s.prefs.checker != Checker::Plain,
        egui::Slider::new(&mut s.prefs.checker_cell, settings::CHECKER_CELL).suffix(" pt"),
    );
    ui.end_row();

    ui.label(s.tr("set-tips"));
    let on = s.tr("set-tips-on");
    ui.checkbox(&mut s.prefs.tips, on);
    ui.end_row();
}

fn canvas(ui: &mut egui::Ui, s: &mut Shell) {
    ui.label(s.tr("set-wheel"));
    let (zoom, scroll) = (s.tr("set-wheel-zoom"), s.tr("set-wheel-scroll"));
    ui.horizontal(|ui| {
        ui.radio_value(&mut s.prefs.wheel_zooms, true, zoom);
        ui.radio_value(&mut s.prefs.wheel_zooms, false, scroll);
    });
    ui.end_row();
    note(ui, s.tr("set-wheel-tip"));

    ui.label(s.tr("set-zoom-speed"));
    ui.add(
        egui::Slider::new(&mut s.prefs.zoom_speed, settings::ZOOM_SPEED)
            .logarithmic(true)
            .fixed_decimals(2)
            .prefix("× "),
    );
    ui.end_row();

    ui.label(s.tr("set-undo"));
    ui.add(egui::DragValue::new(&mut s.prefs.undo_steps).range(settings::UNDO_STEPS));
    ui.end_row();

    ui.label(s.tr("set-autosave"));
    ui.horizontal(|ui| {
        ui.checkbox(&mut s.prefs.autosave, "");
        ui.add_enabled(
            s.prefs.autosave,
            egui::Slider::new(&mut s.prefs.autosave_secs, settings::AUTOSAVE_SECS)
                .logarithmic(true)
                .suffix(" s"),
        );
    });
    ui.end_row();
    note(ui, s.tr("set-autosave-tip"));
}

fn speed(ui: &mut egui::Ui, s: &mut Shell) {
    ui.label(s.tr("view-gpu"));
    let has = s.has_gpu();
    ui.add_enabled(has, egui::Checkbox::new(&mut s.prefs.gpu, ""));
    ui.end_row();
    if !has {
        note(ui, s.tr("set-no-gpu"));
    }

    ui.label(s.tr("set-preview"));
    ui.add(
        egui::Slider::new(&mut s.prefs.preview_mpx, settings::PREVIEW_MPX)
            .step_by(0.5)
            .suffix(" Mpx"),
    );
    ui.end_row();
    note(ui, s.tr("set-preview-tip"));

    ui.label(s.tr("set-threads"));
    let auto = s.tr("set-threads-auto");
    ui.add(
        egui::DragValue::new(&mut s.prefs.threads)
            .range(settings::THREADS)
            .custom_formatter(move |v, _| {
                if v == 0.0 {
                    auto.clone()
                } else {
                    format!("{v}")
                }
            }),
    );
    ui.end_row();
    note(
        ui,
        s.i18n.tr_args(
            "set-threads-tip",
            &[("n", (rayon::current_num_threads() as i64).into())],
        ),
    );
}

fn files(ui: &mut egui::Ui, s: &mut Shell) {
    ui.label(s.tr("set-folder"));
    ui.horizontal(|ui| {
        let shown = s
            .prefs
            .folder
            .as_ref()
            .map_or_else(|| s.tr("set-folder-none"), |f| f.display().to_string());
        ui.add(egui::Label::new(shown).truncate())
            .on_hover_text(s.tr("set-folder-tip"));
    });
    ui.end_row();
    ui.label("");
    ui.horizontal(|ui| {
        if ui.button(s.tr("set-folder-pick")).clicked()
            && let Some(dir) = s.file_dialog().pick_folder()
        {
            s.prefs.folder = Some(dir);
        }
        if s.prefs.folder.is_some() && ui.button(s.tr("set-folder-clear")).clicked() {
            s.prefs.folder = None;
        }
    });
    ui.end_row();

    ui.label(s.tr("set-export-format"));
    egui::ComboBox::from_id_salt("settings-format")
        .selected_text(s.prefs.export_format.label())
        .show_ui(ui, |ui| {
            for f in ImageFormat::ALL {
                ui.selectable_value(&mut s.prefs.export_format, f, f.label());
            }
        });
    ui.end_row();
    ui.label(s.tr("set-export-scale"));
    ui.add(
        egui::DragValue::new(&mut s.prefs.export_scale)
            .range(settings::EXPORT_SCALE)
            .speed(0.01)
            .prefix("× "),
    );
    ui.end_row();

    ui.label(s.tr("set-new-doc"));
    let mut own = s.prefs.new_doc.is_some();
    if ui.checkbox(&mut own, s.tr("set-new-own")).changed() {
        s.prefs.new_doc = own.then(|| {
            let d = crate::ui::new_doc::NewDialog::default();
            crate::recent_docs::Made::of(&d, "")
        });
    }
    ui.end_row();
    let bgs = [
        (Background::White, s.tr("bg-white")),
        (Background::Black, s.tr("bg-black")),
        (Background::Transparent, s.tr("bg-transparent")),
        (Background::Color, s.tr("fill-color")),
    ];
    let (tsize, tdpi, tbg, tanim, tsec, tfps) = (
        s.tr("set-new-size"),
        s.tr("new-dpi"),
        s.tr("new-bg"),
        s.tr("new-anim"),
        s.tr("new-seconds"),
        s.tr("new-fps"),
    );
    if let Some(m) = &mut s.prefs.new_doc {
        let max = crate::ui::new_doc::MAX_SIDE;
        ui.label(tsize);
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut m.w).range(1..=max).suffix(" px"));
            ui.label("×");
            ui.add(egui::DragValue::new(&mut m.h).range(1..=max).suffix(" px"));
        });
        ui.end_row();
        ui.label(tdpi);
        ui.add(
            egui::DragValue::new(&mut m.dpi)
                .range(36..=1200)
                .suffix(" dpi"),
        );
        ui.end_row();
        ui.label(tbg);
        ui.horizontal(|ui| {
            let cur = bgs.iter().find(|(b, _)| *b == m.bg).map(|(_, t)| t.clone());
            egui::ComboBox::from_id_salt("settings-new-bg")
                .selected_text(cur.unwrap_or_default())
                .show_ui(ui, |ui| {
                    for (b, t) in &bgs {
                        ui.selectable_value(&mut m.bg, *b, t);
                    }
                });
            if m.bg == Background::Color {
                ui.color_edit_button_srgb(&mut m.color);
            }
        });
        ui.end_row();
        ui.label(tanim);
        ui.horizontal(|ui| {
            ui.add(
                egui::DragValue::new(&mut m.duration)
                    .range(0.1..=600.0)
                    .speed(0.1)
                    .suffix(format!(" {tsec}")),
            );
            ui.add(
                egui::DragValue::new(&mut m.fps)
                    .range(1..=120)
                    .suffix(format!(" {tfps}")),
            );
        });
        ui.end_row();
    }
}
