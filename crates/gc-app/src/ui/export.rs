//! The "Export video" window.
use crate::Shell;
use crate::theme;
use eframe::egui::{self, RichText};
use gc_video::Format;

const SPEEDS: [f32; 7] = [0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 4.0];

pub fn window(ctx: &egui::Context, s: &mut Shell) {
    if !s.export.open {
        return;
    }
    let Some(t) = s.tab() else {
        s.export.open = false;
        return;
    };
    let Some(v) = t.video.as_ref() else {
        if t.is_animated() && s.export.anim {
            return anim_window(ctx, s);
        }
        return image_window(ctx, s);
    };
    if s.export.still {
        return image_window(ctx, s);
    }
    let info = v.info.clone();
    let frames = v.out_point - v.in_point + 1;
    let range = format!(
        "{} – {} ({})",
        v.timecode(v.in_point),
        v.timecode(v.out_point + 1),
        s.tr1("tl-frames", "n", frames)
    );
    let webm = v.tools.has_encoder("libvpx-vp9");
    let progress = s.export.progress();
    let mut open = true;
    let mut start = false;
    egui::Window::new(s.tr("exp-title"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            if progress.is_none() {
                mode_switch(ui, s);
            }
            ui.add_enabled_ui(progress.is_none(), |ui| {
                let o = &mut s.export.opts;
                egui::Grid::new("export-grid")
                    .num_columns(2)
                    .spacing([12.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(s.i18n.tr("exp-format"));
                        ui.horizontal(|ui| {
                            ui.selectable_value(&mut o.format, Format::Mp4, "MP4 (H.264)");
                            ui.add_enabled_ui(webm, |ui| {
                                ui.selectable_value(&mut o.format, Format::WebM, "WebM (VP9)");
                            });
                            ui.selectable_value(&mut o.format, Format::Gif, "GIF");
                        });
                        ui.end_row();
                        let gif = o.format == Format::Gif;
                        if !gif {
                            ui.label(s.i18n.tr("exp-quality"));
                            ui.add(egui::Slider::new(&mut o.quality, 1..=100));
                            ui.end_row();
                        }
                        ui.label(s.i18n.tr("exp-scale"));
                        ui.horizontal(|ui| {
                            let mut pct = (o.scale * 100.0).round() as u32;
                            ui.add(egui::Slider::new(&mut pct, 10..=100).suffix(" %"));
                            o.scale = pct as f32 / 100.0;
                            let (w, h) = (
                                ((info.width as f32 * o.scale) as u32).max(2),
                                ((info.height as f32 * o.scale) as u32).max(2),
                            );
                            ui.label(RichText::new(format!("{w} × {h}")).color(theme::TEXT_DIM));
                        });
                        ui.end_row();
                        ui.label(s.i18n.tr("exp-speed"));
                        egui::ComboBox::from_id_salt("export-speed")
                            .selected_text(format!("{}×", o.speed))
                            .show_ui(ui, |ui| {
                                for sp in SPEEDS {
                                    ui.selectable_value(&mut o.speed, sp, format!("{sp}×"));
                                }
                            });
                        ui.end_row();
                        if gif {
                            ui.label(s.i18n.tr("exp-gif-fps"));
                            ui.add(egui::Slider::new(&mut o.gif_fps, 1.0..=50.0).step_by(1.0));
                            ui.end_row();
                        } else {
                            ui.label(s.i18n.tr("exp-audio"));
                            ui.horizontal(|ui| {
                                ui.add_enabled(
                                    info.has_audio,
                                    egui::Checkbox::without_text(&mut o.audio),
                                );
                                if !info.has_audio {
                                    ui.label(
                                        RichText::new(s.i18n.tr("exp-no-audio"))
                                            .color(theme::TEXT_DIM),
                                    );
                                }
                            });
                            ui.end_row();
                        }
                    });
            });
            ui.add_space(4.0);
            ui.label(s.tr1("exp-range", "range", range.clone()));
            ui.label(
                RichText::new(s.tr("exp-hint"))
                    .color(theme::TEXT_DIM)
                    .small(),
            );
            ui.add_space(6.0);
            match progress {
                Some((done, total)) => {
                    let f = done as f32 / total.max(1) as f32;
                    let text = s.i18n.tr_args(
                        "exp-progress",
                        &[("done", done.into()), ("total", total.into())],
                    );
                    ui.add(egui::ProgressBar::new(f).text(text).desired_width(360.0));
                    if ui.button(s.tr("exp-cancel")).clicked() {
                        s.export.cancel();
                    }
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                }
                None => {
                    start = ui
                        .add(egui::Button::new(RichText::new(s.tr("exp-start")).strong()))
                        .clicked();
                }
            }
        });
    if start && let Some(out) = s.export_dialog() {
        s.start_export(out);
    }
    if !open {
        // Closing the window during export cancels it.
        s.export.cancel();
        s.export.open = false;
    }
}

