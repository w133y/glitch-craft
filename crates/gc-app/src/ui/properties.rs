//! Панель «Властивості» вибраного шару. UI редагує копії назви й даних шару; якщо щось
//! змінилося — `begin_edit` (один крок історії на серію) і запис у документ.
use super::widgets::{self, CATEGORIES, category_key, grid};
use crate::i18n::I18n;
use crate::state::default_params;
use crate::{Shell, theme};
use eframe::egui::{self, RichText};
use gc_core::{Control, EffectInstance, LayerKind, ParamValue, PostFx};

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
    let mut kind = match &layer.kind {
        LayerKind::Effect(e) => Some(LayerKind::Effect(e.clone())),
        LayerKind::Adjustment(a) => Some(LayerKind::Adjustment(a.clone())),
        _ => None,
    };
    let t18 = &s.i18n;
    grid(ui, "props-head", |ui| {
        ui.label(t18.tr("props-name"));
        ui.add(egui::TextEdit::singleline(&mut name).desired_width(f32::INFINITY));
        ui.end_row();
    });
    let mut replace = None;
    match (&mut kind, &layer.kind) {
        (Some(LayerKind::Effect(e)), _) => replace = effect(ui, t18, e),
        (Some(LayerKind::Adjustment(a)), _) => {
            ui.separator();
            widgets::adjustments(ui, "adj-layer", t18, a);
        }
        (_, LayerKind::Group { children }) => {
            ui.label(t18.tr_args("props-group", &[("n", children.len().into())]));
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
    let changed = name != layer.name || kind.as_ref().is_some_and(|k| *k != layer.kind);
    if changed {
        s.with_tab(|t| {
            t.begin_edit(id);
            let l = t.doc.find_mut(id).expect("selected");
            l.name = name;
            if let Some(k) = kind {
                l.kind = k;
            }
        });
    }
    if let Some(algo) = replace {
        s.with_tab(|t| t.replace_algorithm(algo));
    }
}

fn random_seed() -> u64 {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1, |d| d.as_nanos() as u64);
    // splitmix64
    let mut z = n.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (z ^ (z >> 31)) % 1_000_000
}

/// Повертає новий алгоритм, якщо його вибрано в списку.
fn effect(ui: &mut egui::Ui, t: &I18n, e: &mut EffectInstance) -> Option<&'static str> {
    let meta = gc_algos::get(&e.algo_id).map(|x| x.meta());
    let mut replace = None;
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
                widgets::swatches(ui, &e.palette.colors);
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
                let label = widgets::ctl_label(t, c.label);
                match c.control {
                    Control::Slider { min, max, step, .. } => {
                        let mut v = e.params.num(c.id);
                        widgets::slider_f64(ui, &label, &mut v, min..=max, step, "");
                        e.params.set(c.id, v);
                    }
                    Control::Dial { .. } => {
                        let mut v = e.params.num(c.id);
                        widgets::slider_f64(ui, &label, &mut v, 0.0..=360.0, 1.0, "°");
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
                            .selected_text(&v)
                            .width(ui.available_width())
                            .show_ui(ui, |ui| {
                                for o in options {
                                    ui.selectable_value(&mut v, o.to_string(), *o);
                                }
                            });
                        e.params.0.insert(c.id.into(), ParamValue::Text(v));
                        ui.end_row();
                    }
                }
            }
        });
    }
    ui.separator();
    egui::CollapsingHeader::new(RichText::new(t.tr("props-pre")).strong())
        .id_salt("pre")
        .show(ui, |ui| widgets::adjustments(ui, "pre", t, &mut e.pre));
    egui::CollapsingHeader::new(RichText::new(t.tr("props-post")).strong())
        .id_salt("post")
        .show(ui, |ui| post_fx(ui, t, &mut e.post));
    replace
}

fn section(ui: &mut egui::Ui, title: String, enabled: bool, body: impl FnOnce(&mut egui::Ui)) {
    let title = if enabled {
        RichText::new(format!("• {title}")).color(theme::ACCENT)
    } else {
        RichText::new(format!("○ {title}"))
    };
    egui::CollapsingHeader::new(title).show(ui, body);
}

