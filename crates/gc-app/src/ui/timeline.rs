//! The video timeline: playback buttons, speed, a scale with trim (in / out) and the playhead.
use super::icons;
use crate::Shell;
use crate::theme;
use crate::video::VideoTab;
use eframe::egui::{self, Color32, Pos2, Rect, RichText, Sense, Stroke, Vec2};

const SPEEDS: [f32; 5] = [0.25, 0.5, 1.0, 1.5, 2.0];

/// What is being dragged on the scale.
#[derive(Clone, Copy, PartialEq)]
enum Grab {
    Head,
    In,
    Out,
}

pub fn show(ui: &mut egui::Ui, s: &mut Shell) {
    let mut labels = Labels::new(s);
    if let Some(v) = s.tab().and_then(|t| t.video.as_ref()) {
        let (k, total, len) = (v.frame, v.info.frames, v.out_point - v.in_point + 1);
        labels.frame = s.i18n.tr_args(
            "tl-frame",
            &[("n", (k + 1).into()), ("total", total.into())],
        );
        labels.frames = s.tr1("tl-frames", "n", len);
    }
    if !s.tab().is_some_and(|t| t.video.is_some()) {
        return anim_bar(ui, s, &labels);
    }
    let cached = s
        .video_fx(s.active)
        .map(|fx| s.frame_cache.frames(&fx))
        .unwrap_or_default();
    let mut toggle_cache = false;
    let Some(v) = s.tab_mut().and_then(|t| t.video.as_mut()) else {
        return;
    };
    ui.horizontal(|ui| {
        buttons(ui, v, &labels);
        let running = v.precache.as_ref().filter(|p| !p.finished()).map(|p| {
            let (d, t) = (
                p.progress.done.load(std::sync::atomic::Ordering::Relaxed),
                p.progress.total.load(std::sync::atomic::Ordering::Relaxed),
            );
            d * 100 / t.max(1)
        });
        let text = match running {
            Some(pct) => labels.cache_stop.replace("{pct}", &pct.to_string()),
            None => labels.cache.clone(),
        };
        if ui
            .small_button(text)
            .on_hover_text(&labels.cache_tip)
            .clicked()
        {
            toggle_cache = true;
        }
        ui.separator();
        let total = v.last_frame();
        ui.label(
            RichText::new(format!(
                "{} / {}",
                v.timecode(v.frame),
                v.timecode(total + 1)
            ))
            .monospace(),
        );
        ui.label(RichText::new(&labels.frame).color(theme::TEXT_DIM));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // Briefly — the frame count; the trim time is in the tooltip (the bounds are visible on the scale).
            ui.label(RichText::new(&labels.frames).color(theme::TEXT_DIM))
                .on_hover_text(format!(
                    "{} {} – {}",
                    labels.trim,
                    v.timecode(v.in_point),
                    v.timecode(v.out_point + 1),
                ));
            if ui
                .small_button(&labels.set_out)
                .on_hover_text(&labels.set_out_tip)
                .clicked()
            {
                v.set_out(v.frame);
            }
            if ui
                .small_button(&labels.set_in)
                .on_hover_text(&labels.set_in_tip)
                .clicked()
            {
                v.set_in(v.frame);
            }
        });
    });
    scale(ui, v, &cached);
    if toggle_cache {
        s.toggle_precache();
    }
}

/// The width of the layer name column of the animation tracks.
const NAME_W: f32 = 150.0;
const SPEEDS_PREVIEW: [f32; 5] = [0.25, 0.5, 1.0, 1.5, 2.0];

/// A row of the animation timeline: a layer that moves.
struct Lane {
    id: gc_core::LayerId,
    name: String,
    keys: Vec<u32>,
    /// The effect moves by itself (not only by keys).
    natural: bool,
    selected: bool,
}

