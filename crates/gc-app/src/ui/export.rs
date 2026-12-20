//! The "Export video" window.
use crate::Shell;
use crate::theme;
use eframe::egui::{self, RichText};
use gc_video::Format;

const SPEEDS: [f32; 7] = [0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 4.0];

pub fn window(ctx: &egui::Context, s: &mut Shell) {
    if !s.export.open {
        // Closed (also from outside the window): the preview render is not needed.
        if s.export.preview.busy() {
            s.export.preview.cancel();
        }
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
    let tools = s.video_tools();
    let webm = tools.as_ref().is_some_and(|t| t.has_encoder("libvpx-vp9"));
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
                anim_settings(ui, s, (w, h), a, webm);
            });
            let mut timing = a;
            if let Some(f) = s.export.anim_fps {
                timing.fps = f;
            }
            let frames = gc_video::frame_order(timing.frames(), s.export.pingpong).len() as u32
                * s.export.repeat;
            let secs = frames as f32 / timing.fps() as f32;
            ui.label(s.i18n.tr_args(
                "exp-anim-info",
                &[
                    ("frames", frames.into()),
                    ("fps", timing.fps().into()),
                    ("secs", format!("{secs:.1}").into()),
                ],
            ));
            if tools.is_none() && !s.export.png_frames {
                ui.label(
                    RichText::new(s.tr("exp-anim-no-ffmpeg"))
                        .small()
                        .color(theme::WARN),
                );
            }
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

