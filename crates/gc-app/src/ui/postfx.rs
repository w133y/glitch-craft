//! The Inspector "Post-processing" section: effect cards after the algorithm (adjustments, toning,
//! chromatic, JPEG glitches, glow). The switch is in the card header.
use super::widgets::{self, grid};
use crate::i18n::I18n;
use crate::theme;
use eframe::egui::{self, RichText};
use gc_core::PostFx;

/// How many post-processing parts are on.
pub fn enabled_count(p: &PostFx) -> usize {
    [
        p.adjust.enabled,
        p.tint.enabled,
        p.chromatic.enabled,
        p.jpeg.enabled,
        p.glow.enabled,
    ]
    .iter()
    .filter(|e| **e)
    .count()
}

/// A card: the switch and name, the description; parameters — only when on.
fn card(
    ui: &mut egui::Ui,
    t: &I18n,
    key: &str,
    enabled: &mut bool,
    body: impl FnOnce(&mut egui::Ui),
) {
    let frame = egui::Frame::group(ui.style())
        .fill(if *enabled {
            theme::ACCENT.gamma_multiply(0.12)
        } else {
            egui::Color32::TRANSPARENT
        })
        .stroke(egui::Stroke::new(
            1.0,
            if *enabled {
                theme::ACCENT
            } else {
                theme::BORDER
            },
        ))
        .inner_margin(8);
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.checkbox(enabled, RichText::new(t.tr(key)).strong());
            widgets::info(ui, &t.tr(&format!("{key}-desc")));
        });
        if *enabled {
            ui.add_space(4.0);
            body(ui);
        }
    });
    ui.add_space(4.0);
}

/// A slider: label key, value, slider range, step, default, limits of a typed number.
type Row<'a> = (
    &'a str,
    &'a mut f32,
    std::ops::RangeInclusive<f32>,
    f64,
    f32,
    (f32, f32),
);