/// The photo animation timeline: playback and its preview settings, the time ruler, and a
/// track per moving layer with its keys.
fn anim_bar(ui: &mut egui::Ui, s: &mut Shell, l: &Labels) {
    let Some(t) = s.tab() else {
        ui.add_space(6.0);
        ui.label(RichText::new(s.tr("tl-no-video")).color(theme::TEXT_DIM));
        return;
    };
    let animated = t.is_animated();
    let a = t.doc.anim;
    let (frame, frames, playing) = (t.anim.frame, a.frames(), t.anim.playing());
    let (speed, pingpong, range) = (t.anim.speed, t.anim.pingpong, t.anim.range);
    let tr = |k: &str| s.tr(k);
    let frame_text = s.i18n.tr_args(
        "tl-frame",
        &[("n", (frame + 1).into()), ("total", frames.into())],
    );
    // The keyframes of the selected effect layer, as frames (shown as diamonds on the bar).
    let keys = super::keys::key_frames(t);
    let mut lanes = Vec::new();
    for top in &t.doc.layers {
        top.walk(&mut |x| {
            let lk = super::keys::layer_key_frames(x, frames);
            // A moving effect, or one with motion turned on (not only keys).
            let natural = matches!(&x.kind, gc_core::LayerKind::Effect(e)
                if gc_algos::get(&e.algo_id).is_some_and(|m| m.meta().animated())
                    || (gc_algos::anim::effect_animated(e) && lk.is_empty()));
            if !lk.is_empty() || natural {
                lanes.push(Lane {
                    id: x.id,
                    name: x.name.clone(),
                    keys: lk,
                    natural,
                    selected: t.selected == Some(x.id),
                });
            }
        });
    }
    let mut seek: Option<u32> = None;
    let mut toggle = false;
    let mut new_anim = a;
    let mut new_speed = speed;
    let mut new_pp = pingpong;
    let mut loop_edit: Option<Option<(u32, bool)>> = None;
    let mut select: Option<gc_core::LayerId> = None;
    let mut export = false;
    let mut goto = frame + 1;
    // Row 1: playback, keys, where we are; the export on the right.
    ui.horizontal(|ui| {
        ui.label(RichText::new(tr("tl-anim-title")).strong());
        ui.separator();
        ui.add_enabled_ui(animated, |ui| {
            let b = |ui: &mut egui::Ui, icon: &str, tip: &str| {
                ui.add(
                    egui::Button::new(RichText::new(icon).size(15.0))
                        .min_size(Vec2::new(28.0, 22.0)),
                )
                .on_hover_text(tip)
                .clicked()
            };
            if b(ui, icons::SKIP_BACK, &l.to_in) {
                seek = Some(t.anim.bounds(&a).0);
            }
            if b(ui, icons::CARET_LEFT, &l.prev) {
                seek = Some((frame + frames - 1) % frames);
            }
            let (icon, tip) = if playing {
                (icons::PAUSE, &l.pause)
            } else {
                (icons::PLAY, &l.play)
            };
            if b(ui, icon, tip) {
                toggle = true;
            }
            if b(ui, icons::CARET_RIGHT, &l.next) {
                seek = Some((frame + 1) % frames);
            }
            ui.add_space(4.0);
            let has_keys = !keys.is_empty();
            // An arrow and a painted key diamond (the fonts have no diamond glyph).
            let kb = |ui: &mut egui::Ui, forward: bool, tip: &str| {
                let text = if forward {
                    format!("     {}", icons::CARET_RIGHT)
                } else {
                    format!("{}     ", icons::CARET_LEFT)
                };
                let r = ui
                    .add_enabled(
                        has_keys,
                        egui::Button::new(text).min_size(Vec2::new(34.0, 22.0)),
                    )
                    .on_hover_text(tip)
                    .on_disabled_hover_text(tr("tl-key-none"));
                let x = if forward {
                    r.rect.left() + 11.0
                } else {
                    r.rect.right() - 11.0
                };
                let fill = if has_keys {
                    theme::ACCENT
                } else {
                    theme::TEXT_DIM
                };
                super::keys::diamond(
                    ui.painter(),
                    Pos2::new(x, r.rect.center().y),
                    4.5,
                    Some(fill),
                    Stroke::new(1.0, Color32::BLACK),
                );
                r.clicked()
            };
            if kb(ui, false, &tr("tl-key-prev")) {
                seek = super::keys::jump(&keys, frame, frames, false);
            }
            if kb(ui, true, &tr("tl-key-next")) {
                seek = super::keys::jump(&keys, frame, frames, true);
            }
            ui.separator();
            ui.label(
                RichText::new(format!(
                    "{:.2} / {:.2} s",
                    frame as f32 / a.fps() as f32,
                    a.duration()
                ))
                .monospace(),
            );
            ui.add(
                egui::DragValue::new(&mut goto)
                    .range(1..=frames)
                    .prefix(format!("{} ", tr("tl-frame-short"))),
            )
            .on_hover_text(&frame_text);
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            export = ui
                .add_enabled(animated, egui::Button::new(tr("tl-anim-export")))
                .clicked();
        });
    });
    // Row 2: the document's timing, then the preview's.
    ui.horizontal(|ui| {
        ui.label(tr("tl-anim-duration"));
        ui.add(
            egui::DragValue::new(&mut new_anim.duration)
                .range(0.5..=60.0)
                .speed(0.05)
                .fixed_decimals(1)
                .suffix(" s"),
        );
        ui.label(tr("tl-anim-fps"));
        egui::ComboBox::from_id_salt("anim-fps")
            .width(56.0)
            .selected_text(format!("{}", a.fps()))
            .show_ui(ui, |ui| {
                for f in [12, 15, 24, 25, 30, 60] {
                    ui.selectable_value(&mut new_anim.fps, f, f.to_string());
                }
            });
        ui.separator();
        ui.add_enabled_ui(animated, |ui| {
            ui.label(tr("tl-preview"))
                .on_hover_text(tr("tl-preview-tip"));
            egui::ComboBox::from_id_salt("anim-speed")
                .width(58.0)
                .selected_text(format!("{speed}×"))
                .show_ui(ui, |ui| {
                    for v in SPEEDS_PREVIEW {
                        ui.selectable_value(&mut new_speed, v, format!("{v}×"));
                    }
                })
                .response
                .on_hover_text(&l.speed);
            ui.toggle_value(
                &mut new_pp,
                format!("{} {}", icons::REPEAT, tr("tl-pingpong")),
            )
            .on_hover_text(tr("tl-pingpong-tip"));
            ui.label(&l.looping);
            if ui
                .button(tr("tl-loop-in"))
                .on_hover_text(tr("tl-loop-in-tip"))
                .clicked()
            {
                loop_edit = Some(Some((frame, false)));
            }
            if ui
                .button(tr("tl-loop-out"))
                .on_hover_text(tr("tl-loop-out-tip"))
                .clicked()
            {
                loop_edit = Some(Some((frame, true)));
            }
            if range.is_some()
                && ui
                    .small_button(icons::CLOSE)
                    .on_hover_text(tr("tl-loop-clear"))
                    .clicked()
            {
                loop_edit = Some(None);
            }
        });
    });
    if animated {
        let (lo, hi) = t.anim.bounds(&a);
        // The ruler and the playhead bar, then a row per moving layer; all share one scale.
        let (rect, resp) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), 34.0),
            Sense::click_and_drag(),
        );
        let bar = Rect::from_min_max(
            Pos2::new(rect.left() + NAME_W, rect.top()),
            Pos2::new(rect.right() - 8.0, rect.bottom()),
        );
        let at = |k: u32| bar.left() + bar.width() * ((k as f32 + 0.5) / frames as f32);
        let frame_at =
            |x: f32| (((x - bar.left()) / bar.width()).clamp(0.0, 0.9999) * frames as f32) as u32;
        if (resp.dragged() || resp.clicked())
            && let Some(p) = resp.interact_pointer_pos()
        {
            seek = Some(frame_at(p.x));
        }
        let painter = ui.painter_at(rect);
        painter.text(
            Pos2::new(rect.left() + 6.0, rect.top() + 11.0),
            egui::Align2::LEFT_CENTER,
            tr("tl-time"),
            egui::FontId::proportional(11.0),
            theme::TEXT_DIM,
        );
        // Seconds (and their halves when there is room), with labels.
        let px_per_s = bar.width() / a.duration().max(0.01);
        let step = if px_per_s > 90.0 {
            0.5
        } else if px_per_s > 30.0 {
            1.0
        } else {
            5.0
        };
        let mut sec = 0.0f32;
        while sec <= a.duration() + 1e-3 {
            let x = bar.left() + sec * px_per_s;
            let whole = (sec.fract()).abs() < 1e-3;
            painter.line_segment(
                [
                    Pos2::new(x, rect.top() + if whole { 2.0 } else { 8.0 }),
                    Pos2::new(x, rect.top() + 14.0),
                ],
                Stroke::new(1.0, theme::TEXT_DIM),
            );
            if whole {
                painter.text(
                    Pos2::new(x + 3.0, rect.top() + 7.0),
                    egui::Align2::LEFT_CENTER,
                    format!("{sec:.0}s"),
                    egui::FontId::proportional(10.0),
                    theme::TEXT_DIM,
                );
            }
            sec += step;
        }
        let track = Rect::from_x_y_ranges(bar.x_range(), rect.top() + 18.0..=rect.top() + 28.0);
        painter.rect_filled(track, 3.0, theme::ACCENT.gamma_multiply(0.2));
        // The looped part of the preview.
        if range.is_some() {
            let part = Rect::from_x_y_ranges(
                at(lo) - bar.width() / frames as f32 / 2.0
                    ..=at(hi) + bar.width() / frames as f32 / 2.0,
                track.y_range(),
            );
            painter.rect_filled(part, 3.0, theme::ACCENT.gamma_multiply(0.55));
        }
        for &k in &keys {
            // A key on the last frame (phase 1) sits at the very end.
            let x = if k >= frames { bar.right() } else { at(k) };
            super::keys::diamond(
                &painter,
                Pos2::new(x, track.center().y),
                5.0,
                Some(if k % frames == frame {
                    theme::WARN
                } else {
                    theme::ACCENT
                }),
                Stroke::new(1.0, Color32::BLACK),
            );
        }
        let lanes_h = (lanes.len() as f32 * 20.0).min(ui.available_height().max(0.0));
        let head_x = at(frame);
        if !lanes.is_empty() {
            egui::ScrollArea::vertical()
                .id_salt("anim-lanes")
                .max_height(lanes_h.max(20.0))
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for lane in &lanes {
                        let (r, resp) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 20.0),
                            Sense::click_and_drag(),
                        );
                        let resp = resp.on_hover_text(if lane.natural {
                            format!("{}\n{}", tr("tl-lane-tip"), tr("tl-lane-natural"))
                        } else {
                            tr("tl-lane-tip")
                        });
                        let p = ui.painter_at(r);
                        if lane.selected {
                            p.rect_filled(r, 2.0, theme::ACCENT.gamma_multiply(0.18));
                        }
                        let name = Rect::from_min_max(
                            r.min,
                            Pos2::new(r.left() + NAME_W - 6.0, r.bottom()),
                        );
                        p.with_clip_rect(name).text(
                            Pos2::new(r.left() + 6.0, r.center().y),
                            egui::Align2::LEFT_CENTER,
                            &lane.name,
                            egui::FontId::proportional(12.0),
                            if lane.selected {
                                theme::TEXT
                            } else {
                                theme::TEXT_DIM
                            },
                        );
                        let lane_bar = Rect::from_x_y_ranges(
                            bar.x_range(),
                            r.center().y - 3.0..=r.center().y + 3.0,
                        );
                        if lane.natural {
                            // Moves by itself the whole time.
                            p.rect_filled(lane_bar, 3.0, theme::TEXT_DIM.gamma_multiply(0.35));
                        } else if let (Some(&f), Some(&l2)) = (lane.keys.first(), lane.keys.last())
                        {
                            // Between the first and the last key it changes.
                            let span = Rect::from_x_y_ranges(
                                at(f.min(frames - 1))..=at(l2.min(frames - 1)),
                                lane_bar.y_range(),
                            );
                            p.rect_filled(span, 3.0, theme::ACCENT.gamma_multiply(0.4));
                        }
                        for &k in &lane.keys {
                            let x = if k >= frames { bar.right() } else { at(k) };
                            super::keys::diamond(
                                &p,
                                Pos2::new(x, r.center().y),
                                4.5,
                                Some(if k % frames == frame {
                                    theme::WARN
                                } else {
                                    theme::ACCENT
                                }),
                                Stroke::new(1.0, Color32::BLACK),
                            );
                        }
                        p.line_segment(
                            [Pos2::new(head_x, r.top()), Pos2::new(head_x, r.bottom())],
                            Stroke::new(1.0, Color32::WHITE.gamma_multiply(0.6)),
                        );
                        if (resp.clicked() || resp.dragged())
                            && let Some(pos) = resp.interact_pointer_pos()
                        {
                            select = Some(lane.id);
                            if pos.x >= bar.left() {
                                // A click near a key lands on it.
                                let near = lane.keys.iter().copied().find(|&k| {
                                    let x = if k >= frames { bar.right() } else { at(k) };
                                    (x - pos.x).abs() <= 6.0
                                });
                                seek = Some(near.map_or_else(|| frame_at(pos.x), |k| k % frames));
                            }
                        }
                    }
                });
        }
        let head = Stroke::new(2.0, Color32::WHITE);
        painter.line_segment(
            [
                Pos2::new(head_x, rect.top() + 14.0),
                Pos2::new(head_x, rect.bottom()),
            ],
            head,
        );
        painter.circle_filled(Pos2::new(head_x, rect.top() + 16.0), 3.5, Color32::WHITE);
    } else {
        ui.label(RichText::new(tr("tl-anim-hint")).color(theme::TEXT_DIM));
    }
    if goto != frame + 1 && seek.is_none() {
        seek = Some(goto.clamp(1, frames) - 1);
    }
    let mut pp_changed = None;
    let Some(t) = s.tab_mut() else { return };
    if new_anim != a {
        t.set_animation(new_anim);
    }
    if new_speed != speed {
        t.anim.set_speed(new_speed);
    }
    if new_pp != pingpong {
        t.anim.pingpong = new_pp;
        pp_changed = Some(new_pp);
    }
    if let Some(e) = loop_edit {
        let a = t.doc.anim;
        match e {
            Some((k, end)) => t.anim.set_range(&a, k, end),
            None => t.anim.range = None,
        }
    }
    if let Some(id) = select {
        t.selected = Some(id);
    }
    if toggle {
        t.anim.toggle();
    }
    if let Some(k) = seek {
        t.seek_anim(k);
    }
    // The exported file plays the same way as the preview.
    if let Some(pp) = pp_changed {
        s.export.pingpong = pp;
    }
    if export {
        s.export.anim = true;
        s.open_export();
    }
}

