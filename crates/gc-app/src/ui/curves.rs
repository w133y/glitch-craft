//! The curves editor: RGB / R / G / B channels, the source histogram, points with the mouse, presets.
//! Click — a new point, drag — move, double click or dragging out of bounds — delete
//! (the end points only move).
use crate::i18n::I18n;
use crate::theme;
use eframe::egui::{self, Color32, Pos2, Rect, RichText, Stroke, Vec2};
use gc_core::{Curve, CurvePreset, Curves, Image};
use std::sync::Arc;

/// Histograms of luminance and R, G, B (0–1, a square root for readability).
pub struct Histogram(pub [[f32; 256]; 4]);

impl Histogram {
    /// At most ~250k samples: enough for large photos, and for video — every frame.
    pub fn of(img: &Image) -> Self {
        let mut h = [[0u32; 256]; 4];
        let n = img.width() as u64 * img.height() as u64;
        let step = ((n / 250_000) as usize).max(1);
        for p in img.pixels().step_by(step) {
            let l = (0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32) as usize;
            h[0][l.min(255)] += 1;
            for c in 0..3 {
                h[c + 1][p[c] as usize] += 1;
            }
        }
        Self(h.map(|ch| {
            let max = ch.iter().copied().max().unwrap_or(0).max(1) as f32;
            ch.map(|v| (v as f32 / max).sqrt())
        }))
    }
}

fn hist_id() -> egui::Id {
    egui::Id::unique("curves-histogram")
}

/// The source histogram of the active document for the curves editors in this frame.
pub fn set_histogram(ctx: &egui::Context, h: Option<Arc<Histogram>>) {
    ctx.data_mut(|d| match h {
        Some(h) => {
            d.insert_temp(hist_id(), h);
        }
        None => d.remove::<Arc<Histogram>>(hist_id()),
    });
}

const CHANNELS: [(&str, Color32); 4] = [
    ("RGB", Color32::from_rgb(0xe6, 0xe6, 0xe6)),
    ("R", Color32::from_rgb(0xf0, 0x5a, 0x5a)),
    ("G", Color32::from_rgb(0x5a, 0xd2, 0x6e)),
    ("B", Color32::from_rgb(0x5a, 0x8c, 0xf5)),
];