pub fn cards(ui: &mut egui::Ui, t: &I18n, p: &mut PostFx) {
    use gc_core::fx::reach;
    let d = PostFx::default();
    // The adjustment sliders take all of `Adjustments`, so the switch goes through a copy.
    let a = &mut p.adjust;
    let mut on = a.enabled;
    card(ui, t, "fx-adjust", &mut on, |ui| {
        widgets::adjustment_values(ui, "post-adj", t, a);
    });
    p.adjust.enabled = on;
    let tint = &mut p.tint;
    card(ui, t, "fx-tint", &mut tint.enabled, |ui| {
        grid(ui, "tint", |ui| {
            widgets::color(ui, &t.tr("fx-color"), &mut tint.color);
            ui.label(t.tr("fx-blend"));
            widgets::blend_combo(ui, "tint-blend", t, &mut tint.blend);
            ui.end_row();
            widgets::slider_to(
                ui,
                &t.tr("fx-opacity"),
                &mut tint.opacity,
                0.0..=100.0,
                1.0,
                d.tint.opacity,
                reach::PERCENT,
            );
        });
    });
    let c = &mut p.chromatic;
    card(ui, t, "fx-chromatic", &mut c.enabled, |ui| {
        grid(ui, "chromatic", |ui| {
            widgets::slider_to(
                ui,
                &t.tr("fx-max-displace"),
                &mut c.max_displace,
                0.0..=20.0,
                0.1,
                d.chromatic.max_displace,
                reach::SHIFT,
            );
            widgets::slider_to(
                ui,
                &t.tr("fx-red"),
                &mut c.red,
                0.0..=100.0,
                1.0,
                d.chromatic.red,
                reach::PERCENT,
            );
            widgets::slider_to(
                ui,
                &t.tr("fx-green"),
                &mut c.green,
                0.0..=100.0,
                1.0,
                d.chromatic.green,
                reach::PERCENT,
            );
            widgets::slider_to(
                ui,
                &t.tr("fx-blue"),
                &mut c.blue,
                0.0..=100.0,
                1.0,
                d.chromatic.blue,
                reach::PERCENT,
            );
        });
    });
    let j = &mut p.jpeg;
    card(ui, t, "fx-jpeg", &mut j.enabled, |ui| {
        grid(ui, "jpeg", |ui| {
            let dj = &d.jpeg;
            let rows: [Row; 6] = [
                (
                    "jpeg-block-shift",
                    &mut j.block_shift,
                    0.0..=20.0,
                    0.1,
                    dj.block_shift,
                    reach::SHIFT,
                ),
                (
                    "jpeg-block-scramble",
                    &mut j.block_scramble,
                    0.0..=20.0,
                    0.1,
                    dj.block_scramble,
                    reach::SHARE,
                ),
                (
                    "jpeg-channel-swap",
                    &mut j.channel_swap,
                    0.0..=100.0,
                    1.0,
                    dj.channel_swap,
                    reach::SHARE,
                ),
                (
                    "jpeg-interlace",
                    &mut j.interlace,
                    0.0..=100.0,
                    1.0,
                    dj.interlace,
                    reach::SHARE,
                ),
                (
                    "jpeg-scanline",
                    &mut j.scanline_offset,
                    0.0..=100.0,
                    1.0,
                    dj.scanline_offset,
                    reach::SHARE,
                ),
                (
                    "jpeg-quality",
                    &mut j.quality,
                    1.0..=100.0,
                    1.0,
                    dj.quality,
                    reach::QUALITY,
                ),
            ];
            for (k, v, r, st, def, lim) in rows {
                widgets::slider_to(ui, &t.tr(k), v, r, st, def, lim);
            }
        });
    });
    let g = &mut p.glow;
    card(ui, t, "fx-glow", &mut g.enabled, |ui| {
        grid(ui, "glow", |ui| {
            widgets::slider_to(
                ui,
                &t.tr("glow-threshold"),
                &mut g.threshold,
                0.0..=100.0,
                1.0,
                d.glow.threshold,
                reach::PERCENT,
            );
            widgets::slider_to(
                ui,
                &t.tr("glow-smoothing"),
                &mut g.threshold_smoothing,
                0.0..=100.0,
                1.0,
                d.glow.threshold_smoothing,
                reach::SOFT,
            );
            widgets::slider_to(
                ui,
                &t.tr("glow-radius"),
                &mut g.radius,
                1.0..=200.0,
                1.0,
                d.glow.radius,
                reach::GLOW_RADIUS,
            );
            widgets::check(ui, &t.tr("glow-compensation"), &mut g.radius_compensation);
            widgets::slider_to(
                ui,
                &t.tr("glow-intensity"),
                &mut g.intensity,
                0.0..=1000.0,
                1.0,
                d.glow.intensity,
                reach::GLOW_INTENSITY,
            );
            widgets::slider_to(
                ui,
                &t.tr("glow-aspect"),
                &mut g.aspect,
                25.0..=400.0,
                1.0,
                d.glow.aspect,
                reach::GLOW_ASPECT,
            );
            widgets::slider_to(
                ui,
                &t.tr("glow-direction"),
                &mut g.direction,
                0.0..=360.0,
                1.0,
                d.glow.direction,
                reach::ANGLE,
            );
            widgets::slider_to(
                ui,
                &t.tr("glow-falloff"),
                &mut g.falloff,
                10.0..=50.0,
                0.5,
                d.glow.falloff,
                reach::GLOW_FALLOFF,
            );
            widgets::slider_to(
                ui,
                &t.tr("glow-epsilon"),
                &mut g.epsilon,
                0.0..=100.0,
                1.0,
                d.glow.epsilon,
                reach::GLOW_EPSILON,
            );
            widgets::slider_to(
                ui,
                &t.tr("glow-distance"),
                &mut g.distance_scale,
                1.0..=500.0,
                1.0,
                d.glow.distance_scale,
                reach::GLOW_DISTANCE,
            );
        });
    });
}