/// The animation export settings: format, quality, size, frame rate, playback, repeats and
/// the GIF palette.
fn anim_settings(
    ui: &mut egui::Ui,
    s: &mut Shell,
    (w, h): (u32, u32),
    a: gc_core::Animation,
    webm: bool,
) {
    use gc_video::GifDither;
    let tr = |k: &str| s.i18n.tr(k);
    let (tformat, tquality, tscale, trepeat, tfps, tplay, tcolors, tdither, tgifloop) = (
        tr("exp-format"),
        tr("exp-quality"),
        tr("exp-scale"),
        tr("exp-repeat"),
        tr("exp-anim-fps"),
        tr("exp-anim-play"),
        tr("exp-gif-colors"),
        tr("exp-gif-dither"),
        tr("exp-gif-loop"),
    );
    let (tframes, tframes_tip, tdoc, tloop, tping, tping_tip) = (
        tr("exp-png-frames"),
        tr("exp-png-frames-tip"),
        s.i18n
            .tr_args("exp-anim-fps-doc", &[("fps", a.fps().into())]),
        tr("exp-anim-loop"),
        tr("exp-anim-pingpong"),
        tr("exp-anim-pingpong-tip"),
    );
    let dithers = [
        (
            GifDither::None,
            tr("exp-dither-none"),
            tr("exp-dither-none-tip"),
        ),
        (
            GifDither::Bayer,
            tr("exp-dither-bayer"),
            tr("exp-dither-bayer-tip"),
        ),
        (
            GifDither::Diffusion,
            tr("exp-dither-diffusion"),
            tr("exp-dither-diffusion-tip"),
        ),
    ];
    let (tforever, tonce) = (tr("exp-gif-forever"), tr("exp-gif-once"));
    let e = &mut s.export;
    egui::Grid::new("export-anim-grid")
        .num_columns(2)
        .spacing([12.0, 8.0])
        .show(ui, |ui| {
            ui.label(&tformat);
            ui.horizontal(|ui| {
                let o = &mut e.opts;
                let png = &mut e.png_frames;
                let mut pick = |ui: &mut egui::Ui, f: Option<Format>, name: &str| {
                    let on = match f {
                        Some(f) => !*png && o.format == f,
                        None => *png,
                    };
                    let r = ui.selectable_label(on, name);
                    if r.clicked() {
                        match f {
                            Some(f) => {
                                o.format = f;
                                *png = false;
                            }
                            None => *png = true,
                        }
                    }
                    r
                };
                pick(ui, Some(Format::Mp4), "MP4 (H.264)");
                ui.add_enabled_ui(webm, |ui| pick(ui, Some(Format::WebM), "WebM (VP9)"));
                pick(ui, Some(Format::Gif), "GIF");
                pick(ui, None, &tframes).on_hover_text(&tframes_tip);
            });
            ui.end_row();
            let gif = !e.png_frames && e.opts.format == Format::Gif;
            let video = !e.png_frames && !gif;
            if video {
                ui.label(&tquality);
                ui.add(egui::Slider::new(&mut e.opts.quality, 1..=100));
                ui.end_row();
            }
            ui.label(&tscale);
            ui.horizontal(|ui| {
                let o = &mut e.opts;
                let mut pct = (o.scale * 100.0).round() as u32;
                ui.add(egui::Slider::new(&mut pct, 10..=100).suffix(" %"));
                for p in [25, 50, 100] {
                    if ui.selectable_label(pct == p, format!("{p}%")).clicked() {
                        pct = p;
                    }
                }
                o.scale = pct as f32 / 100.0;
                let (sw, sh) = (
                    ((w as f32 * o.scale) as u32).max(2),
                    ((h as f32 * o.scale) as u32).max(2),
                );
                ui.label(RichText::new(format!("{sw} × {sh}")).color(theme::TEXT_DIM));
            });
            ui.end_row();
            ui.label(&tfps);
            ui.horizontal(|ui| {
                ui.selectable_value(&mut e.anim_fps, None, &tdoc);
                for f in [12, 15, 24, 30, 60] {
                    if f != a.fps() {
                        ui.selectable_value(&mut e.anim_fps, Some(f), f.to_string());
                    }
                }
            });
            ui.end_row();
            ui.label(&tplay);
            ui.horizontal(|ui| {
                ui.selectable_value(&mut e.pingpong, false, &tloop);
                ui.selectable_value(&mut e.pingpong, true, &tping)
                    .on_hover_text(&tping_tip);
            });
            ui.end_row();
            ui.label(&trepeat);
            ui.add(egui::Slider::new(&mut e.repeat, 1..=20).suffix("×"));
            ui.end_row();
            if gif {
                let o = &mut e.opts;
                ui.label(&tcolors);
                ui.add(egui::Slider::new(&mut o.gif_colors, 2..=256).logarithmic(true));
                ui.end_row();
                ui.label(&tdither);
                ui.horizontal(|ui| {
                    for (d, n, tip) in &dithers {
                        ui.selectable_value(&mut o.gif_dither, *d, n)
                            .on_hover_text(tip);
                    }
                });
                ui.end_row();
                ui.label(&tgifloop);
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut o.gif_loop, true, &tforever);
                    ui.selectable_value(&mut o.gif_loop, false, &tonce);
                });
                ui.end_row();
            }
        });
}

/// The "Export image" window: a live preview with a 1:1 fragment, format cards, the size
/// with presets, enlarging, quality, background, frame and the file size.
fn image_window(ctx: &egui::Context, s: &mut Shell) {
    use crate::export_preview::Key;
    let Some((uid, edits)) = s.tab().map(|t| (t.uid, t.edits())) else {
        return;
    };
    s.follow_shown_frame();
    let frames = s.still_frames();
    let frame = s.export.frame.min(frames - 1);
    let key = Key::new((uid, edits, frame), &s.export.image);
    let opts = s.export.image.clone();
    let accel = s.accel_if_on();
    let mut pv = std::mem::take(&mut s.export.preview);
    let busy = pv.update(key, || s.still_doc(frame), &opts, accel);
    s.export.preview = pv;
    if busy {
        ctx.request_repaint_after(std::time::Duration::from_millis(60));
    }
    let mut open = true;
    let mut save = false;
    let mut all = None;
    egui::Window::new(s.tr("exp-image-title"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            mode_switch(ui, s);
            preview_row(ui, s, key);
            ui.add_space(8.0);
            format_cards(ui, s);
            ui.add_space(6.0);
            settings_grid(ui, s, frames);
            ui.add_space(4.0);
            let hint = s.export.image.format.hint_key();
            ui.label(
                RichText::new(s.i18n.tr(hint))
                    .color(theme::TEXT_DIM)
                    .small(),
            );
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(RichText::new(file_line(s, key)).color(theme::TEXT_DIM));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    save = ui
                        .add(egui::Button::new(RichText::new(s.tr("exp-start")).strong()))
                        .clicked();
                });
            });
            // Several documents open: each its own file, into a folder or one archive.
            if s.tabs.len() > 1 {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(s.tr1("exp-all", "n", s.tabs.len())).color(theme::TEXT_DIM),
                    );
                    if ui.button(s.tr("exp-all-folder")).clicked() {
                        all = Some(crate::image_export::Batch::Folder);
                    }
                    if ui.button(s.tr("exp-all-zip")).clicked() {
                        all = Some(crate::image_export::Batch::Zip);
                    }
                });
            }
        });
    if let Some(to) = all
        && s.export_all(to)
    {
        s.export.open = false;
    }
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