fn buttons(ui: &mut egui::Ui, v: &mut VideoTab, l: &Labels) {
    let b = |ui: &mut egui::Ui, icon: &str, tip: &str| {
        ui.add(egui::Button::new(RichText::new(icon).size(15.0)).min_size(Vec2::new(28.0, 22.0)))
            .on_hover_text(tip)
            .clicked()
    };
    if b(ui, icons::SKIP_BACK, &l.to_in) {
        v.seek(v.in_point);
    }
    if b(ui, icons::CARET_LEFT, &l.prev) {
        v.step(-1);
    }
    let (icon, tip) = if v.playing() {
        (icons::PAUSE, &l.pause)
    } else {
        (icons::PLAY, &l.play)
    };
    if b(ui, icon, tip) {
        v.toggle();
    }
    if b(ui, icons::CARET_RIGHT, &l.next) {
        v.step(1);
    }
    if b(ui, icons::SKIP_FORWARD, &l.to_out) {
        v.seek(v.out_point);
    }
    let looping = ui
        .add(
            egui::Button::new(RichText::new(icons::REPEAT).size(15.0))
                .selected(v.looping)
                .min_size(Vec2::new(28.0, 22.0)),
        )
        .on_hover_text(&l.looping);
    if looping.clicked() {
        v.looping = !v.looping;
        v.restart_if_playing();
    }
    let mut speed = v.speed;
    egui::ComboBox::from_id_salt("video-speed")
        .width(64.0)
        .selected_text(format!("{speed}×"))
        .show_ui(ui, |ui| {
            for sp in SPEEDS {
                ui.selectable_value(&mut speed, sp, format!("{sp}×"));
            }
        })
        .response
        .on_hover_text(&l.speed);
    if speed != v.speed {
        v.speed = speed;
        v.restart_if_playing();
    }
}

