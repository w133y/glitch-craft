//! What every brush tool shares, as in Photoshop: the size, hardness and strength of the
//! brush in hand (sliders, keys, the right-click menu, Alt with the right mouse button on the
//! canvas), straight lines and strokes along an axis with Shift, the round cursor.
use super::chrome::small_slider;
use crate::mask_paint::falloff;
use crate::retouch::{Tones, WarpMode};
use crate::{Shell, Tool, theme};
use eframe::egui::{self, Color32, Pos2, Rect, Stroke, pos2, vec2};

/// What the brush in hand can be told.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Knobs {
    /// The width: document pixels (the pencil on a grid — cells).
    pub size: f32,
    /// 0 — a soft edge, 1 — hard; the pencil has none.
    pub hardness: Option<f32>,
    /// Opacity, strength or exposure, 0–1.
    pub strength: f32,
}

/// The largest brush, document pixels.
const MAX_SIZE: f32 = 1000.0;
/// Liquify moves whole parts of a picture.
const MAX_WARP: f32 = 2000.0;
const MAX_PENCIL: f32 = 64.0;

/// Tools that work with a brush.
pub fn is_brush(t: Tool) -> bool {
    matches!(
        t,
        Tool::Paint
            | Tool::Pencil
            | Tool::Brush
            | Tool::Eraser
            | Tool::Dodge
            | Tool::Burn
            | Tool::Liquify
    )
}

fn max_size(t: Tool) -> f32 {
    match t {
        Tool::Pencil => MAX_PENCIL,
        Tool::Liquify => MAX_WARP,
        _ => MAX_SIZE,
    }
}

impl Shell {
    /// The brush in hand (`None` — not a brush tool).
    pub fn knobs(&self) -> Option<Knobs> {
        let k = |size, hardness, strength| Knobs {
            size,
            hardness: Some(hardness),
            strength,
        };
        Some(match self.tool {
            Tool::Paint => {
                let b = self.paint_brush;
                k(b.size, b.hardness, b.opacity)
            }
            Tool::Pencil => Knobs {
                size: self.pencil.size,
                hardness: None,
                strength: self.pencil.opacity,
            },
            Tool::Brush | Tool::Eraser => {
                let b = self.brush;
                k(b.radius * 2.0, b.hardness, b.flow)
            }
            Tool::Dodge | Tool::Burn => {
                let b = self.tone;
                k(b.size, b.hardness, b.exposure)
            }
            Tool::Liquify => {
                let b = self.warp;
                k(b.size, b.hardness, b.strength)
            }
            _ => return None,
        })
    }

    /// Change the brush in hand.
    pub fn set_knobs(&mut self, k: Knobs) {
        let size = k.size.clamp(1.0, max_size(self.tool));
        let hard = k.hardness.unwrap_or(1.0).clamp(0.0, 1.0);
        let strength = k.strength.clamp(0.01, 1.0);
        match self.tool {
            Tool::Paint => {
                let b = &mut self.paint_brush;
                (b.size, b.hardness, b.opacity) = (size, hard, strength);
            }
            Tool::Pencil => {
                self.pencil.size = size.round();
                self.pencil.opacity = strength;
            }
            Tool::Brush | Tool::Eraser => {
                let b = &mut self.brush;
                (b.radius, b.hardness, b.flow) = (size / 2.0, hard, strength);
            }
            Tool::Dodge | Tool::Burn => {
                let b = &mut self.tone;
                (b.size, b.hardness, b.exposure) = (size, hard, strength);
            }
            Tool::Liquify => {
                let b = &mut self.warp;
                (b.size, b.hardness, b.strength) = (size, hard, strength);
            }
            _ => {}
        }
    }
}