/// The thumbnail box and the 1:1 fragment box, points.
const THUMB_BOX: egui::Vec2 = egui::vec2(360.0, 240.0);
const FRAG_BOX: f32 = 240.0;

/// The result thumbnail (a click picks the fragment) and the fragment at 100 %.
fn preview_row(ui: &mut egui::Ui, s: &mut Shell, key: crate::export_preview::Key) {
    use crate::export_preview::fragment;
    let o = s.export.image.clone();
    let (tw, th) = crate::image_export::scaled_size(
        s.tab().map_or(1, |t| t.doc.width),
        s.tab().map_or(1, |t| t.doc.height),
        o.scale,
    );
    let flat = (!o.format.alpha()).then_some(o.background);
    let ppp = ui.ctx().pixels_per_point();
    let stale = s.export.preview.stale(key);
    let pv = &mut s.export.preview;
    // Textures: reloaded when the result or the background changes.
    let tkey = (pv.version, flat);
    if let Some(thumb) = pv.done.as_ref().map(|d| d.shown().0)
        && pv.thumb_tex.as_ref().is_none_or(|t| t.0 != tkey)
    {
        let img = on_background(&thumb, flat);
        let tex = ui.ctx().load_texture(
            "export-thumb",
            crate::color_image(&img),
            egui::TextureOptions::LINEAR,
        );
        pv.thumb_tex = Some((tkey, tex));
    }
    let zoom = pv.zoom();
    // Pixels of the file across the fragment box at its zoom.
    let side = ((FRAG_BOX * ppp / zoom).round() as u32).max(1);
    let fkey = (pv.version, flat, pv.focus.map(f32::to_bits), side);
    if let Some(img) = pv.done.as_ref().and_then(|d| d.shown().1)
        && pv.frag_tex.as_ref().is_none_or(|t| t.0 != fkey)
    {
        let part = on_background(&fragment(&img, pv.focus, side, side), flat);
        // Zoomed in — sharp pixels; out — smoothed.
        let filter = if zoom < 1.0 {
            egui::TextureOptions::LINEAR
        } else {
            egui::TextureOptions::NEAREST
        };
        let tex = ui
            .ctx()
            .load_texture("export-fragment", crate::color_image(&part), filter);
        pv.frag_tex = Some((fkey, tex));
    }
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            let (rect, resp) = ui.allocate_exact_size(THUMB_BOX, egui::Sense::click_and_drag());
            let painter = ui.painter_at(rect);
            painter.rect_filled(rect, 4.0, theme::CANVAS);
            if let Some((_, tex)) = &pv.thumb_tex {
                let size = tex.resolution_vec2();
                let k = (rect.width() / size.x).min(rect.height() / size.y);
                let img_rect = egui::Rect::from_center_size(rect.center(), size * k);
                if flat.is_none() {
                    checker(&painter, img_rect);
                }
                painter.image(
                    tex.id(),
                    img_rect,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    egui::Color32::WHITE,
                );
                if (resp.clicked() || resp.dragged())
                    && let Some(p) = resp.interact_pointer_pos()
                {
                    let f = (p - img_rect.min) / img_rect.size();
                    pv.focus = [f.x.clamp(0.0, 1.0), f.y.clamp(0.0, 1.0)];
                }
                // The fragment frame on the thumbnail.
                let fw = (side as f32 / tw as f32).min(1.0) * img_rect.width();
                let fh = (side as f32 / th as f32).min(1.0) * img_rect.height();
                let c = img_rect.min + img_rect.size() * egui::vec2(pv.focus[0], pv.focus[1]);
                let fr = egui::Rect::from_center_size(c, egui::vec2(fw, fh));
                let fr = fr.translate(egui::vec2(
                    (img_rect.left() - fr.left()).max(0.0)
                        + (img_rect.right() - fr.right()).min(0.0),
                    (img_rect.top() - fr.top()).max(0.0)
                        + (img_rect.bottom() - fr.bottom()).min(0.0),
                ));
                painter.rect_stroke(
                    fr,
                    0.0,
                    egui::Stroke::new(1.5, theme::ACCENT),
                    egui::StrokeKind::Outside,
                );
            }
            if stale {
                let at = egui::Rect::from_min_size(
                    rect.right_top() + egui::vec2(-22.0, 6.0),
                    egui::vec2(16.0, 16.0),
                );
                egui::Spinner::new().size(16.0).paint_at(ui, at);
            }
            ui.label(
                RichText::new(s.i18n.tr("exp-preview-hint"))
                    .color(theme::TEXT_DIM)
                    .small(),
            );
        });
        ui.vertical(|ui| {
            let (rect, resp) =
                ui.allocate_exact_size(egui::vec2(FRAG_BOX, FRAG_BOX), egui::Sense::click());
            // The wheel zooms the fragment (not the window under it), a double click — 100 %.
            let before = pv.zoom;
            if resp.hovered() {
                let notches: f32 = ui.input(|i| {
                    i.events
                        .iter()
                        .map(|e| match e {
                            egui::Event::MouseWheel { unit, delta, .. } => match unit {
                                egui::MouseWheelUnit::Line => delta.y,
                                egui::MouseWheelUnit::Point => delta.y / 50.0,
                                egui::MouseWheelUnit::Page => delta.y.signum(),
                            },
                            _ => 0.0,
                        })
                        .sum()
                });
                pv.wheel(notches);
                ui.input_mut(|i| i.smooth_scroll_delta = egui::Vec2::ZERO);
            }
            if resp.double_clicked() {
                pv.zoom = 0;
            }
            if pv.zoom != before {
                ui.ctx().request_repaint();
            }
            resp.on_hover_text(s.i18n.tr("exp-zoom-tip"));
            let painter = ui.painter_at(rect);
            painter.rect_filled(rect, 4.0, theme::CANVAS);
            let has_image = pv.done.as_ref().is_some_and(|d| d.image.is_some());
            match &pv.frag_tex {
                Some((_, tex)) if has_image => {
                    // At 100 % one pixel of the file — one pixel of the screen.
                    let size = tex.resolution_vec2() * zoom / ppp;
                    let r = egui::Rect::from_center_size(rect.center(), size);
                    if flat.is_none() {
                        checker(&painter, r);
                    }
                    painter.image(
                        tex.id(),
                        r,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        egui::Color32::WHITE,
                    );
                }
                _ if pv.done.is_some() => {
                    painter.text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        s.i18n.tr("exp-too-large"),
                        egui::FontId::proportional(12.0),
                        theme::TEXT_DIM,
                    );
                }
                _ => {}
            }
            let shown = if pv.zoom == 0 {
                s.i18n.tr("exp-actual")
            } else {
                let pct = format!("{:.0}", zoom * 100.0);
                s.i18n.tr_args("exp-zoom", &[("pct", pct.into())])
            };
            ui.label(RichText::new(shown).color(theme::TEXT_DIM).small());
        });
    });
}