/// Ready frames in the cache: (frame, full resolution), ascending.
fn scale(ui: &mut egui::Ui, v: &mut VideoTab, cached: &[(u64, bool)]) {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 30.0), Sense::click_and_drag());
    let bar = rect.shrink2(Vec2::new(8.0, 0.0));
    let n = v.info.frames.max(1);
    let x_of = |k: u64| bar.left() + bar.width() * (k as f32 / n as f32);
    let k_of = |x: f32| {
        (((x - bar.left()) / bar.width()) * n as f32)
            .floor()
            .clamp(0.0, (n - 1) as f32) as u64
    };
    let id = resp.id.with("grab");
    if resp.drag_started()
        && let Some(p) = resp.interact_pointer_pos()
    {
        // The trim marker under the cursor (±6 px) or the playhead.
        let near = |k: u64| (x_of(k) - p.x).abs() <= 6.0;
        let g = if near(v.in_point) {
            Grab::In
        } else if near(v.out_point + 1) {
            Grab::Out
        } else {
            Grab::Head
        };
        ui.data_mut(|d| d.insert_temp(id, g));
    }
    if (resp.dragged() || resp.clicked())
        && let Some(p) = resp.interact_pointer_pos()
    {
        let g = if resp.clicked() {
            Grab::Head
        } else {
            ui.data(|d| d.get_temp(id)).unwrap_or(Grab::Head)
        };
        let k = k_of(p.x);
        match g {
            Grab::Head => v.seek(k),
            Grab::In => v.set_in(k),
            Grab::Out => v.set_out(k.saturating_sub(1).max(v.in_point)),
        }
    }
    let painter = ui.painter_at(rect);
    let track = Rect::from_x_y_ranges(bar.x_range(), rect.center().y - 6.0..=rect.center().y + 6.0);
    painter.rect_filled(track, 3.0, theme::CANVAS);
    // The trimmed area.
    let kept = Rect::from_x_y_ranges(x_of(v.in_point)..=x_of(v.out_point + 1), track.y_range());
    painter.rect_filled(kept, 3.0, theme::ACCENT.gamma_multiply(0.45));
    // Ready frames — a strip at the bottom of the track (dimmer — only reduced playback frames).
    let mut i = 0;
    while i < cached.len() {
        let (start, full) = cached[i];
        let mut j = i + 1;
        while j < cached.len() && cached[j] == (cached[j - 1].0 + 1, full) {
            j += 1;
        }
        let end = cached[j - 1].0 + 1;
        let color = if full {
            Color32::from_rgb(90, 200, 120)
        } else {
            Color32::from_rgb(60, 120, 80)
        };
        painter.rect_filled(
            Rect::from_x_y_ranges(
                x_of(start)..=x_of(end),
                track.bottom() - 3.0..=track.bottom(),
            ),
            0.0,
            color,
        );
        i = j;
    }
    // Ticks: ~ every 60 px.
    let step = ((n as f32) * 60.0 / bar.width()).max(1.0).ceil() as u64;
    let mut k = 0;
    while k < n {
        let x = x_of(k);
        painter.line_segment(
            [
                Pos2::new(x, track.bottom() + 2.0),
                Pos2::new(x, track.bottom() + 5.0),
            ],
            Stroke::new(1.0, theme::TEXT_DIM),
        );
        k += step;
    }
    for (k, left) in [(v.in_point, true), (v.out_point + 1, false)] {
        let x = x_of(k);
        let d = if left { 5.0 } else { -5.0 };
        painter.add(egui::Shape::convex_polygon(
            vec![
                Pos2::new(x, track.top() - 4.0),
                Pos2::new(x + d, track.top() - 4.0),
                Pos2::new(x, track.top() + 3.0),
            ],
            theme::ACCENT,
            Stroke::NONE,
        ));
        painter.line_segment(
            [
                Pos2::new(x, track.top() - 4.0),
                Pos2::new(x, track.bottom()),
            ],
            Stroke::new(1.5, theme::ACCENT),
        );
    }
    let x = x_of(v.frame) + (x_of(1) - x_of(0)) / 2.0;
    painter.line_segment(
        [
            Pos2::new(x, rect.top() + 2.0),
            Pos2::new(x, rect.bottom() - 2.0),
        ],
        Stroke::new(2.0, Color32::WHITE),
    );
    painter.circle_filled(Pos2::new(x, rect.top() + 4.0), 3.5, Color32::WHITE);
}

