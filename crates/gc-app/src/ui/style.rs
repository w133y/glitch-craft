//! The "Layer style" window: on the left — "Blending options" and the components with checkboxes, on the right —
//! the selected one's parameters. Changes are visible on the canvas right away (without history); "OK" — one
//! "Layer style" step, "Cancel" — restore the layer as it was.
use super::icons;
use super::widgets::{self, grid};
use crate::Shell;
use crate::i18n::I18n;
use crate::theme;
use eframe::egui::{self, RichText, vec2};
use gc_core::style::{GlowSource, LayerStyle, PARTS, Shadow, StrokePosition};
use gc_core::{BlendMode, Fill, Layer, LayerId};
use gc_palette::Rgb;

/// The open window: the layer, its state before opening, the selected item on the left.
pub struct StyleDialog {
    pub id: LayerId,
    before: Layer,
    /// `""` — "Blending options", otherwise a name from `PARTS`.
    pub part: &'static str,
}

impl Shell {
    /// Open the style window for layer `id` (a locked one — an explanation).
    pub fn open_style(&mut self, id: LayerId, part: &'static str) {
        let Some(t) = self.tab_mut() else { return };
        if t.check_locked(id) {
            return;
        }
        t.commit_edit();
        let Some(before) = t.doc.find(id).cloned() else {
            return;
        };
        self.style_dialog = Some(StyleDialog { id, before, part });
    }

    pub fn open_style_selected(&mut self) {
        if let Some(id) = self.tab().and_then(|t| t.selected) {
            self.open_style(id, "");
        }
    }
}

pub fn part_key(part: &str) -> String {
    if part.is_empty() {
        "style-blending".into()
    } else {
        format!("style-{part}")
    }
}

/// A round angle handle: dragging sets the direction (degrees, 90 — up).
fn angle_knob(ui: &mut egui::Ui, angle: &mut f32) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(34.0, 34.0), egui::Sense::click_and_drag());
    let c = rect.center();
    let r = rect.width() / 2.0 - 2.0;
    let mut changed = false;
    if (resp.dragged() || resp.clicked())
        && let Some(p) = resp.interact_pointer_pos()
    {
        let d = p - c;
        if d.length() > 2.0 {
            let mut a = (-d.y).atan2(d.x).to_degrees();
            if ui.input(|i| i.modifiers.shift) {
                a = (a / 15.0).round() * 15.0;
            }
            *angle = a.round();
            changed = true;
        }
    }
    let p = ui.painter();
    p.circle(c, r, theme::CANVAS, egui::Stroke::new(1.0, theme::BORDER));
    let (s, co) = angle.to_radians().sin_cos();
    let tip = c + vec2(co, -s) * (r - 3.0);
    p.line_segment([c, tip], egui::Stroke::new(2.0, theme::ACCENT));
    p.circle_filled(tip, 3.0, theme::ACCENT);
    changed
}

fn pct(ui: &mut egui::Ui, label: &str, v: &mut f32, default: f32) {
    let mut x = *v * 100.0;
    widgets::slider_d(ui, label, &mut x, 0.0..=100.0, 1.0, default * 100.0);
    *v = x / 100.0;
}

fn blend_row(ui: &mut egui::Ui, t: &I18n, id: &str, b: &mut BlendMode) {
    ui.label(t.tr("style-blend"));
    widgets::blend_combo(ui, ("style-blend", id), t, b);
    ui.end_row();
}

fn angle_row(ui: &mut egui::Ui, t: &I18n, a: &mut f32) {
    ui.label(t.tr("style-angle"));
    ui.horizontal(|ui| {
        angle_knob(ui, a);
        ui.add(egui::DragValue::new(a).range(-180.0..=180.0).suffix("°"));
    });
    ui.end_row();
}

fn shadow_ui(ui: &mut egui::Ui, t: &I18n, id: &str, sh: &mut Shadow, inner: bool) {
    let d = if inner {
        LayerStyle::default().inner_shadow
    } else {
        Shadow::default()
    };
    grid(ui, ("style-grid", id), |ui| {
        blend_row(ui, t, id, &mut sh.blend);
        widgets::color(ui, &t.tr("style-color"), &mut sh.color);
        pct(ui, &t.tr("style-opacity"), &mut sh.opacity, d.opacity);
        angle_row(ui, t, &mut sh.angle);
        widgets::slider_d(
            ui,
            &t.tr("style-distance"),
            &mut sh.distance,
            0.0..=200.0,
            1.0,
            d.distance,
        );
        pct(
            ui,
            &t.tr(if inner { "style-choke" } else { "style-spread" }),
            &mut sh.spread,
            0.0,
        );
        widgets::slider_d(
            ui,
            &t.tr("style-size"),
            &mut sh.size,
            0.0..=200.0,
            1.0,
            d.size,
        );
        pct(ui, &t.tr("style-noise"), &mut sh.noise, 0.0);
    });
}

