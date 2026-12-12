//! "Help ⏵ Connect AI…": the access switch, the bridge state, ready config snippets.
use crate::Shell;
use crate::ai::live::{code_command, desktop_config, server_path};
use crate::theme;
use egui::RichText;

fn snippet(ui: &mut egui::Ui, s: &Shell, title: &str, text: &str) {
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).strong());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button(s.tr("ai-copy")).clicked() {
                ui.ctx().copy_text(text.to_string());
            }
        });
    });
    egui::Frame::new()
        .fill(theme::CANVAS)
        .corner_radius(4.0)
        .inner_margin(8.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::ScrollArea::horizontal()
                .id_salt(title)
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(RichText::new(text).monospace().size(12.0))
                            .wrap_mode(egui::TextWrapMode::Extend),
                    );
                });
        });
}

pub fn window(ctx: &egui::Context, s: &mut Shell) {
    if !s.ai.dialog {
        return;
    }
    let mut open = true;
    let mut enabled = s.ai.enabled;
    let server = server_path();
    egui::Window::new(s.tr("ai-title"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_width(520.0)
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center())
        .show(ctx, |ui| {
            ui.set_width(520.0);
            ui.label(s.tr("ai-intro"));
            ui.add_space(8.0);
            ui.checkbox(&mut enabled, s.tr("ai-allow"))
                .on_hover_text(s.tr("ai-allow-tip"));
            let (text, color) = match (&s.ai.bridge, &s.ai.error) {
                (_, Some(e)) => (s.tr1("ai-state-error", "err", e.clone()), theme::WARN),
                (Some(b), _) if b.clients() > 0 => {
                    (s.tr1("ai-state-connected", "n", b.clients()), theme::ACCENT)
                }
                (Some(b), _) => (
                    s.tr1("ai-state-listening", "port", b.port.to_string()),
                    theme::TEXT,
                ),
                (None, _) => (s.tr("ai-state-off"), theme::TEXT_DIM),
            };
            ui.colored_label(color, text);
            snippet(ui, s, &s.tr("ai-desktop"), &desktop_config(&server));
            ui.label(RichText::new(s.tr("ai-desktop-hint")).color(theme::TEXT_DIM));
            snippet(ui, s, &s.tr("ai-code"), &code_command(&server));
            ui.add_space(8.0);
            ui.label(RichText::new(s.tr("ai-headless")).color(theme::TEXT_DIM));
            if !server.is_file() {
                ui.colored_label(theme::WARN, s.tr("ai-no-server"));
            }
        });
    if enabled != s.ai.enabled {
        let repaint = s.repaint.clone();
        s.ai.set_enabled(enabled, repaint);
    }
    s.ai.dialog = open;
}

/// An indicator in the status bar while an AI client is connected.
pub fn indicator(ui: &mut egui::Ui, s: &mut Shell) {
    if s.ai.clients() == 0 {
        return;
    }
    ui.separator();
    let r = ui
        .add(egui::Button::new(RichText::new(s.tr("ai-badge")).color(theme::ACCENT)).frame(false))
        .on_hover_text(s.tr("ai-badge-tip"));
    if r.clicked() {
        s.ai.dialog = true;
    }
}
