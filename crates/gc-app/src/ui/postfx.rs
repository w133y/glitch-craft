//! Панель «Постобробка»: картки ефектів після алгоритму (корекції, тонування, хроматика,
//! JPEG-збої, світіння) для вибраного шару-ефекту. Перемикач у заголовку картки.
use super::widgets::{self, grid};
use crate::i18n::I18n;
use crate::{Shell, theme};
use eframe::egui::{self, RichText};
use gc_core::{LayerKind, PostFx};

/// Скільки частин постобробки увімкнено.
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

pub fn show(ui: &mut egui::Ui, s: &mut Shell) {
    let selected = s.tab().and_then(|t| {
        let l = t.doc.find(t.selected?)?;
        match &l.kind {
            LayerKind::Effect(e) => Some((l.id, l.name.clone(), e.post.clone())),
            _ => None,
        }
    });
    let Some((id, name, mut post)) = selected else {
        ui.label(RichText::new(s.tr("post-no-effect")).color(theme::TEXT_DIM));
        return;
    };
    ui.label(RichText::new(s.tr1("post-for", "name", name)).strong());
    ui.label(
        RichText::new(s.tr("post-hint"))
            .small()
            .color(theme::TEXT_DIM),
    );
    ui.add_space(4.0);
    cards(ui, &s.i18n, &mut post);
    let changed = s
        .tab()
        .and_then(|t| t.doc.find(id))
        .is_some_and(|l| matches!(&l.kind, LayerKind::Effect(e) if e.post != post));
    if changed {
        s.with_tab(|t| {
            t.begin_edit(id);
            if let Some(LayerKind::Effect(e)) = t.doc.find_mut(id).map(|l| &mut l.kind) {
                e.post = post;
            }
        });
    }
}

/// Картка: перемикач і назва, опис; параметри — лише коли увімкнено.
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

pub fn cards(ui: &mut egui::Ui, t: &I18n, p: &mut PostFx) {
    let d = PostFx::default();
    // Повзунки корекції беруть увесь `Adjustments`, тому перемикач — через копію.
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
            widgets::slider_d(
                ui,
                &t.tr("fx-opacity"),
                &mut tint.opacity,
                0.0..=100.0,
                1.0,
                d.tint.opacity,
            );
        });
    });
    let c = &mut p.chromatic;
    card(ui, t, "fx-chromatic", &mut c.enabled, |ui| {
        grid(ui, "chromatic", |ui| {
            widgets::slider_d(
                ui,
                &t.tr("fx-max-displace"),
                &mut c.max_displace,
                0.0..=20.0,
                0.1,
                d.chromatic.max_displace,
            );
            widgets::slider_d(
                ui,
                &t.tr("fx-red"),
                &mut c.red,
                0.0..=100.0,
                1.0,
                d.chromatic.red,
            );
            widgets::slider_d(
                ui,
                &t.tr("fx-green"),
                &mut c.green,
                0.0..=100.0,
                1.0,
                d.chromatic.green,
            );
            widgets::slider_d(
                ui,
                &t.tr("fx-blue"),
                &mut c.blue,
                0.0..=100.0,
                1.0,
                d.chromatic.blue,
            );
        });
    });
    let j = &mut p.jpeg;
    card(ui, t, "fx-jpeg", &mut j.enabled, |ui| {
        grid(ui, "jpeg", |ui| {
            let dj = &d.jpeg;
            let rows: [(&str, &mut f32, std::ops::RangeInclusive<f32>, f64, f32); 6] = [
                (
                    "jpeg-block-shift",
                    &mut j.block_shift,
                    0.0..=20.0,
                    0.1,
                    dj.block_shift,
                ),
                (
                    "jpeg-block-scramble",
                    &mut j.block_scramble,
                    0.0..=20.0,
                    0.1,
                    dj.block_scramble,
                ),
                (
                    "jpeg-channel-swap",
                    &mut j.channel_swap,
                    0.0..=100.0,
                    1.0,
                    dj.channel_swap,
                ),
                (
                    "jpeg-interlace",
                    &mut j.interlace,
                    0.0..=100.0,
                    1.0,
                    dj.interlace,
                ),
                (
                    "jpeg-scanline",
                    &mut j.scanline_offset,
                    0.0..=100.0,
                    1.0,
                    dj.scanline_offset,
                ),
                ("jpeg-quality", &mut j.quality, 1.0..=100.0, 1.0, dj.quality),
            ];
            for (k, v, r, st, def) in rows {
                widgets::slider_d(ui, &t.tr(k), v, r, st, def);
            }
        });
    });
    let g = &mut p.glow;
    card(ui, t, "fx-glow", &mut g.enabled, |ui| {
        grid(ui, "glow", |ui| {
            widgets::slider_d(
                ui,
                &t.tr("glow-threshold"),
                &mut g.threshold,
                0.0..=100.0,
                1.0,
                d.glow.threshold,
            );
            widgets::slider_d(
                ui,
                &t.tr("glow-smoothing"),
                &mut g.threshold_smoothing,
                0.0..=100.0,
                1.0,
                d.glow.threshold_smoothing,
            );
            widgets::slider_d(
                ui,
                &t.tr("glow-radius"),
                &mut g.radius,
                1.0..=200.0,
                1.0,
                d.glow.radius,
            );
            widgets::check(ui, &t.tr("glow-compensation"), &mut g.radius_compensation);
            widgets::slider_d(
                ui,
                &t.tr("glow-intensity"),
                &mut g.intensity,
                0.0..=1000.0,
                1.0,
                d.glow.intensity,
            );
            widgets::slider_d(
                ui,
                &t.tr("glow-aspect"),
                &mut g.aspect,
                25.0..=400.0,
                1.0,
                d.glow.aspect,
            );
            widgets::slider_d(
                ui,
                &t.tr("glow-direction"),
                &mut g.direction,
                0.0..=360.0,
                1.0,
                d.glow.direction,
            );
            widgets::slider_d(
                ui,
                &t.tr("glow-falloff"),
                &mut g.falloff,
                10.0..=50.0,
                0.5,
                d.glow.falloff,
            );
            widgets::slider_d(
                ui,
                &t.tr("glow-epsilon"),
                &mut g.epsilon,
                0.0..=100.0,
                1.0,
                d.glow.epsilon,
            );
            widgets::slider_d(
                ui,
                &t.tr("glow-distance"),
                &mut g.distance_scale,
                1.0..=500.0,
                1.0,
                d.glow.distance_scale,
            );
        });
    });
}