/// A light-and-dark checkerboard under transparent pictures.
fn checker(painter: &egui::Painter, r: egui::Rect) {
    const CELL: f32 = 8.0;
    painter.rect_filled(r, 0.0, egui::Color32::from_gray(200));
    let (nx, ny) = (
        (r.width() / CELL).ceil() as i32,
        (r.height() / CELL).ceil() as i32,
    );
    for j in 0..ny {
        for i in (j % 2..nx).step_by(2) {
            let min = r.min + egui::vec2(i as f32 * CELL, j as f32 * CELL);
            let cell = egui::Rect::from_min_size(min, egui::vec2(CELL, CELL)).intersect(r);
            painter.rect_filled(cell, 0.0, egui::Color32::from_gray(150));
        }
    }
}

/// The picture as the file will show it: without transparency — on the background.
fn on_background(img: &gc_core::Image, bg: Option<[u8; 3]>) -> gc_core::Image {
    let Some(bg) = bg else {
        return img.clone();
    };
    let rgb = crate::image_export::flatten(img, bg);
    image::DynamicImage::ImageRgb8(rgb).to_rgba8()
}

/// Format cards: the name and what the format is good for.
fn format_cards(ui: &mut egui::Ui, s: &mut Shell) {
    use crate::image_export::ImageFormat;
    const GAP: f32 = 6.0;
    let card = egui::vec2(
        ((THUMB_BOX.x + FRAG_BOX + 8.0 - 2.0 * GAP) / 3.0).floor(),
        40.0,
    );
    ui.spacing_mut().item_spacing = egui::vec2(GAP, GAP);
    for row in ImageFormat::ALL.chunks(3) {
        ui.horizontal(|ui| format_row(ui, s, row, card));
    }
}

