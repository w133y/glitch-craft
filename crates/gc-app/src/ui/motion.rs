//! The "Motion" section of an effect layer: pattern boiling and parameter oscillation in the animation.
use super::widgets;
use crate::i18n::I18n;
use crate::theme;
use eframe::egui::{self, RichText};
use gc_core::{Control, EffectInstance, Lfo, Wave};

/// Layer settings fields that can oscillate: (path, range, default "from" / "to").
const FIELDS: [(&str, f64, f64, f64, f64); 11] = [
    ("opacity", 0.0, 1.0, 1.0, 0.3),
    ("lum_threshold", -1.0, 1.0, -0.2, 0.2),
    ("pre.brightness", 0.0, 200.0, 100.0, 140.0),
    ("pre.contrast", 0.0, 300.0, 100.0, 160.0),
    ("pre.saturation", 0.0, 300.0, 100.0, 200.0),
    ("pre.hue", -180.0, 180.0, 0.0, 180.0),
    ("post.glow.intensity", 0.0, 2000.0, 200.0, 900.0),
    ("post.glow.radius", 1.0, 100.0, 10.0, 50.0),
    ("post.chromatic.max_displace", 0.0, 50.0, 0.0, 16.0),
    ("post.jpeg.block_shift", 0.0, 100.0, 0.0, 60.0),
    ("post.tint.opacity", 0.0, 100.0, 0.0, 80.0),
];

/// The target's range and defaults: an effect control or a settings field.
fn target_info(e: &EffectInstance, target: &str) -> (f64, f64, f64, f64) {
    if let Some(c) =
        gc_algos::get(&e.algo_id).and_then(|f| f.meta().controls.iter().find(|c| c.id == target))
    {
        let (min, max) = match c.control {
            Control::Slider { min, max, .. } => (min, max),
            _ => (0.0, 360.0),
        };
        let cur = e.params.num(target);
        let to = (cur + (max - min) * 0.35).min(max);
        let from = if to <= cur {
            (cur - (max - min) * 0.35).max(min)
        } else {
            cur
        };
        // The number fields may go as far as the control allows past its slider.
        let (lo, hi) = c.limits().unwrap_or((min, max));
        return (lo, hi, from, to);
    }
    FIELDS
        .iter()
        .find(|f| f.0 == target)
        .map_or((-1000.0, 1000.0, 0.0, 1.0), |f| (f.1, f.2, f.3, f.4))
}

/// The target label: the control name or the translated field.
fn target_label(t: &I18n, e: &EffectInstance, target: &str) -> String {
    if let Some(c) =
        gc_algos::get(&e.algo_id).and_then(|f| f.meta().controls.iter().find(|c| c.id == target))
    {
        return widgets::ctl_label(t, c.label);
    }
    let key = format!("mt-{}", target.replace(['.', '_'], "-"));
    let v = t.tr(&key);
    if v == key { target.to_string() } else { v }
}

/// Turn on the post effect if the oscillation drives its field (otherwise the motion is not visible).
fn enable_post(e: &mut EffectInstance, target: &str) {
    match target.split('.').nth(1) {
        Some("glow") if target.starts_with("post.") => e.post.glow.enabled = true,
        Some("chromatic") if target.starts_with("post.") => e.post.chromatic.enabled = true,
        Some("jpeg") if target.starts_with("post.") => e.post.jpeg.enabled = true,
        Some("tint") if target.starts_with("post.") => e.post.tint.enabled = true,
        _ => {}
    }
    if target.starts_with("pre.") {
        e.pre.enabled = true;
    }
}

/// The number of active motion parts (for the section heading).
pub fn active_count(e: &EffectInstance) -> usize {
    (e.motion.boil > 0) as usize + e.motion.lfos.len()
}

