//! The video timeline: playback buttons, speed, a scale with trim (in / out) and the playhead.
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

/// The photo animation timeline: playback, frame, duration, frame rate, export.
fn anim_bar(ui: &mut egui::Ui, s: &mut Shell, l: &Labels) {
    let Some(t) = s.tab() else {
        ui.add_space(6.0);
        ui.label(RichText::new(s.tr("tl-no-video")).color(theme::TEXT_DIM));
        return;
    };
    let animated = t.is_animated();
    let a = t.doc.anim;
    let (frame, frames, playing) = (t.anim.frame, a.frames(), t.anim.playing());
    let texts = (
        s.i18n.tr_args(
            "tl-frame",
            &[("n", (frame + 1).into()), ("total", frames.into())],
        ),
        s.tr("tl-anim-duration"),
        s.tr("tl-anim-fps"),
        s.tr("tl-anim-export"),
        s.tr("tl-anim-hint"),
        s.tr("tl-anim-title"),
    );
    // The keyframes of the selected effect layer, as frames (shown as diamonds on the bar).
    let keys = super::keys::key_frames(t);
    let mut seek: Option<u32> = None;
    let mut toggle = false;
    let mut new_anim = a;
    let mut export = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new(&texts.5).strong());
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
            if b(ui, "⏮", &l.to_in) {
                seek = Some(0);
            }
            if b(ui, "⏴", &l.prev) {
                seek = Some((frame + frames - 1) % frames);
            }
            let (icon, tip) = if playing {
                ("⏸", &l.pause)
            } else {
                ("▶", &l.play)
            };
            if b(ui, icon, tip) {
                toggle = true;
            }
            if b(ui, "⏵", &l.next) {
                seek = Some((frame + 1) % frames);
            }
            ui.label(
                RichText::new(format!(
                    "{:.2} / {:.2} s",
                    frame as f32 / a.fps() as f32,
                    a.duration()
                ))
                .monospace(),
            );
            ui.label(RichText::new(&texts.0).color(theme::TEXT_DIM));
        });
        ui.separator();
        ui.label(&texts.1);
        ui.add(
            egui::DragValue::new(&mut new_anim.duration)
                .range(0.5..=60.0)
                .speed(0.05)
                .fixed_decimals(1)
                .suffix(" s"),
        );
        ui.label(&texts.2);
        egui::ComboBox::from_id_salt("anim-fps")
            .width(56.0)
            .selected_text(format!("{}", a.fps()))
            .show_ui(ui, |ui| {
                for f in [12, 15, 24, 25, 30, 60] {
                    ui.selectable_value(&mut new_anim.fps, f, f.to_string());
                }
            });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            export = ui
                .add_enabled(animated, egui::Button::new(&texts.3))
                .clicked();
        });
    });
    if animated {
        let (rect, resp) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), 26.0),
            Sense::click_and_drag(),
        );
        let bar = rect.shrink2(Vec2::new(8.0, 0.0));
        if (resp.dragged() || resp.clicked())
            && let Some(p) = resp.interact_pointer_pos()
        {
            let f = ((p.x - bar.left()) / bar.width()).clamp(0.0, 0.9999);
            seek = Some((f * frames as f32) as u32);
        }
        let painter = ui.painter_at(rect);
        let track =
            Rect::from_x_y_ranges(bar.x_range(), rect.center().y - 5.0..=rect.center().y + 5.0);
        painter.rect_filled(track, 3.0, theme::ACCENT.gamma_multiply(0.35));
        let at = |k: u32| bar.left() + bar.width() * ((k as f32 + 0.5) / frames as f32);
        for &k in &keys {
            // A key on the last frame (phase 1) sits at the very end.
            let x = if k >= frames { bar.right() } else { at(k) };
            let on = k % frames == frame;
            super::keys::diamond(
                &painter,
                Pos2::new(x, rect.center().y),
                5.0,
                Some(if on { theme::WARN } else { theme::ACCENT }),
                Stroke::new(1.0, Color32::BLACK),
            );
        }
        let x = bar.left() + bar.width() * ((frame as f32 + 0.5) / frames as f32);
        painter.line_segment(
            [
                Pos2::new(x, rect.top() + 2.0),
                Pos2::new(x, rect.bottom() - 2.0),
            ],
            Stroke::new(2.0, Color32::WHITE),
        );
        painter.circle_filled(Pos2::new(x, rect.top() + 4.0), 3.5, Color32::WHITE);
    } else {
        ui.label(RichText::new(&texts.4).color(theme::TEXT_DIM));
    }
    let Some(t) = s.tab_mut() else { return };
    if new_anim != a {
        t.set_animation(new_anim);
    }
    if toggle {
        t.anim.toggle();
    }
    if let Some(k) = seek {
        t.seek_anim(k);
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
    if b(ui, "⏮", &l.to_in) {
        v.seek(v.in_point);
    }
    if b(ui, "⏴", &l.prev) {
        v.step(-1);
    }
    let (icon, tip) = if v.playing() {
        ("⏸", &l.pause)
    } else {
        ("▶", &l.play)
    };
    if b(ui, icon, tip) {
        v.toggle();
    }
    if b(ui, "⏵", &l.next) {
        v.step(1);
    }
    if b(ui, "⏭", &l.to_out) {
        v.seek(v.out_point);
    }
    let looping = ui
        .add(
            egui::Button::new(RichText::new("🔁").size(15.0))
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
