//! A colour picker drawn in place, without a popup: a saturation × brightness square, a hue
//! strip, a preview, the hex code and R / G / B fields. HSV is taken over the sRGB values (as in
//! image editors), and the hue is kept while the colour is grey, so dragging through white or
//! black does not lose it.
use crate::theme;
use eframe::egui::{self, Color32, Mesh, Pos2, Rect, Sense, Stroke, StrokeKind, vec2};
use gc_palette::Rgb;

/// The picker's memory between frames.
#[derive(Clone)]
struct State {
    /// Hue 0–1, saturation 0–1, value 0–1.
    hsv: [f32; 3],
    /// The colour the HSV above stands for; another one came from outside — recompute.
    rgb: Rgb,
    /// The hex field while it is being typed in.
    hex: String,
}

pub fn hsv_to_rgb([h, s, v]: [f32; 3]) -> [f32; 3] {
    let h = (h.rem_euclid(1.0)) * 6.0;
    let i = h.floor();
    let f = h - i;
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - s * f), v * (1.0 - s * (1.0 - f)));
    match i as i32 % 6 {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    }
}

pub fn rgb_to_hsv([r, g, b]: [f32; 3]) -> [f32; 3] {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d <= 0.0 {
        0.0
    } else if max == r {
        ((g - b) / d).rem_euclid(6.0) / 6.0
    } else if max == g {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    let s = if max <= 0.0 { 0.0 } else { d / max };
    [h, s, max]
}

fn to_rgb(hsv: [f32; 3]) -> Rgb {
    let [r, g, b] = hsv_to_rgb(hsv).map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
    Rgb(r, g, b)
}

fn c32(hsv: [f32; 3]) -> Color32 {
    let c = to_rgb(hsv);
    Color32::from_rgb(c.0, c.1, c.2)
}

/// The HSV for `c`: the hue (and saturation for black) of `old` stay when `c` has none.
fn hsv_for(c: Rgb, old: Option<[f32; 3]>) -> [f32; 3] {
    let mut hsv = rgb_to_hsv(c.to_f32());
    if let Some(o) = old {
        if hsv[1] <= 0.0 || hsv[2] <= 0.0 {
            hsv[0] = o[0];
        }
        if hsv[2] <= 0.0 {
            hsv[1] = o[1];
        }
    }
    hsv
}

/// A quad grid over `r`, coloured by `color(u, v)` with u, v 0–1.
fn gradient_mesh(r: Rect, nx: usize, ny: usize, color: impl Fn(f32, f32) -> Color32) -> Mesh {
    let mut m = Mesh::default();
    for j in 0..=ny {
        for i in 0..=nx {
            let (u, v) = (i as f32 / nx as f32, j as f32 / ny as f32);
            m.colored_vertex(
                Pos2::new(r.left() + r.width() * u, r.top() + r.height() * v),
                color(u, v),
            );
        }
    }
    let row = (nx + 1) as u32;
    for j in 0..ny as u32 {
        for i in 0..nx as u32 {
            let a = j * row + i;
            m.add_triangle(a, a + 1, a + row);
            m.add_triangle(a + 1, a + row + 1, a + row);
        }
    }
    m
}

/// A ring marker readable on light and dark colours.
fn marker(p: &egui::Painter, at: Pos2, r: f32) {
    p.circle_stroke(at, r + 1.0, Stroke::new(1.0, Color32::BLACK));
    p.circle_stroke(at, r, Stroke::new(2.0, Color32::WHITE));
}

/// The picker for `c`. `id` keeps its state; `true` — the colour was changed.
pub fn picker(ui: &mut egui::Ui, id: egui::Id, c: &mut Rgb) -> bool {
    let old: Option<State> = ui.data(|d| d.get_temp(id));
    let mut st = match old {
        Some(s) if s.rgb == *c => s,
        o => State {
            hsv: hsv_for(*c, o.map(|s| s.hsv)),
            rgb: *c,
            hex: c.to_hex(),
        },
    };
    let mut changed = false;
    // A colour typed as hex or numbers is kept exactly (not through HSV).
    let mut exact = None;
    let side = 156.0;
    ui.horizontal_top(|ui| {
        // Saturation (across) × brightness (up).
        let (r, resp) = ui.allocate_exact_size(vec2(side, side), Sense::click_and_drag());
        if (resp.dragged() || resp.clicked() || resp.is_pointer_button_down_on())
            && let Some(p) = resp.interact_pointer_pos()
        {
            let s = ((p.x - r.left()) / r.width()).clamp(0.0, 1.0);
            let v = 1.0 - ((p.y - r.top()) / r.height()).clamp(0.0, 1.0);
            if [s, v] != [st.hsv[1], st.hsv[2]] {
                st.hsv = [st.hsv[0], s, v];
                changed = true;
            }
        }
        let h = st.hsv[0];
        let painter = ui.painter_at(r.expand(4.0));
        painter.add(gradient_mesh(r, 16, 16, |u, v| c32([h, u, 1.0 - v])));
        painter.rect_stroke(r, 0.0, Stroke::new(1.0, theme::BORDER), StrokeKind::Outside);
        marker(
            &painter,
            Pos2::new(
                r.left() + st.hsv[1] * r.width(),
                r.top() + (1.0 - st.hsv[2]) * r.height(),
            ),
            5.0,
        );
        resp.on_hover_cursor(egui::CursorIcon::Crosshair);

        // Hue, top to bottom.
        let (r, resp) = ui.allocate_exact_size(vec2(18.0, side), Sense::click_and_drag());
        if (resp.dragged() || resp.clicked() || resp.is_pointer_button_down_on())
            && let Some(p) = resp.interact_pointer_pos()
        {
            let h = ((p.y - r.top()) / r.height()).clamp(0.0, 0.999);
            if h != st.hsv[0] {
                st.hsv[0] = h;
                changed = true;
            }
        }
        let painter = ui.painter_at(r.expand(4.0));
        painter.add(gradient_mesh(r, 1, 36, |_, v| c32([v, 1.0, 1.0])));
        painter.rect_stroke(r, 0.0, Stroke::new(1.0, theme::BORDER), StrokeKind::Outside);
        let y = r.top() + st.hsv[0] * r.height();
        let bar = Rect::from_min_max(
            Pos2::new(r.left() - 2.0, y - 2.5),
            Pos2::new(r.right() + 2.0, y + 2.5),
        );
        painter.rect_stroke(
            bar,
            1.0,
            Stroke::new(1.0, Color32::BLACK),
            StrokeKind::Outside,
        );
        painter.rect_stroke(
            bar,
            1.0,
            Stroke::new(1.5, Color32::WHITE),
            StrokeKind::Inside,
        );
        resp.on_hover_cursor(egui::CursorIcon::ResizeVertical);

        ui.add_space(6.0);
        ui.vertical(|ui| {
            // The new colour over the one it started from.
            let now = to_rgb(st.hsv);
            let (r, _) = ui.allocate_exact_size(vec2(96.0, 40.0), Sense::hover());
            ui.painter()
                .rect_filled(r, 4.0, Color32::from_rgb(now.0, now.1, now.2));
            ui.painter()
                .rect_stroke(r, 4.0, Stroke::new(1.0, theme::BORDER), StrokeKind::Outside);
            ui.add_space(4.0);
            let hex = ui
                .horizontal(|ui| {
                    let l = ui.label(egui::RichText::new("HEX").small().color(theme::TEXT_DIM));
                    ui.add(
                        egui::TextEdit::singleline(&mut st.hex)
                            .id(id.with("hex"))
                            .desired_width(64.0)
                            .font(egui::TextStyle::Monospace),
                    )
                    .labelled_by(l.id)
                })
                .inner;
            if hex.changed()
                && let Some(c) = Rgb::from_hex(&st.hex)
                && c != now
            {
                st.hsv = hsv_for(c, Some(st.hsv));
                exact = Some(c);
                changed = true;
            }
            let mut rgb = [now.0, now.1, now.2];
            let mut typed = false;
            for (k, name) in ["R", "G", "B"].into_iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.add_sized(vec2(12.0, 18.0), egui::Label::new(name));
                    typed |= ui
                        .add(egui::DragValue::new(&mut rgb[k]).range(0..=255).speed(1.0))
                        .changed();
                });
            }
            if typed {
                let c = Rgb(rgb[0], rgb[1], rgb[2]);
                st.hsv = hsv_for(c, Some(st.hsv));
                exact = Some(c);
                changed = true;
            }
            if !hex.has_focus() {
                st.hex = to_rgb(st.hsv).to_hex();
            }
        });
    });
    if changed {
        *c = exact.unwrap_or_else(|| to_rgb(st.hsv));
    }
    st.rgb = *c;
    ui.data_mut(|d| d.insert_temp(id, st));
    changed
}