fn post_fx(ui: &mut egui::Ui, t: &I18n, p: &mut PostFx) {
    section(ui, t.tr("fx-adjust"), p.adjust.enabled, |ui| {
        widgets::adjustments(ui, "post-adj", t, &mut p.adjust);
    });
    let tint = &mut p.tint;
    section(ui, t.tr("fx-tint"), tint.enabled, |ui| {
        grid(ui, "tint", |ui| {
            widgets::check(ui, &t.tr("adj-enabled"), &mut tint.enabled);
            widgets::color(ui, &t.tr("fx-color"), &mut tint.color);
            ui.label(t.tr("fx-blend"));
            widgets::blend_combo(ui, "tint-blend", t, &mut tint.blend);
            ui.end_row();
            widgets::slider(ui, &t.tr("fx-opacity"), &mut tint.opacity, 0.0..=100.0, 1.0);
        });
    });
    let c = &mut p.chromatic;
    section(ui, t.tr("fx-chromatic"), c.enabled, |ui| {
        grid(ui, "chromatic", |ui| {
            widgets::check(ui, &t.tr("adj-enabled"), &mut c.enabled);
            widgets::slider(
                ui,
                &t.tr("fx-max-displace"),
                &mut c.max_displace,
                0.0..=20.0,
                0.1,
            );
            widgets::slider(ui, &t.tr("fx-red"), &mut c.red, 0.0..=100.0, 1.0);
            widgets::slider(ui, &t.tr("fx-green"), &mut c.green, 0.0..=100.0, 1.0);
            widgets::slider(ui, &t.tr("fx-blue"), &mut c.blue, 0.0..=100.0, 1.0);
        });
    });
    let j = &mut p.jpeg;
    section(ui, t.tr("fx-jpeg"), j.enabled, |ui| {
        grid(ui, "jpeg", |ui| {
            widgets::check(ui, &t.tr("adj-enabled"), &mut j.enabled);
            widgets::slider(
                ui,
                &t.tr("jpeg-block-shift"),
                &mut j.block_shift,
                0.0..=20.0,
                0.1,
            );
            widgets::slider(
                ui,
                &t.tr("jpeg-block-scramble"),
                &mut j.block_scramble,
                0.0..=20.0,
                0.1,
            );
            widgets::slider(
                ui,
                &t.tr("jpeg-channel-swap"),
                &mut j.channel_swap,
                0.0..=100.0,
                1.0,
            );
            widgets::slider(
                ui,
                &t.tr("jpeg-interlace"),
                &mut j.interlace,
                0.0..=100.0,
                1.0,
            );
            widgets::slider(
                ui,
                &t.tr("jpeg-scanline"),
                &mut j.scanline_offset,
                0.0..=100.0,
                1.0,
            );
            widgets::slider(ui, &t.tr("jpeg-quality"), &mut j.quality, 1.0..=100.0, 1.0);
        });
    });
    let g = &mut p.glow;
    section(ui, t.tr("fx-glow"), g.enabled, |ui| {
        grid(ui, "glow", |ui| {
            widgets::check(ui, &t.tr("adj-enabled"), &mut g.enabled);
            widgets::slider(
                ui,
                &t.tr("glow-threshold"),
                &mut g.threshold,
                0.0..=100.0,
                1.0,
            );
            widgets::slider(
                ui,
                &t.tr("glow-smoothing"),
                &mut g.threshold_smoothing,
                0.0..=100.0,
                1.0,
            );
            widgets::slider(ui, &t.tr("glow-radius"), &mut g.radius, 1.0..=200.0, 1.0);
            widgets::check(ui, &t.tr("glow-compensation"), &mut g.radius_compensation);
            widgets::slider(
                ui,
                &t.tr("glow-intensity"),
                &mut g.intensity,
                0.0..=1000.0,
                1.0,
            );
            widgets::slider(ui, &t.tr("glow-aspect"), &mut g.aspect, 25.0..=400.0, 1.0);
            widgets::slider(
                ui,
                &t.tr("glow-direction"),
                &mut g.direction,
                0.0..=360.0,
                1.0,
            );
            widgets::slider(ui, &t.tr("glow-falloff"), &mut g.falloff, 10.0..=50.0, 0.5);
            widgets::slider(ui, &t.tr("glow-epsilon"), &mut g.epsilon, 0.0..=100.0, 1.0);
            widgets::slider(
                ui,
                &t.tr("glow-distance"),
                &mut g.distance_scale,
                1.0..=500.0,
                1.0,
            );
        });
    });
}
