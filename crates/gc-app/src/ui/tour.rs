//! The first-run tour: five cards, each highlighting its part of the window.
//! A completed tour is marked by a `tour-done` file in the settings folder; to run it
//! again — "Help → Interface tour".
use crate::{Shell, theme};
use eframe::egui::{self, RichText};

pub const STEPS: usize = 5;

/// What the step highlights (an index into `Shell::tour_rects`).
pub const CANVAS: usize = 0;
pub const LIBRARY: usize = 1;
pub const INSPECTOR: usize = 2;
pub const TOOLS: usize = 3;
pub const MENU: usize = 4;

/// Remember where the step target is on screen (panels call this while drawing).
pub fn mark(s: &mut Shell, target: usize, rect: egui::Rect) {
    if s.tour.is_some() {
        s.tour_rects[target] = Some(rect);
    }
}

/// Start the tour from the first step.
pub fn start(s: &mut Shell) {
    s.tour = Some(0);
    s.tour_rects = [None; STEPS];
}

/// Close the tour and remember that it was shown.
pub fn finish(s: &mut Shell) {
    s.tour = None;
    if let Some(f) = &s.tour_file {
        if let Some(d) = f.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(f, "done");
    }
}

fn go(s: &mut Shell, step: usize) {
    s.tour = Some(step);
    if step == INSPECTOR {
        s.focus_panel = Some(super::Panel::Inspector);
    }
}

pub fn window(ctx: &egui::Context, s: &mut Shell) {
    let Some(step) = s.tour else { return };
    let step = step.min(STEPS - 1);
    let screen = ctx.content_rect();
    let target = s.tour_rects[step].filter(|r| r.is_positive());
    if let Some(r) = target {
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("tour-highlight"),
        ));
        let t = ctx.input(|i| i.time) as f32;
        let a = 0.55 + 0.45 * (t * 3.0).sin();
        painter.rect_stroke(
            r.shrink(1.5),
            4.0,
            egui::Stroke::new(2.5, theme::ACCENT.gamma_multiply(a)),
            egui::StrokeKind::Inside,
        );
        ctx.request_repaint_after(std::time::Duration::from_millis(40));
    }
    // The card next to the target: on the right if there is room, otherwise on the left;
    // for large targets (the canvas, the menu) — inside or under it.
    let (w, h) = (320.0, 170.0);
    let pos = match target {
        Some(r) if r.width() > screen.width() * 0.5 && r.height() < 60.0 => {
            egui::pos2(r.left() + 80.0, r.bottom() + 12.0)
        }
        Some(r) if r.width() > screen.width() * 0.4 => {
            egui::pos2(r.center().x - w * 0.5, r.bottom() - h - 40.0)
        }
        Some(r) if r.right() + w + 16.0 < screen.right() => {
            egui::pos2(r.right() + 12.0, r.top() + 24.0)
        }
        Some(r) => egui::pos2(r.left() - w - 12.0, r.top() + 24.0),
        None => screen.center() - egui::vec2(w, h) * 0.5,
    };
    let pos = egui::pos2(
        pos.x
            .clamp(screen.left() + 8.0, (screen.right() - w - 8.0).max(8.0)),
        pos.y
            .clamp(screen.top() + 8.0, (screen.bottom() - h - 8.0).max(8.0)),
    );
    let n = step + 1;
    let title = s.tr(&format!("tour-{n}-title"));
    let body = s.tr(&format!("tour-{n}-body"));
    let counter = s.tr1("tour-step", "n", n);
    let mut next = None;
    let mut done = false;
    egui::Area::new(egui::Id::unique("tour-card"))
        .order(egui::Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style())
                .stroke(egui::Stroke::new(1.5, theme::ACCENT))
                .inner_margin(12)
                .show(ui, |ui| {
                    ui.set_width(w - 24.0);
                    ui.label(RichText::new(counter).small().color(theme::TEXT_DIM));
                    ui.label(RichText::new(title).size(16.0).strong());
                    ui.add_space(4.0);
                    ui.label(body);
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button(s.tr("tour-skip")).clicked() {
                            done = true;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let last = n == STEPS;
                            let label = s.tr(if last { "tour-done" } else { "tour-next" });
                            if ui
                                .add(egui::Button::new(RichText::new(label).strong()))
                                .clicked()
                            {
                                if last {
                                    done = true;
                                } else {
                                    next = Some(step + 1);
                                }
                            }
                            if step > 0 && ui.button(s.tr("tour-back")).clicked() {
                                next = Some(step - 1);
                            }
                        });
                    });
                });
        });
    if done {
        finish(s);
    } else if let Some(k) = next {
        go(s, k);
    }
}