/// `[` and `]`: a smaller / bigger brush; with Shift — softer / harder.
pub fn step(s: &mut Shell, up: bool, hardness: bool) {
    let Some(mut k) = s.knobs() else { return };
    if hardness {
        let Some(h) = &mut k.hardness else { return };
        // To the next quarter.
        let q = *h * 4.0;
        *h = if up {
            (q + 0.01).floor() + 1.0
        } else {
            (q - 0.01).ceil() - 1.0
        } / 4.0;
    } else if s.tool == Tool::Pencil {
        // Whole pixels: always at least one step.
        k.size += if up { 1.0 } else { -1.0 };
    } else {
        // A small brush too gets bigger by at least a pixel.
        k.size = if up {
            (k.size * 1.25).max(k.size + 1.0)
        } else {
            (k.size / 1.25).min(k.size - 1.0)
        };
    }
    s.set_knobs(k);
}

/// Digits: 1 … 9 — 10 … 90 %, 0 — 100 %; two in quick succession — exactly that (4, 5 — 45 %).
pub fn digit(s: &mut Shell, d: u32, now: f64) -> bool {
    let Some(mut k) = s.knobs() else { return false };
    let first = s.digit.take().filter(|(at, _)| now - at < 0.7);
    k.strength = match first {
        Some((_, f)) => (f * 10 + d).max(1) as f32 / 100.0,
        None => {
            s.digit = Some((now, d));
            if d == 0 { 1.0 } else { d as f32 / 10.0 }
        }
    };
    s.set_knobs(k);
    true
}

fn strength_key(t: Tool) -> &'static str {
    match t {
        Tool::Paint | Tool::Pencil => "opt-opacity",
        Tool::Dodge | Tool::Burn => "opt-exposure",
        _ => "opt-flow",
    }
}

/// The size slider: fine for small brushes, up to the largest one.
fn size_slider(ui: &mut egui::Ui, label: String, v: &mut f32, max: f32, unit: &str) {
    ui.label(label);
    ui.spacing_mut().slider_width = 72.0;
    ui.add(
        egui::Slider::new(v, 1.0..=max)
            .logarithmic(max > 100.0)
            .suffix(unit)
            .max_decimals(0),
    );
}

/// Size, hardness and strength of the brush in hand: the options bar and the right-click menu.
pub(super) fn sliders(ui: &mut egui::Ui, s: &mut Shell) {
    let Some(before) = s.knobs() else { return };
    let mut k = before;
    let cells = s.tool == Tool::Pencil && s.pencil_grid && s.pencil_hover.is_some();
    let unit = if cells {
        format!(" {}", s.tr("opt-cells"))
    } else {
        " px".into()
    };
    size_slider(ui, s.tr("opt-size"), &mut k.size, max_size(s.tool), &unit);
    if let Some(h) = &mut k.hardness {
        let mut v = *h * 100.0;
        small_slider(ui, s.tr("opt-hardness"), &mut v, 0.0..=100.0, "%");
        *h = v / 100.0;
    }
    let mut v = k.strength * 100.0;
    small_slider(ui, s.tr(strength_key(s.tool)), &mut v, 1.0..=100.0, "%");
    k.strength = v / 100.0;
    if k != before {
        s.set_knobs(k);
    }
}

/// Dodge, Burn: which tones; Liquify: what it does.
pub(super) fn options(ui: &mut egui::Ui, s: &mut Shell) {
    if s.tool == Tool::Liquify {
        for m in WarpMode::ALL {
            let on = s.warp.mode == m;
            let name = s.tr(m.key());
            let r = ui
                .add(
                    egui::Button::new(warp_icon(m))
                        .selected(on)
                        .min_size(vec2(26.0, 22.0)),
                )
                .on_hover_text(&name);
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
            if r.clicked() {
                s.warp.mode = m;
            }
        }
        ui.separator();
    }
    sliders(ui, s);
    if s.tool == Tool::Liquify {
        let can = s.tab().is_some_and(|t| t.can_reset_warp());
        if ui
            .add_enabled(can, egui::Button::new(s.tr("warp-reset")))
            .on_hover_text(s.tr("warp-reset-tip"))
            .clicked()
        {
            s.with_tab(|t| {
                t.reset_warp();
            });
        }
        super::widgets::info(ui, &s.tr("liquify-hint"));
    } else {
        let mut tones = s.tone.tones;
        egui::ComboBox::from_id_salt("tones")
            .selected_text(s.tr(tones.key()))
            .width(90.0)
            .show_ui(ui, |ui| {
                for t in Tones::ALL {
                    ui.selectable_value(&mut tones, t, s.tr(t.key()));
                }
            });
        s.tone.tones = tones;
        let (label, tip) = (s.tr("opt-protect"), s.tr("opt-protect-tip"));
        ui.checkbox(&mut s.tone.protect, label).on_hover_text(tip);
        super::widgets::info(ui, &s.tr("tone-hint"));
    }
    ui.separator();
}