/// The "Picture / Animation" switch for an animated photo.
fn mode_switch(ui: &mut egui::Ui, s: &mut Shell) {
    let video = s.tab().is_some_and(|t| t.video.is_some());
    if !video && !s.tab().is_some_and(|t| t.is_animated()) {
        return;
    }
    let img = s.tr("exp-mode-image");
    ui.horizontal(|ui| {
        if video {
            let motion = s.tr("exp-mode-video");
            ui.selectable_value(&mut s.export.still, true, img);
            ui.selectable_value(&mut s.export.still, false, motion);
        } else {
            let motion = s.tr("exp-mode-anim");
            ui.selectable_value(&mut s.export.anim, false, img);
            ui.selectable_value(&mut s.export.anim, true, motion);
        }
    });
    ui.separator();
}

/// The "Export animation" window (a photo with "Motion" layers).
fn anim_window(ctx: &egui::Context, s: &mut Shell) {
    let Some((w, h, a)) = s.tab().map(|t| (t.doc.width, t.doc.height, t.doc.anim)) else {
        return;
    };
    let webm = s.video_tools().is_some_and(|t| t.has_encoder("libvpx-vp9"));
    let progress = s.export.progress();
    let mut open = true;
    let mut start = false;
    egui::Window::new(s.tr("exp-anim-title"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            mode_switch(ui, s);
            ui.add_enabled_ui(progress.is_none(), |ui| {
                let labels = (
                    s.tr("exp-format"),
                    s.tr("exp-quality"),
                    s.tr("exp-scale"),
                    s.tr("exp-repeat"),
                );
                let repeat = &mut s.export.repeat;
                let o = &mut s.export.opts;
                egui::Grid::new("export-anim-grid")
                    .num_columns(2)
                    .spacing([12.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(&labels.0);
                        ui.horizontal(|ui| {
                            ui.selectable_value(&mut o.format, Format::Mp4, "MP4 (H.264)");
                            ui.add_enabled_ui(webm, |ui| {
                                ui.selectable_value(&mut o.format, Format::WebM, "WebM (VP9)");
                            });
                            ui.selectable_value(&mut o.format, Format::Gif, "GIF");
                        });
                        ui.end_row();
                        if o.format != Format::Gif {
                            ui.label(&labels.1);
                            ui.add(egui::Slider::new(&mut o.quality, 1..=100));
                            ui.end_row();
                        }
                        ui.label(&labels.2);
                        ui.horizontal(|ui| {
                            let mut pct = (o.scale * 100.0).round() as u32;
                            ui.add(egui::Slider::new(&mut pct, 10..=100).suffix(" %"));
                            o.scale = pct as f32 / 100.0;
                            let (sw, sh) = (
                                ((w as f32 * o.scale) as u32).max(2),
                                ((h as f32 * o.scale) as u32).max(2),
                            );
                            ui.label(RichText::new(format!("{sw} × {sh}")).color(theme::TEXT_DIM));
                        });
                        ui.end_row();
                        ui.label(&labels.3);
                        ui.add(egui::Slider::new(repeat, 1..=20).suffix("×"));
                        ui.end_row();
                    });
            });
            let secs = a.duration() * s.export.repeat as f32;
            ui.label(s.i18n.tr_args(
                "exp-anim-info",
                &[
                    ("frames", (a.frames() * s.export.repeat).into()),
                    ("fps", a.fps().into()),
                    ("secs", format!("{secs:.1}").into()),
                ],
            ));
            ui.add_space(6.0);
            match progress {
                Some((done, total)) => {
                    let f = done as f32 / total.max(1) as f32;
                    let text = s.i18n.tr_args(
                        "exp-progress",
                        &[("done", done.into()), ("total", total.into())],
                    );
                    ui.add(egui::ProgressBar::new(f).text(text).desired_width(360.0));
                    if ui.button(s.tr("exp-cancel")).clicked() {
                        s.export.cancel();
                    }
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                }
                None => {
                    start = ui
                        .add(egui::Button::new(RichText::new(s.tr("exp-start")).strong()))
                        .clicked();
                }
            }
        });
    if start && let Some(out) = s.export_dialog() {
        s.start_anim_export(out);
    }
    if !open {
        s.export.cancel();
        s.export.open = false;
    }
}