/// A colour swatch button; a click opens the picker under it. A drop-in for egui's
/// `color_edit_button_srgb`: the response is "changed" when the colour was changed.
pub fn edit_srgb(ui: &mut egui::Ui, srgb: &mut [u8; 3]) -> egui::Response {
    let size = ui.spacing().interact_size;
    let (r, resp) = ui.allocate_exact_size(vec2(size.x.max(32.0), size.y), Sense::click());
    swatch(ui, r, resp, srgb)
}

/// The same swatch in a place of its own.
pub fn edit_in(ui: &mut egui::Ui, r: Rect, id: egui::Id, srgb: &mut [u8; 3]) -> egui::Response {
    let resp = ui.interact(r, id, Sense::click());
    swatch(ui, r, resp, srgb)
}

fn swatch(
    ui: &mut egui::Ui,
    r: Rect,
    mut resp: egui::Response,
    srgb: &mut [u8; 3],
) -> egui::Response {
    let popup_id = resp.id.with("gc-color-popup");
    let open = egui::Popup::is_id_open(ui.ctx(), popup_id);
    let p = ui.painter();
    p.rect_filled(r, 3.0, Color32::from_rgb(srgb[0], srgb[1], srgb[2]));
    let edge = if open || resp.hovered() {
        Stroke::new(1.5, theme::ACCENT)
    } else {
        Stroke::new(1.0, theme::BORDER)
    };
    p.rect_stroke(r, 3.0, edge, StrokeKind::Inside);
    let mut c = Rgb(srgb[0], srgb[1], srgb[2]);
    let mut changed = false;
    egui::Popup::menu(&resp)
        .id(popup_id)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            changed = picker(ui, popup_id.with("picker"), &mut c);
        });
    if changed {
        *srgb = [c.0, c.1, c.2];
        resp.mark_changed();
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsv_round_trips_every_corner() {
        for c in [
            Rgb(0, 0, 0),
            Rgb(255, 255, 255),
            Rgb(255, 0, 0),
            Rgb(0, 255, 0),
            Rgb(0, 0, 255),
            Rgb(214, 52, 52),
            Rgb(17, 200, 133),
            Rgb(128, 128, 128),
        ] {
            assert_eq!(to_rgb(rgb_to_hsv(c.to_f32())), c);
        }
    }

    #[test]
    fn grey_keeps_the_hue() {
        let red = hsv_for(Rgb(200, 30, 30), None);
        let grey = hsv_for(Rgb(90, 90, 90), Some(red));
        assert!((grey[0] - red[0]).abs() < 1e-6);
        assert_eq!(grey[1], 0.0);
    }
}
