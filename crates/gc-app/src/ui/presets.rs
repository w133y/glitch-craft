//! Панель «Пресети»: вбудовані стилі з мініатюрами на поточному зображенні;
//! клік — примірити, «Застосувати» / подвійний клік — додати стиль групою шарів
//! (з виділенням — лише в області). Збереження / завантаження.
use super::effects::{TILE_SIZE, paint_thumb, tile};
use crate::presets::BUILTIN;
use crate::{Shell, theme};
use eframe::egui::{self, RichText, Sense, vec2};
use gc_core::preset::{Preset, PresetKind};

const BIG: egui::Vec2 = vec2(280.0, 190.0);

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
    ui.separator();
    if !has_doc {
        ui.label(RichText::new(s.tr("effects-no-doc")).color(theme::TEXT_DIM));
        return;
    }
    let trying = s.try_on.as_ref().map(|t| t.key.clone());
    let mut action = None;
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                for (i, p) in BUILTIN.iter().enumerate() {
                    let name = s.tr(&format!("preset-{}", p.key));
                    let tex = thumb(ui, s, p.key, p.layers, TILE_SIZE);
                    let on = trying.as_deref() == Some(&preset_key(p.key));
                    let r = tile(ui, tex.as_ref(), &name, on);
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

fn preset_key(key: &str) -> String {
    format!("preset/{key}")
}