/// A point closer than 8 px to `pos`.
fn near(c: &Curve, to: &dyn Fn([f32; 2]) -> Pos2, pos: Pos2) -> Option<usize> {
    c.0.iter()
        .enumerate()
        .map(|(i, p)| (i, to(*p).distance(pos)))
        .filter(|(_, d)| *d < 8.0)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// Insert a point in place by x; the new point's index (`None` — too many or x is taken).
fn insert(c: &mut Curve, p: [f32; 2]) -> Option<usize> {
    if c.0.len() >= gc_core::curves::MAX_POINTS || c.0.iter().any(|q| (q[0] - p[0]).abs() < 0.02) {
        return None;
    }
    let i = c.0.iter().position(|q| q[0] > p[0]).unwrap_or(c.0.len());
    c.0.insert(i, p);
    Some(i)
}

pub fn editor(ui: &mut egui::Ui, id: &str, t: &I18n, curves: &mut Curves) {
    let id = ui.make_persistent_id(("curves", id));
    let mut ch: usize = ui.data(|d| d.get_temp(id.with("ch"))).unwrap_or(0);
    ui.horizontal(|ui| {
        for (i, (name, color)) in CHANNELS.iter().enumerate() {
            // Coloured text is unreadable on a highlighted button.
            let text = RichText::new(*name).color(if ch == i { Color32::WHITE } else { *color });
            if ui.selectable_label(ch == i, text).clicked() {
                ch = i;
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.small_button(t.tr("curves-reset")).clicked() {
                *curves = Curves::default();
            }
            ui.menu_button(t.tr("curves-presets"), |ui| {
                for p in CurvePreset::ALL {
                    if ui.button(t.tr(p.key())).clicked() {
                        *curves = Curves::preset(p);
                        ui.close();
                    }
                }
            });
        });
    });
    ui.data_mut(|d| d.insert_temp(id.with("ch"), ch));

    let side = ui.available_width().clamp(120.0, 320.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(side), egui::Sense::click_and_drag());
    let label = t.tr("curves-title");
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &label));
    let r = rect.shrink(4.0);
    let to = |p: [f32; 2]| Pos2::new(r.left() + p[0] * r.width(), r.bottom() - p[1] * r.height());
    let from = |p: Pos2| {
        [
            ((p.x - r.left()) / r.width()).clamp(0.0, 1.0),
            ((r.bottom() - p.y) / r.height()).clamp(0.0, 1.0),
        ]
    };

    // Interaction.
    let drag_id = id.with("drag");
    let mut dragging: Option<usize> = ui.data(|d| d.get_temp(drag_id));
    let enabled = ui.is_enabled();
    let all = curves.channels_mut();
    let curve: &mut Curve = all.into_iter().nth(ch).expect("4 channels");
    let pointer = resp.interact_pointer_pos().or(resp.hover_pos());
    if enabled {
        // egui counts a triple click from the previous click even at a different place, so it also "deletes".
        if (resp.double_clicked() || resp.triple_clicked())
            && let Some(i) = pointer.and_then(|p| near(curve, &to, p))
            && i > 0
            && i + 1 < curve.0.len()
        {
            curve.0.remove(i);
            dragging = None;
        } else if resp.drag_started() || (resp.clicked() && dragging.is_none()) {
            // The point is taken where it was pressed, not where the cursor is after the drag threshold.
            let origin = ui.input(|i| i.pointer.press_origin()).or(pointer);
            if let Some(p) = origin {
                dragging = near(curve, &to, p).or_else(|| insert(curve, from(p)));
            }
            if resp.clicked() {
                dragging = None;
            }
        }
        if resp.dragged()
            && let (Some(i), Some(p)) = (dragging, pointer)
        {
            let n = curve.0.len();
            let out = !r.expand(24.0).contains(p);
            if out && i > 0 && i + 1 < n {
                // Dragged out of bounds — the point is removed.
                curve.0.remove(i);
                dragging = None;
            } else {
                let [mut x, y] = from(p);
                let lo = if i > 0 { curve.0[i - 1][0] + 0.01 } else { 0.0 };
                let hi = if i + 1 < n {
                    curve.0[i + 1][0] - 0.01
                } else {
                    1.0
                };
                x = x.clamp(lo, hi.max(lo));
                curve.0[i] = [x, y];
            }
        }
        if resp.drag_stopped() {
            dragging = None;
        }
    }
    ui.data_mut(|d| match dragging {
        Some(i) => {
            d.insert_temp(drag_id, i);
        }
        None => d.remove::<usize>(drag_id),
    });

    // Drawing.
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 3.0, Color32::from_gray(0x1c));
    let grid = Stroke::new(1.0, Color32::from_gray(0x33));
    for k in 1..4 {
        let f = k as f32 / 4.0;
        painter.vline(r.left() + f * r.width(), r.y_range(), grid);
        painter.hline(r.x_range(), r.top() + f * r.height(), grid);
    }
    let hist: Option<Arc<Histogram>> = ui.data(|d| d.get_temp(hist_id()));
    if let Some(h) = hist {
        let color = CHANNELS[ch].1.gamma_multiply(0.14);
        let bw = r.width() / 256.0;
        for (i, v) in h.0[ch].iter().enumerate() {
            if *v > 0.0 {
                let x = r.left() + i as f32 * bw;
                let top = r.bottom() - v * r.height() * 0.85;
                painter.rect_filled(
                    Rect::from_min_max(Pos2::new(x, top), Pos2::new(x + bw.max(1.0), r.bottom())),
                    0.0,
                    color,
                );
            }
        }
    }
    painter.line_segment(
        [to([0.0, 0.0]), to([1.0, 1.0])],
        Stroke::new(1.0, Color32::from_gray(0x55)),
    );
    let poly = |c: &Curve| -> Vec<Pos2> {
        (0..=128)
            .map(|i| {
                let x = i as f32 / 128.0;
                to([x, c.eval(x)])
            })
            .collect()
    };
    // Other changed channels — dim, the active one — bright with points.
    for (i, c) in [&curves.master, &curves.r, &curves.g, &curves.b]
        .into_iter()
        .enumerate()
    {
        if i != ch && !c.is_identity() {
            painter.add(egui::Shape::line(
                poly(c),
                Stroke::new(1.0, CHANNELS[i].1.gamma_multiply(0.45)),
            ));
        }
    }
    let c = [&curves.master, &curves.r, &curves.g, &curves.b][ch];
    let color = CHANNELS[ch].1;
    painter.add(egui::Shape::line(poly(c), Stroke::new(2.0, color)));
    let hover = resp.hover_pos().and_then(|p| near(c, &to, p));
    for (i, p) in c.0.iter().enumerate() {
        let active = Some(i) == dragging || Some(i) == hover;
        let rad = if active { 5.0 } else { 3.5 };
        painter.circle(
            to(*p),
            rad,
            Color32::from_gray(0x1c),
            Stroke::new(1.5, color),
        );
    }
    painter.rect_stroke(
        rect,
        3.0,
        Stroke::new(1.0, theme::BORDER),
        egui::StrokeKind::Inside,
    );
    resp.on_hover_text(t.tr("curves-tip"));
}