fn glow_ui(ui: &mut egui::Ui, t: &I18n, id: &str, g: &mut gc_core::style::Glow, inner: bool) {
    let d = gc_core::style::Glow::default();
    grid(ui, ("style-grid", id), |ui| {
        blend_row(ui, t, id, &mut g.blend);
        pct(ui, &t.tr("style-opacity"), &mut g.opacity, d.opacity);
        pct(
            ui,
            &t.tr(if inner { "style-choke" } else { "style-spread" }),
            &mut g.spread,
            0.0,
        );
        widgets::slider_d(
            ui,
            &t.tr("style-size"),
            &mut g.size,
            0.0..=250.0,
            1.0,
            d.size,
        );
        if inner {
            ui.label(t.tr("style-source"));
            ui.horizontal(|ui| {
                for (s, k) in [
                    (GlowSource::Edge, "style-source-edge"),
                    (GlowSource::Center, "style-source-center"),
                ] {
                    if ui.selectable_label(g.source == s, t.tr(k)).clicked() {
                        g.source = s;
                    }
                }
            });
            ui.end_row();
        }
    });
    super::text::fill_ui(ui, t, ("style-fill", id), &mut g.fill);
}

fn color_row(
    ui: &mut egui::Ui,
    label: &str,
    c: &mut Rgb,
    blend: &mut BlendMode,
    op: &mut f32,
    t: &I18n,
    id: &str,
) {
    ui.label(label);
    ui.horizontal(|ui| {
        let mut a = [c.0, c.1, c.2];
        if super::color_picker::edit_srgb(ui, &mut a).changed() {
            *c = Rgb(a[0], a[1], a[2]);
        }
        ui.scope(|ui| {
            ui.set_max_width(120.0);
            widgets::blend_combo(ui, ("style-blend", id), t, blend);
        });
    });
    ui.end_row();
    pct(ui, &t.tr("style-opacity"), op, 0.75);
}