fn warp_icon(m: WarpMode) -> &'static str {
    use super::icons;
    match m {
        WarpMode::Push => icons::PUSH,
        WarpMode::Twirl => icons::TWIRL,
        WarpMode::Pucker => icons::PUCKER,
        WarpMode::Bloat => icons::BLOAT,
        WarpMode::Restore => icons::RESTORE,
    }
}

/// The brush in the right-click menu of the canvas.
pub(super) fn menu(ui: &mut egui::Ui, s: &mut Shell) {
    ui.set_min_width(230.0);
    ui.scope(|ui| {
        ui.spacing_mut().slider_width = 130.0;
        let Some(before) = s.knobs() else { return };
        let mut k = before;
        egui::Grid::new("brush-menu").num_columns(2).show(ui, |ui| {
            let max = max_size(s.tool);
            ui.label(s.tr("opt-size"));
            ui.add(
                egui::Slider::new(&mut k.size, 1.0..=max)
                    .logarithmic(max > 100.0)
                    .max_decimals(0),
            );
            ui.end_row();
            let pct = |ui: &mut egui::Ui, label: String, v: &mut f32, min: f32| {
                let mut p = *v * 100.0;
                ui.label(label);
                ui.add(
                    egui::Slider::new(&mut p, min..=100.0)
                        .suffix("%")
                        .max_decimals(0),
                );
                *v = p / 100.0;
                ui.end_row();
            };
            if let Some(h) = &mut k.hardness {
                pct(ui, s.tr("opt-hardness"), h, 0.0);
            }
            pct(ui, s.tr(strength_key(s.tool)), &mut k.strength, 1.0);
        });
        if k != before {
            s.set_knobs(k);
        }
    });
    if s.tool == Tool::Liquify {
        ui.separator();
        for m in WarpMode::ALL {
            let text = format!("{}  {}", warp_icon(m), s.tr(m.key()));
            if ui.selectable_label(s.warp.mode == m, text).clicked() {
                s.warp.mode = m;
                ui.close();
            }
        }
    }
    ui.label(
        egui::RichText::new(s.tr("brush-drag-tip"))
            .small()
            .color(theme::TEXT_DIM),
    );
    ui.separator();
    // What the other tools have in this menu.
    ui.menu_button(s.tr("brush-more"), |ui| {
        super::select_menu::canvas_menu(ui, s)
    });
}

/// The brush being changed with the mouse: where the press was and what the brush was then.
#[derive(Clone, Copy, Debug)]
pub struct Resize {
    pub at: Pos2,
    pub start: Knobs,
}

/// Alt and the right button: sideways — the size (the edge follows the pointer), down — harder.
/// Returns whether that is going on.
pub(super) fn resize(ui: &egui::Ui, s: &mut Shell, resp: &egui::Response, zoom: f32) -> bool {
    let (alt, down, origin, pos) = ui.input(|i| {
        (
            i.modifiers.alt,
            i.pointer.secondary_down(),
            i.pointer.press_origin(),
            i.pointer.latest_pos(),
        )
    });
    if alt
        && s.brush_resize.is_none()
        && resp.drag_started_by(egui::PointerButton::Secondary)
        && let (Some(start), Some(at)) = (s.knobs(), origin)
    {
        s.brush_resize = Some(Resize { at, start });
    }
    let Some(d) = s.brush_resize else {
        return false;
    };
    if !down || s.knobs().is_none() {
        s.brush_resize = None;
        return false;
    }
    if let Some(p) = pos {
        let v = p - d.at;
        let mut k = d.start;
        k.size += if s.tool == Tool::Pencil {
            v.x / 8.0
        } else {
            2.0 * v.x / zoom
        };
        // A little way up or down is only an unsteady hand.
        let y = (v.y.abs() - 8.0).max(0.0) * v.y.signum() / 150.0;
        match &mut k.hardness {
            Some(h) => *h += y,
            None => k.strength += y,
        }
        s.set_knobs(k);
    }
    true
}

