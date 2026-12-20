//! "Animation" of a picture, text or shape layer: its position and opacity (and a text's
//! size and rotation, a shape's line width) with a key button next to each, and the curve
//! of every keyed value.
use super::icons;
use super::keys::{self, KeyCtx, KeyState};
use super::widgets::{self, grid, section};
use crate::i18n::I18n;
use eframe::egui;
use gc_core::{Layer, LayerId};

/// A row: target, label key, slider range, typed limits, step, suffix, the shown value per
/// stored unit (opacity in per cent).
type Row = (
    &'static str,
    &'static str,
    std::ops::RangeInclusive<f64>,
    (f64, f64),
    f64,
    &'static str,
    f64,
);

fn rows(l: &Layer, w: f64, h: f64) -> Vec<Row> {
    let m = w.max(h);
    gc_algos::anim::layer_targets(&l.kind)
        .iter()
        // Only what applies now (the bend with an arc or a perspective, the phase with a wave).
        .filter(|tg| gc_algos::anim::layer_value(l, tg).is_some())
        .map(|&tg| match tg {
            "x" => (
                "x",
                "lk-x",
                -w * 0.5..=w * 1.5,
                (-1e6, 1e6),
                1.0,
                " px",
                1.0,
            ),
            "y" => (
                "y",
                "lk-y",
                -h * 0.5..=h * 1.5,
                (-1e6, 1e6),
                1.0,
                " px",
                1.0,
            ),
            "size" => ("size", "lk-size", 4.0..=m, (1.0, 2000.0), 1.0, " px", 1.0),
            "rotation" => (
                "rotation",
                "lk-rotation",
                0.0..=360.0,
                (-3600.0, 3600.0),
                1.0,
                "°",
                1.0,
            ),
            "letter_spacing" => (
                "letter_spacing",
                "lk-letter_spacing",
                -50.0..=200.0,
                (-50.0, 200.0),
                1.0,
                " %",
                100.0,
            ),
            "line_height" => (
                "line_height",
                "lk-line_height",
                50.0..=400.0,
                (50.0, 400.0),
                1.0,
                " %",
                100.0,
            ),
            "bend" => (
                "bend",
                "lk-bend",
                -100.0..=100.0,
                (-100.0, 100.0),
                1.0,
                " %",
                100.0,
            ),
            "wave_phase" => (
                "wave_phase",
                "lk-wave_phase",
                0.0..=360.0,
                (-36000.0, 36000.0),
                1.0,
                "°",
                1.0,
            ),
            "width" => (
                "width",
                "lk-width",
                0.5..=100.0,
                (0.5, 1000.0),
                0.5,
                " px",
                1.0,
            ),
            _ => (
                "opacity",
                "lk-opacity",
                0.0..=100.0,
                (0.0, 100.0),
                1.0,
                " %",
                100.0,
            ),
        })
        .collect()
}

/// The section. `l` is a working copy: its kind, opacity and tracks are written back by the
/// caller when they change. `size` — the canvas (for the slider ranges).
pub fn show(
    ui: &mut egui::Ui,
    t: &I18n,
    id: LayerId,
    l: &mut Layer,
    kc: &mut KeyCtx,
    size: [u32; 2],
) {
    let n = l.tracks.iter().filter(|tr| !tr.keys.is_empty()).count();
    let title = if n > 0 {
        format!("{} ({n})", t.tr("insp-layer-anim"))
    } else {
        t.tr("insp-layer-anim")
    };
    // A new key opens the section, so its curve is in view.
    let count_id = egui::Id::unique("insp-layer-anim-count").with(id);
    let before: usize = ui.data(|d| d.get_temp(count_id)).unwrap_or(n);
    ui.data_mut(|d| d.insert_temp(count_id, n));
    if n > before {
        let pid = ui.make_persistent_id(("insp-layer-anim", id));
        let mut st =
            egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), pid, true);
        st.set_open(true);
        st.store(ui.ctx());
    }
    let reset = section(
        ui,
        ("insp-layer-anim", id),
        &title,
        n > 0,
        Some(&t.tr("insp-layer-anim-tip")),
        (n > 0).then(|| t.tr("lk-clear")).as_deref(),
        |ui| {
            grid(ui, ("layer-keys", id), |ui| {
                for row in rows(l, size[0] as f64, size[1] as f64) {
                    keyed_row(ui, t, l, kc, row);
                }
            });
            curves(ui, t, id, l, kc);
        },
    );
    if reset {
        l.tracks.clear();
    }
}

fn keyed_row(ui: &mut egui::Ui, t: &I18n, l: &mut Layer, kc: &KeyCtx, row: Row) {
    let (target, label, range, limits, step, suffix, k) = row;
    let ti = l
        .tracks
        .iter()
        .position(|tr| tr.target == target && !tr.keys.is_empty());
    let stored = gc_algos::anim::layer_value(l, target).unwrap_or(0.0);
    let mut v = ti
        .and_then(|i| l.tracks[i].value(kc.phase))
        .unwrap_or(stored)
        * k;
    let st = keys::state(ti.map(|i| &l.tracks[i]), kc);
    let tip = match st {
        KeyState::OnKey => t.tr("kf-remove-here"),
        _ => t.tr("kf-add-here"),
    };
    let default = stored * k;
    let mut key = false;
    let changed = widgets::slider_wide(
        ui,
        &t.tr(label),
        &mut v,
        range,
        limits,
        step,
        suffix,
        default,
        |ui| {
            key = keys::key_button(ui, st, &tip).clicked();
        },
    );
    if changed {
        match ti {
            Some(i) => {
                let at = kc.snap(kc.phase);
                l.tracks[i].set_value(at, v / k, kc.eps());
            }
            None => gc_algos::anim::set_layer_target(l, target, v / k),
        }
    }
    if key {
        keys::toggle_key(&mut l.tracks, target, v / k, kc);
    }
}

/// The curve of every keyed value.
fn curves(ui: &mut egui::Ui, t: &I18n, id: LayerId, l: &mut Layer, kc: &mut KeyCtx) {
    let mut remove = None;
    for (i, tr) in l.tracks.iter_mut().enumerate() {
        let label = format!("lk-{}", tr.target);
        egui::Frame::group(ui.style())
            .inner_margin(6.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(t.tr(&label));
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
                keys::graph(
                    ui,
                    t,
                    egui::Id::unique("layer-track-graph").with((id, i)),
                    tr,
                    kc,
                );
            });
    }
    if let Some(i) = remove {
        l.tracks.remove(i);
    }
}