/// The parameters of component `part`. `full` — the layer covers the whole picture, so
/// nothing outside its edge can be seen.
fn part_ui(
    ui: &mut egui::Ui,
    t: &I18n,
    part: &str,
    st: &mut LayerStyle,
    layer: &mut (BlendMode, f32),
    full: bool,
) {
    match part {
        "" => {
            grid(ui, "style-blending", |ui| {
                blend_row(ui, t, "layer", &mut layer.0);
                pct(ui, &t.tr("style-opacity"), &mut layer.1, 1.0);
                pct(ui, &t.tr("style-fill-opacity"), &mut st.fill_opacity, 1.0);
            });
            ui.add_space(6.0);
            ui.label(
                RichText::new(t.tr("style-blending-hint"))
                    .small()
                    .color(theme::TEXT_DIM),
            );
        }
        "shadow" => shadow_ui(ui, t, part, &mut st.shadow, false),
        "inner-shadow" => shadow_ui(ui, t, part, &mut st.inner_shadow, true),
        "outer-glow" => glow_ui(ui, t, part, &mut st.outer_glow, false),
        "inner-glow" => glow_ui(ui, t, part, &mut st.inner_glow, true),
        "stroke" => {
            let s = &mut st.stroke;
            grid(ui, ("style-grid", part), |ui| {
                widgets::slider_d(ui, &t.tr("style-size"), &mut s.size, 1.0..=100.0, 1.0, 4.0);
                ui.label(t.tr("style-position"));
                ui.horizontal(|ui| {
                    for p in StrokePosition::ALL {
                        let k = match p {
                            StrokePosition::Outside => "style-pos-outside",
                            StrokePosition::Center => "style-pos-center",
                            StrokePosition::Inside => "style-pos-inside",
                        };
                        if ui.selectable_label(s.position == p, t.tr(k)).clicked() {
                            s.position = p;
                        }
                    }
                });
                ui.end_row();
                blend_row(ui, t, part, &mut s.blend);
                pct(ui, &t.tr("style-opacity"), &mut s.opacity, 1.0);
            });
            if full && s.position == StrokePosition::Outside {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(t.tr("style-stroke-offcanvas"))
                            .small()
                            .color(theme::WARN),
                    );
                    if ui.small_button(t.tr("style-pos-inside")).clicked() {
                        s.position = StrokePosition::Inside;
                    }
                });
            }
            super::text::fill_ui(ui, t, ("style-fill", part), &mut s.fill);
        }
        "color-overlay" => {
            let c = &mut st.color_overlay;
            grid(ui, ("style-grid", part), |ui| {
                blend_row(ui, t, part, &mut c.blend);
                widgets::color(ui, &t.tr("style-color"), &mut c.color);
                pct(ui, &t.tr("style-opacity"), &mut c.opacity, 1.0);
            });
        }
        "gradient-overlay" => {
            let g = &mut st.gradient_overlay;
            grid(ui, ("style-grid", part), |ui| {
                blend_row(ui, t, part, &mut g.blend);
                pct(ui, &t.tr("style-opacity"), &mut g.opacity, 1.0);
                let mut sc = g.scale * 100.0;
                widgets::slider_d(ui, &t.tr("style-scale"), &mut sc, 10.0..=400.0, 1.0, 100.0);
                g.scale = sc / 100.0;
            });
            let mut f = Fill::Gradient {
                stops: g.stops.clone(),
                angle: g.angle,
                radial: g.radial,
            };
            super::text::fill_ui(ui, t, ("style-fill", part), &mut f);
            match f {
                Fill::Gradient {
                    stops,
                    angle,
                    radial,
                } => (g.stops, g.angle, g.radial) = (stops, angle, radial),
                Fill::Solid { color } => g.stops = vec![(0.0, color), (1.0, color)],
            }
        }
        "bevel" => {
            let b = &mut st.bevel;
            let d = gc_core::style::Bevel::default();
            grid(ui, ("style-grid", part), |ui| {
                ui.label(t.tr("style-direction"));
                ui.horizontal(|ui| {
                    for (up, k) in [(true, "style-up"), (false, "style-down")] {
                        if ui.selectable_label(b.up == up, t.tr(k)).clicked() {
                            b.up = up;
                        }
                    }
                });
                ui.end_row();
                let mut depth = b.depth * 100.0;
                widgets::slider_d(
                    ui,
                    &t.tr("style-depth"),
                    &mut depth,
                    1.0..=1000.0,
                    1.0,
                    100.0,
                );
                b.depth = depth / 100.0;
                widgets::slider_d(
                    ui,
                    &t.tr("style-size"),
                    &mut b.size,
                    1.0..=100.0,
                    1.0,
                    d.size,
                );
                widgets::slider_d(
                    ui,
                    &t.tr("style-soften"),
                    &mut b.soften,
                    0.0..=40.0,
                    1.0,
                    0.0,
                );
                angle_row(ui, t, &mut b.angle);
                widgets::slider_d(
                    ui,
                    &t.tr("style-altitude"),
                    &mut b.altitude,
                    0.0..=90.0,
                    1.0,
                    d.altitude,
                );
                color_row(
                    ui,
                    &t.tr("style-highlight"),
                    &mut b.highlight,
                    &mut b.highlight_blend,
                    &mut b.highlight_opacity,
                    t,
                    "bevel-hi",
                );
                color_row(
                    ui,
                    &t.tr("style-bevel-shadow"),
                    &mut b.shadow,
                    &mut b.shadow_blend,
                    &mut b.shadow_opacity,
                    t,
                    "bevel-lo",
                );
            });
        }
        "glitch" => {
            let g = &mut st.glitch;
            grid(ui, ("style-grid", part), |ui| {
                blend_row(ui, t, part, &mut g.blend);
                pct(ui, &t.tr("style-opacity"), &mut g.opacity, 0.9);
                widgets::slider_d(
                    ui,
                    &t.tr("style-distance"),
                    &mut g.distance,
                    0.0..=100.0,
                    1.0,
                    6.0,
                );
                let mut n = g.slices as f32;
                widgets::slider_d(ui, &t.tr("style-slices"), &mut n, 0.0..=32.0, 1.0, 6.0);
                g.slices = n as u32;
                ui.label(t.tr("style-seed"));
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut g.seed));
                    if ui.button(icons::DICE).clicked() {
                        g.seed = crate::random::fresh_seed();
                    }
                });
                ui.end_row();
            });
        }
        _ => {}
    }
}

/// The layer's shape covers the whole `w × h` picture (a colour layer, a full-frame shape).
fn covers_picture(l: &Layer, w: u32, h: u32) -> bool {
    let gc_core::LayerKind::Path(p) = &l.kind else {
        return false;
    };
    if p.fill.is_none() || !p.closed {
        return false;
    }
    let line = p.polyline();
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for q in &line {
        lo = [lo[0].min(q[0]), lo[1].min(q[1])];
        hi = [hi[0].max(q[0]), hi[1].max(q[1])];
    }
    !line.is_empty()
        && lo[0] <= 0.5
        && lo[1] <= 0.5
        && hi[0] >= w as f32 - 0.5
        && hi[1] >= h as f32 - 0.5
}

/// What was pressed at the bottom of the window.
#[derive(PartialEq)]
enum Close {
    Ok,
    Cancel,
}

