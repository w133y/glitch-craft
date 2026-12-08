//! Панель «Пресети»: вбудовані стилі з мініатюрами на поточному зображенні;
//! клік — примірити, «Застосувати» / подвійний клік — додати стиль групою шарів
//! (з виділенням — лише в області). Збереження / завантаження.
use super::effects::{TILE_SIZE, paint_thumb, tile_sized};
use crate::presets::{BUILTIN, BuiltinPreset, PresetCat};
use crate::{Shell, theme};
use eframe::egui::{self, RichText, Sense, vec2};
use gc_core::preset::{Preset, PresetKind};

const BIG: egui::Vec2 = vec2(280.0, 190.0);
/// Плитки пресетів більші за плитки ефектів: стиль видно краще.
const TILE: egui::Vec2 = vec2(TILE_SIZE.x * 1.3, TILE_SIZE.y * 1.3);

fn px(ui: &egui::Ui, size: egui::Vec2) -> [u32; 2] {
    let ppp = ui.ctx().pixels_per_point();
    [(size.x * ppp) as u32, (size.y * ppp) as u32]
}

fn thumb(
    ui: &egui::Ui,
    s: &mut Shell,
    key: &str,
    layers: fn() -> Vec<gc_core::Layer>,
    size: egui::Vec2,
) -> Option<egui::TextureHandle> {
    let px = px(ui, size);
    let uid = s.tab()?.uid;
    s.thumb(
        &format!("preset/{uid}/{key}/{}x{}", px[0], px[1]),
        px,
        layers,
    )
}

fn save_preset(s: &mut Shell) {
    let Some(t) = s.tab() else { return };
    let json = Preset::from_layers(PresetKind::Stack, &t.doc.layers).to_json();
    let Some(path) = rfd::FileDialog::new()
        .add_filter(s.tr("dlg-preset"), &["gcpreset"])
        .set_file_name("preset.gcpreset")
        .save_file()
    else {
        return;
    };
    match std::fs::write(&path, json) {
        Ok(()) => {
            let m = s.tr1("msg-saved", "file", path.display().to_string());
            s.notify(m, false);
        }
        Err(e) => {
            let m = s.i18n.tr_args(
                "msg-save-failed",
                &[
                    ("file", path.display().to_string().into()),
                    ("err", e.to_string().into()),
                ],
            );
            s.notify(m, true);
        }
    }
}

fn load_preset(s: &mut Shell) {
    let Some(path) = rfd::FileDialog::new()
        .add_filter(s.tr("dlg-preset"), &["gcpreset", "json"])
        .pick_file()
    else {
        return;
    };
    let name = path
        .file_stem()
        .map_or_else(String::new, |n| n.to_string_lossy().to_string());
    let loaded = std::fs::read_to_string(&path)
        .map_err(|e| e.to_string())
        .and_then(|txt| Preset::from_json(&txt).map_err(|e| e.to_string()));
    match loaded {
        Ok((p, mut warnings)) => {
            let mut layers = p.layers;
            warnings.extend(gc_algos::sanitize_layers(&mut layers));
            s.with_tab(|t| {
                t.add_group(&name, layers);
            });
            if !warnings.is_empty() {
                let m = s.tr1("msg-warnings", "n", warnings.len());
                s.notify(format!("{m}: {}", warnings.join("; ")), true);
            }
        }
        Err(e) => {
            let m = s.i18n.tr_args(
                "msg-open-failed",
                &[("file", name.into()), ("err", e.into())],
            );
            s.notify(m, true);
        }
    }
}