struct Labels {
    play: String,
    pause: String,
    prev: String,
    next: String,
    to_in: String,
    to_out: String,
    looping: String,
    speed: String,
    set_in: String,
    set_out: String,
    set_in_tip: String,
    set_out_tip: String,
    trim: String,
    frame: String,
    frames: String,
    cache: String,
    cache_stop: String,
    cache_tip: String,
}
impl Labels {
    fn new(s: &Shell) -> Self {
        Self {
            play: s.tr("tl-play"),
            pause: s.tr("tl-pause"),
            prev: s.tr("tl-prev"),
            next: s.tr("tl-next"),
            to_in: s.tr("tl-to-in"),
            to_out: s.tr("tl-to-out"),
            looping: s.tr("tl-loop"),
            speed: s.tr("tl-speed"),
            set_in: s.tr("tl-set-in"),
            set_out: s.tr("tl-set-out"),
            set_in_tip: s.tr("tl-set-in-tip"),
            set_out_tip: s.tr("tl-set-out-tip"),
            trim: s.tr("tl-trim"),
            frame: String::new(),
            frames: String::new(),
            cache: s.tr("tl-cache"),
            cache_stop: s.tr1("tl-cache-stop", "pct", "{pct}"),
            cache_tip: s.tr("tl-cache-tip"),
        }
    }
}