pub fn window(ctx: &egui::Context, s: &mut Shell) {
    let Some(dlg) = &s.style_dialog else { return };
    let id = dlg.id;
    let current = s.tab().and_then(|t| t.doc.find(id)).cloned();
    let Some(layer) = current else {
        s.style_dialog = None;
        return;
    };
    let mut part = dlg.part;
    let mut st = layer.style.as_deref().cloned().unwrap_or_default();
    let mut lo = (layer.blend, layer.opacity);
    let full = s
        .tab()
        .is_some_and(|tb| covers_picture(&layer, tb.doc.width, tb.doc.height));
    let mut close = None;
    let mut open = true;
    let mut save = false;
    let mut load = false;
    let t = &s.i18n;
    egui::Window::new(t.tr("style-title"))
        .id(egui::Id::unique("style-window"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center())
        .show(ctx, |ui| {
            ui.horizontal_top(|ui| {
                // The component list.
                ui.vertical(|ui| {
                    ui.set_width(180.0);
                    if ui
                        .add(egui::Button::selectable(
                            part.is_empty(),
                            t.tr("style-blending"),
                        ))
                        .clicked()
                    {
                        part = "";
                    }
                    ui.separator();
                    for p in PARTS {
                        ui.horizontal(|ui| {
                            let mut on = st.part_enabled(p);
                            if ui.checkbox(&mut on, "").changed() {
                                st.set_part_enabled(p, on);
                            }
                            let r = ui.add(egui::Button::selectable(part == p, t.tr(&part_key(p))));
                            if r.clicked() {
                                part = p;
                                st.set_part_enabled(p, true);
                            }
                        });
                    }
                });
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.set_width(380.0);
                    ui.label(RichText::new(t.tr(&part_key(part))).strong().size(15.0));
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical()
                        .max_height(360.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            part_ui(ui, t, part, &mut st, &mut lo, full);
                        });
                });
            });
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button(t.tr("style-reset")).clicked() {
                    st = LayerStyle::default();
                }
                save = ui.button(t.tr("style-save")).clicked();
                load = ui.button(t.tr("style-load")).clicked();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(t.tr("style-cancel")).clicked() {
                        close = Some(Close::Cancel);
                    }
                    if ui
                        .button(RichText::new(t.tr("style-ok")).strong())
                        .clicked()
                    {
                        close = Some(Close::Ok);
                    }
                });
            });
        });
    if !open {
        close = Some(Close::Cancel);
    }
    if let Some(d) = &mut s.style_dialog {
        d.part = part;
    }
    if load && let Some(loaded) = load_style(s) {
        st = loaded;
    }
    let style = st.is_active().then(|| Box::new(st.clone()));
    s.with_tab(|t| {
        t.set_style_live(id, lo.0, lo.1, style);
    });
    if save {
        save_style(s, &st);
    }
    match close {
        Some(Close::Ok) => {
            let dlg = s.style_dialog.take().expect("open");
            s.with_tab(|t| {
                t.commit_style(dlg.before);
            });
        }
        Some(Close::Cancel) => {
            let dlg = s.style_dialog.take().expect("open");
            let b = dlg.before;
            s.with_tab(|t| {
                t.set_style_live(id, b.blend, b.opacity, b.style);
            });
        }
        None => {}
    }
}

fn save_style(s: &mut Shell, st: &LayerStyle) {
    let Ok(json) = serde_json::to_string_pretty(st) else {
        return;
    };
    let Some(path) = rfd::FileDialog::new()
        .add_filter(s.tr("dlg-style"), &["gcstyle"])
        .set_file_name("style.gcstyle")
        .save_file()
    else {
        return;
    };
    match std::fs::write(&path, json) {
        Ok(()) => {
            let m = s.tr1("msg-saved", "file", path.display().to_string());
            s.notify(m, false);
        }
        Err(e) => {
            let m = s.i18n.tr_args(
                "msg-save-failed",
                &[
                    ("file", path.display().to_string().into()),
                    ("err", e.to_string().into()),
                ],
            );
            s.notify(m, true);
        }
    }
}

fn load_style(s: &mut Shell) -> Option<LayerStyle> {
    let path = rfd::FileDialog::new()
        .add_filter(s.tr("dlg-style"), &["gcstyle", "json"])
        .pick_file()?;
    let loaded = std::fs::read_to_string(&path)
        .map_err(|e| e.to_string())
        .and_then(|txt| serde_json::from_str::<LayerStyle>(&txt).map_err(|e| e.to_string()));
    match loaded {
        Ok(mut st) => {
            st.sanitize();
            Some(st)
        }
        Err(e) => {
            let name = path.display().to_string();
            let m = s.i18n.tr_args(
                "msg-open-failed",
                &[("file", name.into()), ("err", e.into())],
            );
            s.notify(m, true);
            None
        }
    }
}
