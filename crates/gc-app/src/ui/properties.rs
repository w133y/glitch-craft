//! Панель «Властивості» вибраного шару. UI редагує копії назви й даних шару; якщо щось
//! змінилося — `begin_edit` (один крок історії на серію) і запис у документ.
use super::widgets::{self, CATEGORIES, category_key, grid};
use crate::i18n::I18n;
use crate::state::default_params;
use crate::{Shell, theme};
use eframe::egui::{self, RichText};
use gc_core::{Control, EffectInstance, LayerKind, ParamValue};

pub fn show(ui: &mut egui::Ui, s: &mut Shell) {
    let none = s.tr("props-none");
    let Some(t) = s.tab() else {
        ui.label(RichText::new(none).color(theme::TEXT_DIM));
        return;
    };
    let Some(layer) = t.selected.and_then(|id| t.doc.find(id)) else {
        ui.label(RichText::new(none).color(theme::TEXT_DIM));
        return;
    };
    let id = layer.id;
    let mut name = layer.name.clone();
    let mut opacity = layer.opacity;
    let mut falloff = layer.falloff.clone();
    let mut kind = match &layer.kind {
        LayerKind::Effect(e) => Some(LayerKind::Effect(e.clone())),
        LayerKind::Adjustment(a) => Some(LayerKind::Adjustment(a.clone())),
        _ => None,
    };
    let t18 = &s.i18n;
    if t.is_locked(id) {
        ui.label(RichText::new(t18.tr("props-locked")).color(theme::WARN));
        ui.disable();
    }
    grid(ui, "props-head", |ui| {
        ui.label(t18.tr("props-name"));
        ui.add(egui::TextEdit::singleline(&mut name).desired_width(f32::INFINITY));
        ui.end_row();
    });
    let mut replace = None;
    let mut req = Requests::default();
    let custom: Vec<gc_palette::Palette> = s
        .palettes
        .custom
        .iter()
        .map(|c| c.palette.clone())
        .collect();
    match (&mut kind, &layer.kind) {
        (Some(LayerKind::Effect(e)), _) => replace = effect(ui, t18, e, &custom, &mut req),
        (Some(LayerKind::Adjustment(a)), _) => {
            ui.separator();
            widgets::adjustments(ui, "adj-layer", t18, a);
        }
        (_, LayerKind::Group { children }) => {
            ui.label(
                RichText::new(t18.tr_args("props-group", &[("n", children.len().into())]))
                    .color(theme::TEXT_DIM),
            );
            ui.add_space(4.0);
            grid(ui, "props-group", |ui| {
                // «Сила» стилю = непрозорість групи; порівнюємо відсотки, щоб не писати
                // шум округлення.
                let before = (opacity * 100.0).round();
                let mut pct = before;
                widgets::slider(ui, &t18.tr("props-strength"), &mut pct, 0.0..=100.0, 1.0);
                if pct != before {
                    opacity = pct / 100.0;
                }
            });
            ui.label(
                RichText::new(t18.tr("props-strength-hint"))
                    .small()
                    .color(theme::TEXT_DIM),
            );
            ui.add_space(6.0);
            req.vary = ui
                .button(t18.tr("props-vary"))
                .on_hover_text(t18.tr("props-vary-tip"))
                .clicked();
        }
        (_, LayerKind::Image(il)) => {
            ui.label(t18.tr_args(
                "props-image",
                &[
                    ("w", il.image.width().into()),
                    ("h", il.image.height().into()),
                ],
            ));
        }
        _ => {}
    }
    ui.separator();
    super::falloff::section(ui, t18, id, &mut falloff);
    let changed = name != layer.name
        || opacity != layer.opacity
        || falloff != layer.falloff
        || kind.as_ref().is_some_and(|k| *k != layer.kind);
    if changed {
        s.with_tab(|t| {
            t.begin_edit(id);
            let l = t.doc.find_mut(id).expect("selected");
            l.name = name;
            l.opacity = opacity;
            l.falloff = falloff;
            if let Some(k) = kind {
                l.kind = k;
            }
        });
    }
    if let Some(algo) = replace {
        s.with_tab(|t| t.replace_algorithm(algo));
    }
    if req.vary {
        s.with_tab(|t| {
            t.randomize_selected(crate::random::fresh_seed());
        });
    }
    if req.open_post {
        s.focus_panel = Some(super::Panel::PostFx);
    }
    if req.export_ascii {
        s.export_ascii();
    }
    if req.edit_palette
        && let Some(LayerKind::Effect(e)) = s.tab().and_then(|t| t.doc.find(id)).map(|l| &l.kind)
    {
        let name = e.palette.name.clone();
        let Shell {
            palette_editor,
            palettes,
            ..
        } = s;
        palette_editor.open_with(palettes, &name);
    }
}