/// The brush while it is being changed: its shape in red and the numbers beside it.
fn resize_view(s: &Shell, painter: &egui::Painter, zoom: f32) {
    let (Some(d), Some(k)) = (s.brush_resize, s.knobs()) else {
        return;
    };
    let cell = s
        .pencil_hover
        .as_ref()
        .filter(|_| s.tool == Tool::Pencil && s.pencil_grid)
        .map_or(1.0, |g| g.0.cell.0 as f32);
    let r = (k.size * cell / 2.0 * zoom).max(1.0);
    let red = |a: f32| Color32::from_rgba_unmultiplied(235, 40, 40, (a * 150.0) as u8);
    if s.tool == Tool::Pencil {
        painter.rect_filled(
            Rect::from_center_size(d.at, vec2(r, r) * 2.0),
            0.0,
            red(1.0),
        );
    } else {
        // Rings from the centre out, as strong as the brush is there.
        let (rings, sides) = (24u32, 72u32);
        let hard = k.hardness.unwrap_or(1.0);
        let mut m = egui::Mesh::default();
        m.colored_vertex(d.at, red(1.0));
        for i in 1..=rings {
            let t = i as f32 / rings as f32;
            for j in 0..sides {
                let a = j as f32 / sides as f32 * std::f32::consts::TAU;
                let v = if i == rings {
                    falloff(0.999, hard)
                } else {
                    falloff(t, hard)
                };
                m.colored_vertex(d.at + vec2(a.cos(), a.sin()) * (t * r), red(v));
            }
        }
        let at = |i: u32, j: u32| 1 + (i - 1) * sides + j % sides;
        for j in 0..sides {
            m.add_triangle(0, at(1, j), at(1, j + 1));
            for i in 1..rings {
                m.add_triangle(at(i, j), at(i + 1, j), at(i + 1, j + 1));
                m.add_triangle(at(i, j), at(i + 1, j + 1), at(i, j + 1));
            }
        }
        painter.add(egui::Shape::mesh(m));
        outline(painter, d.at, r);
    }
    let mut lines = vec![format!("{}: {:.0}", s.tr("opt-size"), k.size)];
    match k.hardness {
        Some(h) => lines.push(format!("{}: {:.0}%", s.tr("opt-hardness"), h * 100.0)),
        None => lines.push(format!(
            "{}: {:.0}%",
            s.tr(strength_key(s.tool)),
            k.strength * 100.0
        )),
    }
    let p = d.at + vec2(r.min(220.0), -28.0);
    super::tools::hud(painter, p, lines.join("\n"));
}

/// A thin circle that shows on any picture.
fn outline(painter: &egui::Painter, p: Pos2, r: f32) {
    painter.circle_stroke(p, r, Stroke::new(2.0, Color32::BLACK));
    painter.circle_stroke(p, r, Stroke::new(1.0, Color32::WHITE));
}

