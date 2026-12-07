//! Панель «Шари»: накладання й непрозорість вибраного, список (верхній — зверху), кнопки дій.
use super::widgets;
use crate::i18n::I18n;
use crate::state::DocTab;
use crate::{Shell, theme};
use eframe::egui::{self, RichText};
use gc_core::{BlendMode, Layer, LayerId, LayerKind};

struct Row {
    depth: usize,
    id: LayerId,
    name: String,
    icon: &'static str,
    visible: bool,
    masked: bool,
    /// Непрозорість / режим, якщо не за замовчуванням.
    extra: String,
}

fn rows(layers: &[Layer], depth: usize, t: &I18n, out: &mut Vec<Row>) {
    for l in layers.iter().rev() {
        let icon = match l.kind {
            LayerKind::Effect(_) => "✨",
            LayerKind::Adjustment(_) => "◑",
            LayerKind::Image(_) => "🖼",
            LayerKind::Group { .. } => "📁",
        };
        out.push(Row {
            depth,
            id: l.id,
            name: l.name.clone(),
            icon,
            visible: l.visible,
            masked: l.mask.is_some(),
            extra: [
                (l.blend != BlendMode::Normal).then(|| t.tr(&widgets::blend_key(l.blend))),
                (l.opacity < 1.0).then(|| format!("{:.0}%", l.opacity * 100.0)),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · "),
        });
        if let Some(c) = l.children() {
            rows(c, depth + 1, t, out);
        }
    }
}

fn selected_props(ui: &mut egui::Ui, s: &mut Shell) {
    let Some(t) = s.tab() else { return };
    let Some(l) = t.selected.and_then(|id| t.doc.find(id)) else {
        return;
    };
    let id = l.id;
    let (mut blend, mut opacity) = (l.blend, l.opacity * 100.0);
    widgets::grid(ui, "layer-props", |ui| {
        ui.label(s.tr("layers-blend"));
        widgets::blend_combo(ui, "layer-blend", &s.i18n, &mut blend);
        ui.end_row();
        widgets::slider(ui, &s.tr("layers-opacity"), &mut opacity, 0.0..=100.0, 1.0);
    });
    let opacity = opacity / 100.0;
    if blend != l.blend || opacity != l.opacity {
        s.with_tab(|t| {
            t.begin_edit(id);
            let l = t.doc.find_mut(id).expect("selected");
            l.blend = blend;
            l.opacity = opacity;
        });
    }
}

fn buttons(ui: &mut egui::Ui, s: &mut Shell) {
    let sel = s.tab().and_then(|t| t.selected).is_some();
    let has = s.tab().is_some();
    ui.horizontal(|ui| {
        let b = |ui: &mut egui::Ui, on: bool, icon: &str, tip: String| {
            ui.add_enabled(on, egui::Button::new(icon).min_size(egui::vec2(26.0, 22.0)))
                .on_hover_text(tip)
                .clicked()
        };
        if b(ui, has, "✨", s.tr("layer-new-effect")) {
            s.with_tab(|t| {
                t.add_effect("floyd-steinberg");
            });
        }
        if b(ui, has, "◑", s.tr("layer-new-adjust")) {
            let n = s.tr("layer-name-adjust");
            s.with_tab(|t| {
                t.add_adjustment(&n);
            });
        }
        if b(ui, sel, "📁", s.tr("layer-new-group")) {
            let n = s.tr("layer-name-group");
            s.with_tab(|t| t.group_targets(&n));
        }
        if b(ui, sel, "⎘", s.tr("layer-duplicate")) {
            let n = s.tr("layer-name-copy");
            s.with_tab(|t| t.duplicate_targets(&n));
        }
        if b(ui, sel, "⏶", s.tr("layer-up")) {
            s.with_tab(|t| t.move_selected(true));
        }
        if b(ui, sel, "⏷", s.tr("layer-down")) {
            s.with_tab(|t| t.move_selected(false));
        }
        if b(ui, sel, "🗑", s.tr("layer-delete")) {
            s.with_tab(DocTab::delete_targets);
        }
        ui.separator();
        let has_sel = s.tab().is_some_and(|t| t.selection.is_some());
        let has_mask = s
            .tab()
            .and_then(|t| t.doc.find(t.selected?))
            .is_some_and(|l| l.mask.is_some());
        ui.add_enabled_ui(sel, |ui| {
            ui.menu_button("🎭", |ui| {
                if ui
                    .add_enabled(has_sel, egui::Button::new(s.tr("mask-from-selection")))
                    .clicked()
                {
                    s.with_tab(|t| t.mask_from_selection());
                }
                if ui
                    .add_enabled(has_mask, egui::Button::new(s.tr("mask-invert")))
                    .clicked()
                {
                    s.with_tab(|t| t.invert_mask());
                }
                if ui
                    .add_enabled(has_mask, egui::Button::new(s.tr("mask-delete")))
                    .clicked()
                {
                    s.with_tab(|t| t.remove_mask());
                }
                ui.separator();
                ui.label(
                    RichText::new(s.tr("mask-hint"))
                        .small()
                        .color(theme::TEXT_DIM),
                );
            })
            .response
            .on_hover_text(s.tr("mask-menu"));
        });
    });
}

pub fn show(ui: &mut egui::Ui, s: &mut Shell) {
    let Some(t) = s.tab() else {
        return;
    };
    let mut list = Vec::new();
    rows(&t.doc.layers, 0, &s.i18n, &mut list);
    let selected = t.selected;
    let errors = s
        .renders
        .get(&t.uid)
        .map(|r| r.errors.clone())
        .unwrap_or_default();
    selected_props(ui, s);
    ui.separator();
    egui::Panel::bottom(ui.scope_id().with("layer-buttons"))
        .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(0, 4)))
        .show(ui, |ui| buttons(ui, s));
    let mut select = None;
    let mut toggle = None;
    let eye_tip = s.tr("layers-visible");
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if list.is_empty() {
                ui.label(RichText::new(s.tr("layers-empty")).color(theme::TEXT_DIM));
            }
            for r in &list {
                ui.horizontal(|ui| {
                    let eye = if r.visible { "👁" } else { " " };
                    if ui
                        .add(egui::Button::new(eye).min_size(egui::vec2(22.0, 22.0)))
                        .on_hover_text(&eye_tip)
                        .clicked()
                    {
                        toggle = Some(r.id);
                    }
                    ui.add_space(r.depth as f32 * 14.0);
                    let mask = if r.masked { "  🎭" } else { "" };
                    let mut text = RichText::new(format!("{}  {}{mask}", r.icon, r.name));
                    if !r.visible {
                        text = text.color(theme::TEXT_DIM);
                    }
                    let w = ui.available_width();
                    let resp = ui.add_sized(
                        [w, 22.0],
                        egui::Button::new(text)
                            .right_text(RichText::new(&r.extra).color(theme::TEXT_DIM).small())
                            .selected(selected == Some(r.id)),
                    );
                    if resp.clicked() {
                        select = Some(r.id);
                    }
                    if let Some((_, e)) = errors.iter().find(|(id, _)| *id == r.id) {
                        resp.on_hover_text(
                            RichText::new(s.tr1("layers-error", "err", e.clone()))
                                .color(theme::WARN),
                        );
                    }
                });
            }
            ui.add_enabled(
                false,
                egui::Button::new(format!("🖼  {}", s.tr("layer-source")))
                    .min_size(egui::vec2(ui.available_width(), 22.0)),
            );
        });
    if let Some(id) = select {
        s.with_tab(|t| t.select_only(id));
    }
    if let Some(id) = toggle {
        s.with_tab(|t| {
            let v = t.doc.find(id).is_some_and(|l| l.visible);
            t.set_visible(id, !v);
        });
    }
}