/// Діалог вибору файлу для контрола `File`.
fn pick_file(t: &I18n, kind: gc_core::FileKind) -> Option<std::path::PathBuf> {
    let d = rfd::FileDialog::new();
    match kind {
        gc_core::FileKind::Font => d.add_filter(t.tr("dlg-fonts"), &["ttf", "otf"]),
        gc_core::FileKind::Image => {
            d.add_filter(t.tr("dlg-images"), &["png", "jpg", "jpeg", "webp"])
        }
    }
    .pick_file()
}

fn random_seed() -> u64 {
    crate::random::Rng::new(crate::random::fresh_seed()).next_u64() % 1_000_000
}

/// Повертає новий алгоритм, якщо його вибрано в списку.
/// Що попросили властивості ефекту, крім змін самого шару.
#[derive(Default)]
struct Requests {
    open_post: bool,
    edit_palette: bool,
    /// «🎲 Варіація» для групи.
    vary: bool,
    /// Експорт ASCII-шару в текст.
    export_ascii: bool,
}

fn effect(
    ui: &mut egui::Ui,
    t: &I18n,
    e: &mut EffectInstance,
    custom: &[gc_palette::Palette],
    req: &mut Requests,
) -> Option<&'static str> {
    let meta = gc_algos::get(&e.algo_id).map(|x| x.meta());
    let mut replace = None;
    // Постобробка — у власній панелі; посилання вгорі, щоб її не доводилося шукати.
    let n = super::postfx::enabled_count(&e.post);
    let text = t.tr_args("props-post-link", &[("n", n.into())]);
    let color = if n > 0 { theme::ACCENT } else { theme::TEXT };
    if ui
        .add(egui::Button::new(RichText::new(text).color(color)).right_text("⏵"))
        .on_hover_text(t.tr("post-hint"))
        .clicked()
    {
        req.open_post = true;
    }
    grid(ui, "props-effect", |ui| {
        ui.label(t.tr("props-algorithm"));
        let current = meta.map_or(e.algo_id.as_str(), |m| m.name);
        egui::ComboBox::from_id_salt("algo")
            .selected_text(current)
            .width(ui.available_width())
            .height(480.0)
            .show_ui(ui, |ui| {
                for cat in CATEGORIES {
                    ui.label(
                        RichText::new(t.tr(category_key(cat)))
                            .color(theme::TEXT_DIM)
                            .small(),
                    );
                    for m in gc_algos::all()
                        .iter()
                        .map(|x| x.meta())
                        .filter(|m| m.category == cat)
                    {
                        if ui.selectable_label(m.id == e.algo_id, m.name).clicked()
                            && m.id != e.algo_id
                        {
                            replace = Some(m.id);
                        }
                    }
                }
            });
        ui.end_row();
        let Some(meta) = meta else { return };
        let f = meta.features;
        if f.palette {
            ui.label(t.tr("props-palette"));
            ui.vertical(|ui| {
                egui::ComboBox::from_id_salt("palette")
                    .selected_text(&e.palette.name)
                    .width(ui.available_width())
                    .height(480.0)
                    .show_ui(ui, |ui| {
                        if !custom.is_empty() {
                            ui.label(
                                RichText::new(t.tr("pal-custom"))
                                    .color(theme::ACCENT)
                                    .small(),
                            );
                            for p in custom {
                                if ui
                                    .selectable_label(p.name == e.palette.name, &p.name)
                                    .clicked()
                                {
                                    e.palette = p.clone();
                                }
                            }
                        }
                        let mut cat = "";
                        for p in gc_palette::builtin() {
                            if p.category != cat {
                                cat = &p.category;
                                ui.label(RichText::new(cat).color(theme::TEXT_DIM).small());
                            }
                            if ui
                                .selectable_label(p.name == e.palette.name, &p.name)
                                .clicked()
                            {
                                e.palette = p.clone();
                            }
                        }
                    });
                ui.horizontal(|ui| {
                    if ui
                        .small_button("✏")
                        .on_hover_text(t.tr("pal-edit"))
                        .clicked()
                    {
                        req.edit_palette = true;
                    }
                    widgets::swatches(ui, &e.palette.colors);
                });
            });
            ui.end_row();
        }
        if f.depth {
            ui.label(t.tr("props-depth"));
            ui.spacing_mut().slider_width = (ui.available_width() - 64.0).max(60.0);
            ui.add(egui::Slider::new(&mut e.color_depth, 2..=256));
            ui.end_row();
        }
        if f.dpi {
            ui.label(t.tr("props-dpi"));
            ui.add(egui::Slider::new(&mut e.dpi_scale, 1..=16));
            ui.end_row();
        }
        if f.lum {
            widgets::slider(
                ui,
                &t.tr("props-lum"),
                &mut e.lum_threshold,
                -1.0..=1.0,
                0.01,
            );
        }
        ui.label(t.tr("props-seed"));
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut e.seed));
            if ui
                .small_button("🎲")
                .on_hover_text(t.tr("props-randomize"))
                .clicked()
            {
                e.seed = random_seed();
            }
        });
        ui.end_row();
    });
    if let Some(meta) = meta {
        ui.label(
            RichText::new(widgets::fx_description(t, meta))
                .small()
                .color(theme::TEXT_DIM),
        );
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(RichText::new(t.tr("props-params")).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button(t.tr("props-reset")).clicked() {
                    e.params = default_params(&e.algo_id);
                }
            });
        });
        if meta.controls.is_empty() {
            ui.label(RichText::new(t.tr("props-no-params")).color(theme::TEXT_DIM));
        }
        grid(ui, "props-params", |ui| {
            for c in meta.controls {
                if !gc_algos::text::control_shown(meta.id, c.id, &e.params) {
                    continue;
                }
                let label = widgets::ctl_label(t, c.label);
                match c.control {
                    Control::Slider {
                        min,
                        max,
                        step,
                        default,
                    } => {
                        let mut v = e.params.num(c.id);
                        widgets::slider_f64_d(ui, &label, &mut v, min..=max, step, "", default);
                        e.params.set(c.id, v);
                    }
                    Control::Dial { default } => {
                        let mut v = e.params.num(c.id);
                        widgets::slider_f64_d(ui, &label, &mut v, 0.0..=360.0, 1.0, "°", default);
                        e.params.set(c.id, v);
                    }
                    Control::Toggle { .. } => {
                        let mut v = e.params.flag(c.id);
                        widgets::check(ui, &label, &mut v);
                        e.params.set(c.id, v);
                    }
                    Control::Dropdown { options, .. } => {
                        ui.label(&label);
                        let mut v = e.params.text(c.id).to_string();
                        egui::ComboBox::from_id_salt(("dd", c.id))
                            .selected_text(widgets::opt_label(t, &v))
                            .width(ui.available_width())
                            .show_ui(ui, |ui| {
                                for o in options {
                                    ui.selectable_value(
                                        &mut v,
                                        o.to_string(),
                                        widgets::opt_label(t, o),
                                    );
                                }
                            });
                        e.params.0.insert(c.id.into(), ParamValue::Text(v));
                        ui.end_row();
                    }
                    Control::Text {
                        max_len, multiline, ..
                    } => {
                        ui.label(&label);
                        let mut v = e.params.text(c.id).to_string();
                        let edit = if multiline {
                            egui::TextEdit::multiline(&mut v).desired_rows(3)
                        } else {
                            egui::TextEdit::singleline(&mut v)
                        };
                        ui.add(edit.char_limit(max_len).desired_width(f32::INFINITY));
                        e.params.0.insert(c.id.into(), ParamValue::Text(v));
                        ui.end_row();
                    }
                    Control::File { kind } => {
                        ui.label(&label);
                        let mut v = e.params.text(c.id).to_string();
                        ui.horizontal(|ui| {
                            let name = std::path::Path::new(&v)
                                .file_name()
                                .map(|n| n.to_string_lossy().to_string());
                            let shown = name.clone().unwrap_or_else(|| t.tr("props-file-none"));
                            if ui
                                .small_button("…")
                                .on_hover_text(t.tr("props-file-pick"))
                                .clicked()
                                && let Some(p) = pick_file(t, kind)
                            {
                                v = p.display().to_string();
                            }
                            if name.is_some()
                                && ui
                                    .small_button("✖")
                                    .on_hover_text(t.tr("props-file-clear"))
                                    .clicked()
                            {
                                v.clear();
                            }
                            ui.add(egui::Label::new(shown).truncate()).on_hover_text(&v);
                        });
                        e.params.0.insert(c.id.into(), ParamValue::Text(v));
                        ui.end_row();
                    }
                }
            }
        });
        if meta.id == "ascii"
            && ui
                .button(t.tr("file-export-ascii"))
                .on_hover_text(t.tr("file-export-ascii-tip"))
                .clicked()
        {
            req.export_ascii = true;
        }
    }
    ui.separator();
    egui::CollapsingHeader::new(RichText::new(t.tr("props-pre")).strong())
        .id_salt("pre")
        .show(ui, |ui| widgets::adjustments(ui, "pre", t, &mut e.pre));
    replace
}