/// The "Export image" window.
fn image_window(ctx: &egui::Context, s: &mut Shell) {
    use crate::image_export::{ImageFormat, Upscale, scaled_size};
    let Some((w, h)) = s.tab().map(|t| (t.doc.width, t.doc.height)) else {
        return;
    };
    s.follow_shown_frame();
    let frames = s.still_frames();
    let mut open = true;
    let mut save = false;
    egui::Window::new(s.tr("exp-image-title"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            mode_switch(ui, s);
            let o = &mut s.export.image;
            egui::Grid::new("export-image-grid")
                .num_columns(2)
                .spacing([12.0, 8.0])
                .show(ui, |ui| {
                    ui.label(s.i18n.tr("exp-format"));
                    ui.horizontal(|ui| {
                        for f in ImageFormat::ALL {
                            ui.selectable_value(&mut o.format, f, f.label());
                        }
                    });
                    ui.end_row();
                    if o.format == ImageFormat::Jpeg {
                        ui.label(s.i18n.tr("exp-quality"));
                        ui.add(egui::Slider::new(&mut o.quality, 1..=100));
                        ui.end_row();
                    }
                    // Size in pixels: width and height are linked by the document's aspect ratio.
                    ui.label(s.i18n.tr("exp-size"));
                    ui.horizontal(|ui| {
                        let (mut sw, mut sh) = scaled_size(w, h, o.scale);
                        let (lo, hi) = (|v: u32| (v / 20).max(1), |v: u32| v * 8);
                        let rw = ui.add(egui::DragValue::new(&mut sw).range(lo(w)..=hi(w)));
                        ui.label("×");
                        let rh = ui.add(egui::DragValue::new(&mut sh).range(lo(h)..=hi(h)));
                        ui.label("px");
                        if rw.changed() {
                            o.scale = sw as f32 / w as f32;
                        } else if rh.changed() {
                            o.scale = sh as f32 / h as f32;
                        }
                    });
                    ui.end_row();
                    ui.label(s.i18n.tr("exp-scale"));
                    ui.horizontal(|ui| {
                        for p in [25u32, 50, 100, 200, 400] {
                            let on = (o.scale * 100.0 - p as f32).abs() < 0.01;
                            if ui.selectable_label(on, format!("{p}%")).clicked() {
                                o.scale = p as f32 / 100.0;
                            }
                        }
                    });
                    ui.end_row();
                    if o.scale > 1.0 {
                        ui.label(s.i18n.tr("exp-upscale"));
                        ui.horizontal(|ui| {
                            for u in Upscale::ALL {
                                ui.selectable_value(&mut o.upscale, u, s.i18n.tr(u.label_key()))
                                    .on_hover_text(s.i18n.tr(u.hint_key()));
                            }
                        });
                        ui.end_row();
                    }
                    if frames > 1 {
                        ui.label(s.i18n.tr("exp-frame"));
                        ui.horizontal(|ui| {
                            let mut k = s.export.frame.min(frames - 1) + 1;
                            ui.add(egui::Slider::new(&mut k, 1..=frames));
                            ui.label(
                                RichText::new(
                                    s.i18n.tr_args("exp-frame-of", &[("n", frames.into())]),
                                )
                                .color(theme::TEXT_DIM),
                            );
                            s.export.frame = k - 1;
                        });
                        ui.end_row();
                    }
                });
            let o = &s.export.image;
            let hint = o.format.hint_key();
            ui.label(
                RichText::new(s.i18n.tr(hint))
                    .color(theme::TEXT_DIM)
                    .small(),
            );
            ui.add_space(6.0);
            save = ui
                .add(egui::Button::new(RichText::new(s.tr("exp-start")).strong()))
                .clicked();
        });
    if save
        && let Some(out) = s.image_export_dialog()
        && s.export_image(&out)
    {
        s.export.open = false;
    }
    if !open {
        s.export.open = false;
    }
}
