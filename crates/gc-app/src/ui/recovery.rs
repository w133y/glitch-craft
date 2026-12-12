//! "Recover unsaved projects": the autosaved documents (closed without saving, or left by a
//! crash), each with a thumbnail, size, age, and Open / Delete.
use crate::autosave::Entry;
use crate::{Shell, theme};
use eframe::egui::{self, RichText};

const THUMB: f32 = 72.0;

/// "5 min ago" and the like.
fn age(s: &Shell, saved: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let d = now.saturating_sub(saved);
    match d {
        0..60 => s.tr("rec-ago-now"),
        60..3600 => s.tr1("rec-ago-min", "n", d / 60),
        3600..86400 => s.tr1("rec-ago-hour", "n", d / 3600),
        _ => s.tr1("rec-ago-day", "n", d / 86400),
    }
}

fn thumb(ctx: &egui::Context, s: &mut Shell, e: &Entry) -> Option<egui::TextureHandle> {
    if let Some(t) = s.recovery_thumbs.get(&e.stem) {
        return t.clone();
    }
    let tex = s
        .autosave
        .thumb_file(e)
        .and_then(|f| image::open(f).ok())
        .map(|img| {
            let img = img.to_rgba8();
            ctx.load_texture(
                format!("recovery-{}", e.stem),
                crate::color_image(&img),
                egui::TextureOptions::LINEAR,
            )
        });
    s.recovery_thumbs.insert(e.stem.clone(), tex.clone());
    tex
}

pub fn window(ctx: &egui::Context, s: &mut Shell) {
    if !s.show_recovery {
        return;
    }
    let entries = s.autosave.recoverable(&s.tabs);
    let crashed = !s.autosave.crashed.is_empty();
    let mut open = true;
    let (mut opened, mut removed, mut clear, mut close) = (None, None, false, false);
    egui::Window::new(s.tr("rec-title"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            ui.set_width(460.0);
            let intro = if crashed { "rec-crash" } else { "rec-hint" };
            ui.label(RichText::new(s.tr(intro)).color(theme::TEXT_DIM));
            ui.add_space(6.0);
            if entries.is_empty() {
                ui.label(s.tr("rec-empty"));
            }
            egui::ScrollArea::vertical()
                .max_height(380.0)
                .show(ui, |ui| {
                    for e in &entries {
                        ui.horizontal(|ui| {
                            let (rect, _) = ui.allocate_exact_size(
                                egui::vec2(THUMB, THUMB),
                                egui::Sense::hover(),
                            );
                            ui.painter().rect_filled(rect, 3.0, theme::CANVAS);
                            if let Some(t) = thumb(ctx, s, e) {
                                let sz = t.resolution_vec2();
                                let k = (THUMB / sz.x.max(sz.y)).min(1.0);
                                let r = egui::Rect::from_center_size(rect.center(), sz * k);
                                ui.painter().image(
                                    t.id(),
                                    r,
                                    egui::Rect::from_min_max(
                                        egui::pos2(0.0, 0.0),
                                        egui::pos2(1.0, 1.0),
                                    ),
                                    egui::Color32::WHITE,
                                );
                            }
                            ui.vertical(|ui| {
                                ui.label(RichText::new(&e.meta.title).strong());
                                let info = s.i18n.tr_args(
                                    "rec-info",
                                    &[
                                        ("w", e.meta.width.into()),
                                        ("h", e.meta.height.into()),
                                        ("n", e.meta.layers.into()),
                                    ],
                                );
                                ui.label(
                                    RichText::new(format!("{info} · {}", age(s, e.meta.saved)))
                                        .color(theme::TEXT_DIM),
                                );
                                if let Some(p) = &e.meta.path {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(p.display().to_string())
                                                .small()
                                                .color(theme::TEXT_DIM),
                                        )
                                        .truncate(),
                                    );
                                }
                                ui.horizontal(|ui| {
                                    if ui.button(s.tr("rec-open")).clicked() {
                                        opened = Some(e.clone());
                                    }
                                    if ui.button(s.tr("rec-delete")).clicked() {
                                        removed = Some(e.clone());
                                    }
                                });
                            });
                        });
                        ui.separator();
                    }
                });
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        !entries.is_empty(),
                        egui::Button::new(s.tr("rec-delete-all")),
                    )
                    .clicked()
                {
                    clear = true;
                }
                close = ui.button(s.tr("rec-close")).clicked();
            });
        });
    if let Some(e) = opened {
        s.open_recovered(&e);
    }
    if let Some(e) = removed {
        s.autosave.remove(&e);
        s.recovery_thumbs.remove(&e.stem);
    }
    if clear {
        s.autosave.clear(&s.tabs);
        s.recovery_thumbs.clear();
    }
    if close || !open || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        s.show_recovery = false;
        // Offered once; the documents stay in the menu.
        s.autosave.crashed.clear();
    }
}
