//! Панель «Ефекти»: пошук, категорії; клік — застосувати до вибраного шару-ефекту,
//! Ctrl+клік або «+» — новий шар.
use super::widgets::{CATEGORIES, category_key};
use crate::{Shell, theme};
use eframe::egui::{self, RichText};
use gc_core::LayerKind;

pub fn show(ui: &mut egui::Ui, s: &mut Shell) {
    let hint = s.tr("effects-search");
    ui.add(
        egui::TextEdit::singleline(&mut s.effects_filter)
            .hint_text(hint)
            .desired_width(f32::INFINITY),
    );
    ui.label(
        RichText::new(s.tr("effects-hint"))
            .small()
            .color(theme::TEXT_DIM),
    );
    ui.separator();
    let has_doc = s.tab().is_some();
    // Алгоритм вибраного шару-ефекту (підсвічується в списку).
    let current = s.tab().and_then(|t| {
        let l = t.doc.find(t.selected?)?;
        match &l.kind {
            LayerKind::Effect(e) => Some(e.algo_id.clone()),
            _ => None,
        }
    });
    let filter = s.effects_filter.to_lowercase();
    let add_tip = s.tr("effects-add");
    let mut apply: Option<(&'static str, bool)> = None;
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.add_enabled_ui(has_doc, |ui| {
                for cat in CATEGORIES {
                    let items: Vec<_> = gc_algos::all()
                        .iter()
                        .map(|e| e.meta())
                        .filter(|m| m.category == cat)
                        .filter(|m| filter.is_empty() || m.name.to_lowercase().contains(&filter))
                        .collect();
                    if items.is_empty() {
                        continue;
                    }
                    let header = format!("{} ({})", s.tr(category_key(cat)), items.len());
                    egui::CollapsingHeader::new(header)
                        .id_salt(("cat", cat as u8))
                        .default_open(cat == gc_algos::Category::ErrorDiffusion)
                        .open((!filter.is_empty()).then_some(true))
                        .show(ui, |ui| {
                            for m in items {
                                ui.horizontal(|ui| {
                                    let on = current.as_deref() == Some(m.id);
                                    let w = ui.available_width() - 26.0;
                                    let r = ui
                                        .add_sized(
                                            [w, 18.0],
                                            egui::Button::new(m.name)
                                                .right_text("")
                                                .selected(on)
                                                .frame(false),
                                        )
                                        .on_hover_text(m.description);
                                    if r.clicked() {
                                        let new_layer = ui.input(|i| i.modifiers.command);
                                        apply = Some((m.id, new_layer));
                                    }
                                    if ui.small_button("+").on_hover_text(&add_tip).clicked() {
                                        apply = Some((m.id, true));
                                    }
                                });
                            }
                        });
                }
            });
        });
    if let Some((id, new_layer)) = apply {
        let replace = !new_layer && current.is_some();
        s.with_tab(|t| {
            if replace {
                t.replace_algorithm(id);
            } else {
                t.add_effect(id);
            }
        });
    }
}