/// The round brush under the pointer: its edge and, for a soft one, where it is still full.
/// A brush too small to see gets a cross.
pub(super) fn circle(painter: &egui::Painter, p: Pos2, r: f32, hardness: f32, center: bool) {
    outline(painter, p, r.max(1.0));
    if hardness < 0.95 && r * hardness > 2.0 {
        painter.circle_stroke(p, r * hardness, Stroke::new(1.0, theme::TEXT_DIM));
    }
    let tiny = r < 3.0;
    if tiny || center {
        let (from, to) = if tiny { (5.0, 10.0) } else { (0.0, 4.0) };
        for d in [
            vec2(1.0, 0.0),
            vec2(-1.0, 0.0),
            vec2(0.0, 1.0),
            vec2(0.0, -1.0),
        ] {
            let line = [p + d * from, p + d * to];
            painter.line_segment(line, Stroke::new(3.0, Color32::from_black_alpha(150)));
            painter.line_segment(line, Stroke::new(1.0, Color32::WHITE));
        }
    }
}

/// The cursor of a round brush, and the brush being changed. Returns whether the mouse arrow
/// is replaced.
pub(super) fn cursor(s: &Shell, painter: &egui::Painter, p: Option<Pos2>, zoom: f32) -> bool {
    if s.brush_resize.is_some() {
        resize_view(s, painter, zoom);
        return true;
    }
    let (Some(p), Some(k)) = (p, s.knobs()) else {
        return false;
    };
    if s.tool == Tool::Pencil {
        return false;
    }
    let r = k.size / 2.0 * zoom;
    let warp = s.tool == Tool::Liquify;
    circle(painter, p, r, k.hardness.unwrap_or(1.0), warp);
    true
}

/// The straight line a click with Shift would draw: from the end of the last stroke.
pub(super) fn line_hint(
    ui: &egui::Ui,
    s: &Shell,
    painter: &egui::Painter,
    p: Pos2,
    r: Rect,
    z: f32,
) {
    let shift = ui.input(|i| i.modifiers.shift && !i.pointer.primary_down());
    if let Some(a) = s.tab().and_then(|t| t.last_dab).filter(|_| shift) {
        let a = pos2(r.min.x + a[0] * z, r.min.y + a[1] * z);
        painter.line_segment([a, p], Stroke::new(3.0, Color32::from_black_alpha(110)));
        painter.line_segment([a, p], Stroke::new(1.0, Color32::from_white_alpha(200)));
    }
}

/// A stroke going on: where Shift caught it and along which axis it goes since.
#[derive(Clone, Copy, Debug, Default)]
pub struct Axis {
    from: Option<[f32; 2]>,
    /// 0 — across, 1 — down.
    axis: Option<usize>,
}

/// Where the pointer has been since the last frame, from the press if it was in this frame and
/// up to the release. On a heavy picture frames are rare: by the last place alone a fast
/// curve would be painted as straight pieces.
pub(super) fn trail(ui: &egui::Ui) -> Vec<Pos2> {
    use egui::{Event, PointerButton::Primary};
    ui.input(|i| {
        let press = |e: &Event| {
            matches!(e, Event::PointerButton { button, pressed, .. } if *button == Primary && *pressed)
        };
        let from = i.events.iter().rposition(press).unwrap_or(0);
        let mut out = Vec::new();
        for e in &i.events[from..] {
            match e {
                Event::PointerMoved(p) => out.push(*p),
                Event::PointerButton {
                    pos,
                    button: Primary,
                    pressed,
                    ..
                } => {
                    out.push(*pos);
                    if !pressed {
                        break;
                    }
                }
                _ => {}
            }
        }
        if out.is_empty() {
            out.extend(i.pointer.latest_pos());
        }
        out
    })
}

/// Whether a brush paints on the canvas in this frame, and whether its stroke starts now.
pub(super) fn painting(ui: &egui::Ui, s: &Shell, resp: &egui::Response) -> Option<bool> {
    let (down, pressed, released) = ui.input(|i| {
        let p = &i.pointer;
        (p.primary_down(), p.primary_pressed(), p.primary_released())
    });
    let going = s.tab().is_some_and(|t| t.stroking());
    let held = resp.is_pointer_button_down_on() && down;
    // The frame with the release has the last points of the stroke, or the whole click.
    let last = released && (going || (pressed && resp.contains_pointer()));
    (held || last).then_some(!going)
}