fn format_row(
    ui: &mut egui::Ui,
    s: &mut Shell,
    row: &[crate::image_export::ImageFormat],
    card: egui::Vec2,
) {
    {
        for &f in row {
            let on = s.export.image.format == f;
            let (rect, resp) = ui.allocate_exact_size(card, egui::Sense::click());
            let resp = resp.on_hover_text(s.i18n.tr(f.hint_key()));
            resp.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, f.label())
            });
            let painter = ui.painter_at(rect);
            let fill = if on {
                theme::ACCENT.gamma_multiply(0.25)
            } else {
                theme::CANVAS
            };
            painter.rect_filled(rect, 6.0, fill);
            if on || resp.hovered() {
                painter.rect_stroke(
                    rect,
                    6.0,
                    egui::Stroke::new(1.0, theme::ACCENT),
                    egui::StrokeKind::Inside,
                );
            }
            painter.text(
                rect.left_top() + egui::vec2(8.0, 6.0),
                egui::Align2::LEFT_TOP,
                f.label(),
                egui::FontId::proportional(14.0),
                theme::TEXT,
            );
            painter.text(
                rect.left_bottom() + egui::vec2(8.0, -6.0),
                egui::Align2::LEFT_BOTTOM,
                s.i18n.tr(f.sub_key()),
                egui::FontId::proportional(10.0),
                theme::TEXT_DIM,
            );
            if resp.clicked() {
                s.export.image.format = f;
            }
        }
    }
}