pub fn show(ui: &mut egui::Ui, s: &mut Shell) {
    let has_doc = s.tab().is_some();
    let has_selection = s.tab().is_some_and(|t| t.selection.is_some());
    let hint = if has_selection {
        s.tr("presets-hint-selection")
    } else {
        s.tr("presets-hint")
    };
    ui.label(RichText::new(&hint).small().color(if has_selection {
        theme::ACCENT
    } else {
        theme::TEXT_DIM
    }));
    ui.horizontal(|ui| {
        ui.add_enabled_ui(has_doc, |ui| {
            if ui.button(s.tr("presets-save")).clicked() {
                save_preset(s);
            }
            if ui.button(s.tr("presets-load")).clicked() {
                load_preset(s);
            }
        });
    });
    if ui
        .add_enabled(
            has_doc,
            egui::Button::new(RichText::new(format!("🎲 {}", s.tr("preset-random"))).strong())
                .min_size(vec2(ui.available_width(), 26.0)),
        )
        .on_hover_text(s.tr("preset-random-tip"))
        .clicked()
    {
        let seed = crate::random::fresh_seed();
        let name = s.tr("preset-random");
        let addition = crate::state::Addition::Group {
            name: name.clone(),
            layers: crate::random::random_style(seed),
        };
        s.set_try_on(&format!("random/{seed}"), name, addition);
    }
    if has_doc {
        applied_card(ui, s);
    }
    ui.separator();
    if !has_doc {
        ui.label(RichText::new(s.tr("effects-no-doc")).color(theme::TEXT_DIM));
        return;
    }
    filters(ui, s);
    let query = s.presets_filter.to_lowercase();
    let only = s.presets_cat;
    let matches = |s: &Shell, p: &BuiltinPreset| {
        only.is_none_or(|c| c == p.cat)
            && (query.is_empty()
                || s.tr(&format!("preset-{}", p.key))
                    .to_lowercase()
                    .contains(&query)
                || s.tr(&format!("pdesc-{}", p.key))
                    .to_lowercase()
                    .contains(&query))
    };
    let trying = s.try_on.as_ref().map(|t| t.key.clone());
    let mut action = None;
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let mut any = false;
            for cat in PresetCat::ALL {
                let items: Vec<usize> = (0..BUILTIN.len())
                    .filter(|&i| BUILTIN[i].cat == cat && matches(s, &BUILTIN[i]))
                    .collect();
                if items.is_empty() {
                    continue;
                }
                any = true;
                let header = format!("{} ({})", s.tr(cat.key()), items.len());
                egui::CollapsingHeader::new(RichText::new(header).strong())
                    .id_salt(("pcat", cat as u8))
                    .default_open(true)
                    .open((!query.is_empty() || only.is_some()).then_some(true))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                            for i in items {
                                let p = &BUILTIN[i];
                                let name = s.tr(&format!("preset-{}", p.key));
                                let tex = thumb(ui, s, p.key, p.layers, TILE);
                                let on = trying.as_deref() == Some(&preset_key(p.key));
                                let r = tile_sized(ui, tex.as_ref(), &name, on, TILE);
                                if r.clicked() || r.double_clicked() {
                                    action = Some((i, r.double_clicked()));
                                }
                                r.on_hover_ui(|ui| {
                                    let big = thumb(ui, s, p.key, p.layers, BIG);
                                    let (rect, _) = ui.allocate_exact_size(BIG, Sense::hover());
                                    paint_thumb(ui, rect, big.as_ref());
                                    ui.label(RichText::new(&name).strong());
                                    ui.set_max_width(BIG.x);
                                    ui.label(s.tr(&format!("pdesc-{}", p.key)));
                                });
                            }
                        });
                    });
            }
            if !any {
                ui.label(RichText::new(s.tr("presets-none-found")).color(theme::TEXT_DIM));
            }
        });
    if let Some((i, now)) = action {
        let p = &BUILTIN[i];
        let name = s.tr(&format!("preset-{}", p.key));
        let addition = crate::state::Addition::Group {
            name: name.clone(),
            layers: (p.layers)(),
        };
        s.set_try_on(&preset_key(p.key), name, addition);
        if now {
            s.apply_try_on();
        }
    }
}

/// Пошук і чіпи категорій.
fn filters(ui: &mut egui::Ui, s: &mut Shell) {
    let hint = s.tr("presets-search");
    ui.add(
        egui::TextEdit::singleline(&mut s.presets_filter)
            .hint_text(hint)
            .desired_width(f32::INFINITY),
    );
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
        if ui
            .selectable_label(s.presets_cat.is_none(), s.tr("pcat-all"))
            .clicked()
        {
            s.presets_cat = None;
        }
        for c in PresetCat::ALL {
            let on = s.presets_cat == Some(c);
            if ui.selectable_label(on, s.tr(c.key())).clicked() {
                s.presets_cat = if on { None } else { Some(c) };
            }
        }
    });
    ui.add_space(2.0);
}

/// Вибрана група (зазвичай щойно застосований стиль): сила й варіація просто тут.
fn applied_card(ui: &mut egui::Ui, s: &mut Shell) {
    let Some((id, name, opacity)) = s.tab().and_then(|t| {
        let id = t.selected?;
        let l = t.doc.find(id)?;
        matches!(l.kind, gc_core::LayerKind::Group { .. }).then(|| (id, l.name.clone(), l.opacity))
    }) else {
        return;
    };
    if s.tab().is_some_and(|t| t.is_locked(id)) {
        return;
    }
    let title = s.tr1("presets-applied", "name", name);
    let strength = s.tr("props-strength");
    let vary = s.tr("props-vary");
    let vary_tip = s.tr("props-vary-tip");
    let hint = s.tr("presets-applied-hint");
    let mut new_opacity = None;
    let mut do_vary = false;
    egui::Frame::group(ui.style())
        .fill(theme::CANVAS)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(title).strong().color(theme::ACCENT));
            ui.horizontal(|ui| {
                let before = (opacity * 100.0).round();
                let mut pct = before;
                super::widgets::slider(ui, &strength, &mut pct, 0.0..=100.0, 1.0);
                if pct != before {
                    new_opacity = Some(pct / 100.0);
                }
            });
            ui.horizontal(|ui| {
                do_vary = ui.button(vary).on_hover_text(vary_tip).clicked();
                ui.label(RichText::new(hint).small().color(theme::TEXT_DIM));
            });
        });
    if let Some(o) = new_opacity {
        s.with_tab(|t| {
            t.begin_edit(id);
            if let Some(l) = t.doc.find_mut(id) {
                l.opacity = o;
            }
        });
    }
    if do_vary {
        s.with_tab(|t| {
            t.randomize_selected(crate::random::fresh_seed());
        });
    }
}

fn preset_key(key: &str) -> String {
    format!("preset/{key}")
}