/// The points to paint in this frame (see [`points`]).
pub(super) fn stroke_points(
    ui: &egui::Ui,
    s: &mut Shell,
    start: bool,
    r: Rect,
    zoom: f32,
) -> Vec<[f32; 2]> {
    let shift = ui.input(|i| i.modifiers.shift);
    let mut out = Vec::new();
    for (k, p) in trail(ui).into_iter().enumerate() {
        let q = [(p.x - r.min.x) / zoom, (p.y - r.min.y) / zoom];
        out.extend(points(s, q, shift, start && k == 0, zoom));
    }
    out
}

/// The points to paint for the pointer at `q`. `start` — the stroke begins now: with Shift it
/// goes straight from the end of the last one. Later Shift keeps it to one axis.
fn points(s: &mut Shell, q: [f32; 2], shift: bool, start: bool, zoom: f32) -> Vec<[f32; 2]> {
    let last = s.tab().and_then(|t| t.last_dab);
    let out = if start {
        s.stroke_axis = Axis {
            from: shift.then_some(q),
            axis: None,
        };
        match last.filter(|_| shift) {
            Some(a) => vec![a, q],
            None => vec![q],
        }
    } else if !shift {
        s.stroke_axis = Axis::default();
        vec![q]
    } else {
        let st = &mut s.stroke_axis;
        let from = *st.from.get_or_insert(last.unwrap_or(q));
        let d = [q[0] - from[0], q[1] - from[1]];
        if st.axis.is_none() && d[0].hypot(d[1]) * zoom >= 4.0 {
            st.axis = Some(usize::from(d[1].abs() > d[0].abs()));
        }
        match st.axis {
            Some(0) => vec![[q[0], from[1]]],
            Some(_) => vec![[from[0], q[1]]],
            None => Vec::new(),
        }
    };
    if !start && out.last() == last.as_ref() {
        // The pointer stands still: nothing new, and no reason to render again.
        return Vec::new();
    }
    if let (Some(&p), Some(t)) = (out.last(), s.tab_mut()) {
        t.last_dab = Some(p);
    }
    out
}

/// Dodge, Burn and Liquify on the canvas; `alt` — the other way (lighter ↔ darker).
pub(super) fn retouch(ui: &egui::Ui, s: &mut Shell, start: bool, r: Rect, zoom: f32) {
    let (m, dt, pressed) = ui.input(|i| {
        (
            i.modifiers,
            i.stable_dt.min(0.1),
            i.pointer.primary_pressed(),
        )
    });
    if start {
        // A refused stroke is explained once, not in every frame of the press.
        if !pressed && s.retouch_refused {
            return;
        }
        let (tool, tone, warp) = (s.tool, s.tone, s.warp);
        let Some(t) = s.tab_mut() else { return };
        let ok = match tool {
            Tool::Liquify => t.begin_warp(warp, m.alt),
            _ => t.begin_tone(tone, (tool == Tool::Dodge) != m.alt),
        };
        s.retouch_refused = ok.is_err();
        if let Err(key) = ok {
            let msg = s.tr(key);
            s.notify(msg, true);
            return;
        }
        say_target(s);
    }
    let mut pts = stroke_points(ui, s, start, r, zoom);
    let holds = s.tool == Tool::Liquify && s.warp.mode.holds();
    if pts.is_empty() && holds {
        // These go on while the button is held still.
        pts.extend(s.tab().and_then(|t| t.last_dab));
    }
    let n = pts.len().max(1) as f32;
    s.with_tab(|t| {
        for p in pts {
            t.retouch_to(p, dt / n);
        }
    });
    if holds {
        ui.ctx().request_repaint();
    }
}

