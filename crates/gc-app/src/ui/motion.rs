//! The "Motion" section of an effect layer: pattern boiling and parameter oscillation in the animation.
use super::icons;
use super::keys::KeyCtx;
use super::widgets;
use crate::i18n::I18n;
use crate::theme;
use eframe::egui::{self, RichText};
use gc_core::{Control, EffectInstance, Key, Lfo, TIME_TARGET, Track, Wave};

/// Layer settings fields that can oscillate: (path, usual range, default "from" / "to").
const FIELDS: [(&str, f64, f64, f64, f64); 14] = [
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
    ("place.x", -1.0, 1.0, 0.0, 0.25),
    ("place.y", -1.0, 1.0, 0.0, 0.25),
    ("place.scale", 0.05, 4.0, 1.0, 1.5),
];

/// How far the numbers of a settings field may go.
fn field_limits(target: &str) -> Option<(f64, f64)> {
    use gc_core::fx::reach;
    let (lo, hi) = match target {
        "pre.hue" => reach::ANGLE,
        "pre.brightness" | "pre.contrast" | "pre.saturation" | "post.tint.opacity" => {
            reach::PERCENT
        }
        "post.glow.intensity" => reach::GLOW_INTENSITY,
        "post.glow.radius" => reach::GLOW_RADIUS,
        "post.chromatic.max_displace" | "post.jpeg.block_shift" => reach::SHIFT,
        "place.x" | "place.y" | "place.scale" => (-100.0, 100.0),
        _ => return None,
    };
    Some((lo as f64, hi as f64))
}

/// The step of a drag by one point: a part of the usual range, however far the numbers may go.
fn drag_speed(e: &EffectInstance, target: &str) -> f64 {
    let control =
        gc_algos::get(&e.algo_id).and_then(|f| f.meta().controls.iter().find(|c| c.id == target));
    let span = match control.map(|c| c.control) {
        Some(Control::Slider { min, max, .. }) => max - min,
        Some(_) => 360.0,
        None => FIELDS
            .iter()
            .find(|f| f.0 == target)
            .map_or(100.0, |f| f.2 - f.1),
    };
    (span / 300.0).max(0.001)
}

/// The limits and defaults of the target: an effect control or a settings field.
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
        .map_or((-1000.0, 1000.0, 0.0, 1.0), |f| {
            let (lo, hi) = field_limits(target).unwrap_or((f.1, f.2));
            (lo, hi, f.3, f.4)
        })
}

/// The target label: the control name or the translated field.
fn target_label(t: &I18n, e: &EffectInstance, target: &str) -> String {
    if target == TIME_TARGET {
        return t.tr("kf-time");
    }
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
    (e.motion.boil > 0) as usize + e.motion.lfos.len() + e.motion.tracks.len()
}

pub fn editor(ui: &mut egui::Ui, t: &I18n, e: &mut EffectInstance, kc: &mut KeyCtx) {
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
                            .small_button(icons::CLOSE)
                            .on_hover_text(t.tr("motion-remove"))
                            .clicked()
                        {
                            remove = Some(i);
                        }
                    });
                });
                let (min, max, _, _) = target_info(&e_view, &lfo.target);
                let speed = drag_speed(&e_view, &lfo.target);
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
    keyframes(ui, t, e, &targets, natural, kc);
    let used: Vec<String> = e
        .motion
        .lfos
        .iter()
        .map(|l| l.target.clone())
        .chain(e.motion.tracks.iter().map(|tr| tr.target.clone()))
        .collect();
    for tg in used {
        enable_post(e, &tg);
    }
}

/// The current (unanimated) value of a target.
fn current(e: &EffectInstance, target: &str) -> f64 {
    if e.params.0.contains_key(target) {
        return e.params.num(target);
    }
    match target {
        "opacity" => return 1.0,
        "place.x" => return e.place.x as f64,
        "place.y" => return e.place.y as f64,
        "place.scale" => return e.place.scale as f64,
        _ => {}
    }
    // A slider not stored yet is at its default.
    if let Some(c) =
        gc_algos::get(&e.algo_id).and_then(|f| f.meta().controls.iter().find(|c| c.id == target))
    {
        match c.control {
            Control::Slider { default, .. } | Control::Dial { default } => return default,
            _ => {}
        }
    }
    let j = serde_json::to_value(e).unwrap_or_default();
    j.pointer(&format!("/{}", target.replace('.', "/")))
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0)
}

/// Keyframe tracks: a curve editor each, and buttons to add a track or a time curve.
fn keyframes(
    ui: &mut egui::Ui,
    t: &I18n,
    e: &mut EffectInstance,
    targets: &[String],
    natural: bool,
    kc: &mut KeyCtx,
) {
    ui.add_space(4.0);
    ui.label(egui::RichText::new(t.tr("kf-title")).strong());
    let e_view = e.clone();
    let mut remove = None;
    let taken: Vec<String> = e.motion.tracks.iter().map(|tr| tr.target.clone()).collect();
    for (i, tr) in e.motion.tracks.iter_mut().enumerate() {
        egui::Frame::group(ui.style())
            .inner_margin(6.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if tr.target == TIME_TARGET {
                        ui.label(target_label(t, &e_view, TIME_TARGET))
                            .on_hover_text(t.tr("kf-time-tip"));
                    } else {
                        egui::ComboBox::from_id_salt(("track-target", i))
                            .width(150.0)
                            .selected_text(target_label(t, &e_view, &tr.target))
                            .show_ui(ui, |ui| {
                                for tg in targets {
                                    if taken.contains(tg) && *tg != tr.target {
                                        continue;
                                    }
                                    ui.selectable_value(
                                        &mut tr.target,
                                        tg.clone(),
                                        target_label(t, &e_view, tg),
                                    );
                                }
                            });
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .small_button(icons::CLOSE)
                            .on_hover_text(t.tr("kf-remove-track"))
                            .clicked()
                        {
                            remove = Some(i);
                        }
                    });
                });
                super::keys::graph(
                    ui,
                    t,
                    egui::Id::unique("track-graph").with((i, e_view.algo_id.as_str())),
                    tr,
                    kc,
                );
            });
    }
    if let Some(i) = remove {
        e.motion.tracks.remove(i);
    }
    ui.horizontal_wrapped(|ui| {
        let free = targets
            .iter()
            .find(|tg| !e.motion.tracks.iter().any(|tr| &tr.target == *tg));
        if let Some(tg) = free.cloned()
            && ui
                .button(format!("+ {}", t.tr("kf-add-track")))
                .on_hover_text(t.tr("kf-add-track-tip"))
                .clicked()
        {
            let (_, _, from, to) = target_info(e, &tg);
            let now = current(e, &tg);
            let from = if from == now { from } else { now };
            e.motion
                .tracks
                .push(Track::new(tg, vec![Key::new(0.0, from), Key::new(1.0, to)]));
        }
        let has_time = e.motion.tracks.iter().any(|tr| tr.target == TIME_TARGET);
        if natural
            && !has_time
            && ui
                .button(format!("+ {}", t.tr("kf-time")))
                .on_hover_text(t.tr("kf-time-tip"))
                .clicked()
        {
            // The usual run: one cycle per loop, then the user bends it.
            e.motion.tracks.push(Track::new(
                TIME_TARGET,
                vec![Key::new(0.0, 0.0), Key::new(1.0, 1.0)],
            ));
        }
    });
}