fn settings_grid(ui: &mut egui::Ui, s: &mut Shell, frames: u64) {
    use crate::image_export::{ImageFormat, MAX_SCALE, Upscale, scaled_size, short_side_scale};
    let Some((w, h)) = s.tab().map(|t| (t.doc.width, t.doc.height)) else {
        return;
    };
    let o = &mut s.export.image;
    egui::Grid::new("export-image-grid")
        .num_columns(2)
        .spacing([12.0, 8.0])
        .show(ui, |ui| {
            // The size: width and height keep the document's proportions; or in percent.
            ui.label(s.i18n.tr("exp-size"));
            ui.horizontal(|ui| {
                let (mut sw, mut sh) = scaled_size(w, h, o.scale);
                let (lo, hi) = (
                    |v: u32| (v / 20).max(1),
                    |v: u32| (v as f32 * MAX_SCALE) as u32,
                );
                let rw = ui.add(egui::DragValue::new(&mut sw).range(lo(w)..=hi(w)));
                ui.label("×");
                let rh = ui.add(egui::DragValue::new(&mut sh).range(lo(h)..=hi(h)));
                ui.label("px");
                if rw.changed() {
                    o.scale = sw as f32 / w as f32;
                } else if rh.changed() {
                    o.scale = sh as f32 / h as f32;
                }
                ui.add_space(8.0);
                let mut pct = o.scale * 100.0;
                let r = ui.add(
                    egui::DragValue::new(&mut pct)
                        .range(5.0..=MAX_SCALE * 100.0)
                        .max_decimals(1)
                        .suffix(" %"),
                );
                if r.changed() {
                    o.scale = pct / 100.0;
                }
            });
            ui.end_row();
            ui.label("");
            ui.horizontal(|ui| {
                let presets = [
                    ("×1".to_string(), 1.0, None),
                    ("×2".to_string(), 2.0, None),
                    ("×4".to_string(), 4.0, None),
                    (
                        "1080p".to_string(),
                        short_side_scale(w, h, 1080),
                        Some("exp-preset-hd"),
                    ),
                    (
                        "4K".to_string(),
                        short_side_scale(w, h, 2160),
                        Some("exp-preset-4k"),
                    ),
                ];
                for (label, k, tip) in presets {
                    let on = (o.scale - k).abs() < 1e-4;
                    let r = ui.selectable_label(on, label);
                    let r = match tip {
                        Some(t) => r.on_hover_text(s.i18n.tr(t)),
                        None => r,
                    };
                    if r.clicked() {
                        o.scale = k;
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
            if o.format == ImageFormat::Jpeg {
                ui.label(s.i18n.tr("exp-quality"));
                ui.add(egui::Slider::new(&mut o.quality, 1..=100));
                ui.end_row();
            }
            if !o.format.alpha() {
                ui.label(s.i18n.tr("exp-background"));
                ui.horizontal(|ui| {
                    for (c, k) in [([255; 3], "exp-bg-white"), ([0; 3], "exp-bg-black")] {
                        if ui
                            .selectable_label(o.background == c, s.i18n.tr(k))
                            .clicked()
                        {
                            o.background = c;
                        }
                    }
                    super::color_picker::edit_srgb(ui, &mut o.background);
                });
                ui.end_row();
            }
            if frames > 1 {
                ui.label(s.i18n.tr("exp-frame"));
                ui.horizontal(|ui| {
                    let mut k = s.export.frame.min(frames - 1) + 1;
                    ui.add(egui::Slider::new(&mut k, 1..=frames));
                    ui.label(
                        RichText::new(s.i18n.tr_args("exp-frame-of", &[("n", frames.into())]))
                            .color(theme::TEXT_DIM),
                    );
                    s.export.frame = k - 1;
                });
                ui.end_row();
            }
        });
}

/// "1920 × 1200 · 1.4 MB" (or "computing…").
fn file_line(s: &Shell, key: crate::export_preview::Key) -> String {
    use crate::export_preview::human_size;
    let Some((w, h)) = s.tab().map(|t| (t.doc.width, t.doc.height)) else {
        return String::new();
    };
    let (sw, sh) = crate::image_export::scaled_size(w, h, s.export.image.scale);
    let size = match &s.export.preview.done {
        Some(d) if d.key == key => match &d.bytes {
            Some(Ok(b)) => s
                .i18n
                .tr_args("exp-file-size", &[("size", human_size(*b).into())]),
            Some(Err(_)) | None => s.i18n.tr("exp-file-unknown"),
        },
        _ => s.i18n.tr("exp-file-calc"),
    };
    format!("{sw} × {sh} px · {size}")
}