/// When the pixels being changed are not of the selected layer, say whose they are (once).
fn say_target(s: &mut Shell) {
    use crate::retouch::Pixels;
    let Some(t) = s.tab() else { return };
    let Ok(on) = t.retouch_target() else { return };
    let now = (t.uid, on);
    let named = match on {
        Pixels::Source => t.selected.is_some().then(|| s.tr("msg-retouch-photo")),
        Pixels::Layer(id) if t.selected != Some(id) => t
            .doc
            .find(id)
            .map(|l| s.tr1("msg-retouch-layer", "name", l.name.clone())),
        Pixels::Layer(_) => None,
    };
    if let Some(text) = named
        && s.retouch_said != Some(now)
    {
        s.notify(text, false);
    }
    s.retouch_said = Some(now);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::DocTab;
    use gc_core::{Document, Image};

    fn shell(tool: Tool) -> Shell {
        let mut s = Shell::new(None, None);
        s.add_tab(DocTab::new(Document::new(Image::new(200, 100)), "t"));
        s.tool = tool;
        s
    }

    #[test]
    fn every_brush_tool_has_its_own_size_and_the_rest_have_none() {
        for t in Tool::ALL {
            let mut s = shell(t);
            assert_eq!(s.knobs().is_some(), is_brush(t), "{t:?}");
            let Some(mut k) = s.knobs() else { continue };
            k.size = 37.0;
            k.hardness = k.hardness.map(|_| 0.25);
            k.strength = 0.6;
            s.set_knobs(k);
            assert_eq!(s.knobs(), Some(k), "{t:?}");
            k.size = 1e6;
            s.set_knobs(k);
            assert_eq!(s.knobs().unwrap().size, max_size(t));
        }
    }

    #[test]
    fn brackets_and_digits() {
        let mut s = shell(Tool::Paint);
        s.paint_brush.size = 2.0;
        step(&mut s, true, false);
        assert_eq!(s.paint_brush.size, 3.0);
        step(&mut s, false, false);
        step(&mut s, false, false);
        step(&mut s, false, false);
        assert_eq!(s.paint_brush.size, 1.0, "no smaller than a pixel");
        s.paint_brush.hardness = 0.7;
        step(&mut s, true, true);
        assert_eq!(s.paint_brush.hardness, 0.75);
        step(&mut s, true, true);
        step(&mut s, true, true);
        assert_eq!(s.paint_brush.hardness, 1.0);
        step(&mut s, false, true);
        assert_eq!(s.paint_brush.hardness, 0.75);
        assert!(digit(&mut s, 4, 10.0));
        assert_eq!(s.paint_brush.opacity, 0.4);
        assert!(digit(&mut s, 5, 10.3));
        assert_eq!(s.paint_brush.opacity, 0.45);
        assert!(digit(&mut s, 0, 10.5));
        assert_eq!(s.paint_brush.opacity, 1.0);
        assert!(digit(&mut s, 7, 20.0));
        assert_eq!(s.paint_brush.opacity, 0.7);
        s.tool = Tool::Move;
        assert!(!digit(&mut s, 7, 20.0), "the layer's opacity then");
    }

    #[test]
    fn shift_goes_straight_and_keeps_to_an_axis() {
        let mut s = shell(Tool::Paint);
        // Nothing painted yet: a point like any other.
        assert_eq!(
            points(&mut s, [10.0, 10.0], true, true, 1.0),
            [[10.0, 10.0]]
        );
        // A click with Shift: a line from there.
        assert_eq!(
            points(&mut s, [90.0, 40.0], true, true, 1.0),
            [[10.0, 10.0], [90.0, 40.0]]
        );
        // Going on with Shift: across or down, by the first few pixels.
        assert!(points(&mut s, [92.0, 41.0], true, false, 1.0).is_empty());
        assert_eq!(
            points(&mut s, [99.0, 43.0], true, false, 1.0),
            [[99.0, 40.0]]
        );
        // Straight down: the line stands still, so there is nothing new to paint.
        assert!(points(&mut s, [99.0, 80.0], true, false, 1.0).is_empty());
        // Shift let go: freely again.
        assert_eq!(
            points(&mut s, [99.0, 80.0], false, false, 1.0),
            [[99.0, 80.0]]
        );
        assert_eq!(s.tab().unwrap().last_dab, Some([99.0, 80.0]));
    }
}