pub fn editor(ui: &mut egui::Ui, t: &I18n, e: &mut EffectInstance) {
    let natural = gc_algos::get(&e.algo_id).is_some_and(|f| f.meta().animated());
    if natural {
        ui.label(
            RichText::new(t.tr("motion-natural"))
                .color(theme::TEXT_DIM)
                .small(),
        );
    }
    ui.horizontal(|ui| {
        let mut on = e.motion.boil > 0;
        if ui
            .checkbox(&mut on, t.tr("motion-boil"))
            .on_hover_text(t.tr("motion-boil-tip"))
            .changed()
        {
            e.motion.boil = if on { 2 } else { 0 };
        }
        if e.motion.boil > 0 {
            ui.add(
                egui::DragValue::new(&mut e.motion.boil)
                    .range(1..=24)
                    .prefix(format!("{} ", t.tr("motion-every"))),
            );
            ui.label(RichText::new(t.tr("motion-frames")).color(theme::TEXT_DIM));
        }
    });
    let targets = gc_algos::anim::targets(e);
    let mut remove = None;
    let e_view = e.clone();
    for (i, lfo) in e.motion.lfos.iter_mut().enumerate() {
        egui::Frame::group(ui.style())
            .inner_margin(6.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let before = lfo.target.clone();
                    egui::ComboBox::from_id_salt(("lfo-target", i))
                        .width(150.0)
                        .selected_text(target_label(t, &e_view, &lfo.target))
                        .show_ui(ui, |ui| {
                            for tg in &targets {
                                ui.selectable_value(
                                    &mut lfo.target,
                                    tg.clone(),
                                    target_label(t, &e_view, tg),
                                );
                            }
                        });
                    if lfo.target != before {
                        let (_, _, from, to) = target_info(&e_view, &lfo.target);
                        lfo.from = from;
                        lfo.to = to;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .small_button("✖")
                            .on_hover_text(t.tr("motion-remove"))
                            .clicked()
                        {
                            remove = Some(i);
                        }
                    });
                });
                let (min, max, _, _) = target_info(&e_view, &lfo.target);
                let speed = ((max - min) / 300.0).max(0.001);
                ui.horizontal(|ui| {
                    ui.label(t.tr("motion-from"));
                    ui.add(
                        egui::DragValue::new(&mut lfo.from)
                            .range(min..=max)
                            .speed(speed),
                    );
                    ui.label(t.tr("motion-to"));
                    ui.add(
                        egui::DragValue::new(&mut lfo.to)
                            .range(min..=max)
                            .speed(speed),
                    );
                });
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt(("lfo-wave", i))
                        .width(90.0)
                        .selected_text(t.tr(&format!("wave-{}", lfo.wave.key())))
                        .show_ui(ui, |ui| {
                            for w in Wave::ALL {
                                ui.selectable_value(
                                    &mut lfo.wave,
                                    w,
                                    t.tr(&format!("wave-{}", w.key())),
                                );
                            }
                        });
                    ui.add(
                        egui::DragValue::new(&mut lfo.cycles)
                            .range(1..=32)
                            .suffix(format!(" {}", t.tr("motion-cycles"))),
                    )
                    .on_hover_text(t.tr("motion-cycles-tip"));
                    ui.add(
                        egui::Slider::new(&mut lfo.offset, 0.0..=1.0)
                            .show_value(false)
                            .text(t.tr("motion-offset")),
                    );
                });
            });
    }
    if let Some(i) = remove {
        e.motion.lfos.remove(i);
    }
    if ui
        .button(format!("+ {}", t.tr("motion-add")))
        .on_hover_text(t.tr("motion-add-tip"))
        .clicked()
    {
        let target = targets.first().cloned().unwrap_or_else(|| "opacity".into());
        let (_, _, from, to) = target_info(e, &target);
        e.motion.lfos.push(Lfo {
            target,
            from,
            to,
            ..Default::default()
        });
    }
    let used: Vec<String> = e.motion.lfos.iter().map(|l| l.target.clone()).collect();
    for tg in used {
        enable_post(e, &tg);
    }
}
