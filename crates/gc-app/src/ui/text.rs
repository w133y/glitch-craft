//! Inspector sections for a text layer: "Text" (content, font, size, spacing, fill,
//! position) and "Warp". They edit a copy of `TextLayer`; the write is in `inspector::show`.
use super::icons;
use super::widgets::{self, grid, section};
use crate::i18n::I18n;
use crate::theme;
use eframe::egui::{self, RichText};
use gc_core::{Fill, LayerId, TextAlign, TextLayer, Warp};
use gc_palette::Rgb;
use std::sync::OnceLock;

/// System fonts (the list is read once).
pub fn families() -> &'static [String] {
    static F: OnceLock<Vec<String>> = OnceLock::new();
    F.get_or_init(gc_algos::typeset::families)
}

pub fn align_key(a: TextAlign) -> &'static str {
    match a {
        TextAlign::Left => "text-align-left",
        TextAlign::Center => "text-align-center",
        TextAlign::Right => "text-align-right",
        TextAlign::Justify => "text-align-justify",
    }
}

/// Font choice: a button with the name, a popup list with search. Returns whether it changed.
pub fn font_picker(
    ui: &mut egui::Ui,
    t: &I18n,
    id: impl std::hash::Hash + std::fmt::Debug,
    family: &mut String,
) -> bool {
    let shown = if family.is_empty() {
        t.tr("text-font-default")
    } else {
        family.clone()
    };
    let id = ui.make_persistent_id(id);
    let resp = ui.add(egui::Button::new(format!("{shown} {}", icons::CARET_DOWN)).truncate());
    let mut changed = false;
    egui::Popup::menu(&resp)
        .id(id.with("popup"))
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_min_width(220.0);
            let qid = id.with("q");
            let mut q: String = ui.data(|m| m.get_temp(qid)).unwrap_or_default();
            let edit = ui.add(
                egui::TextEdit::singleline(&mut q)
                    .hint_text(t.tr("text-font-search"))
                    .desired_width(f32::INFINITY),
            );
            if !edit.has_focus() && q.is_empty() {
                edit.request_focus();
            }
            ui.data_mut(|m| m.insert_temp(qid, q.clone()));
            let ql = q.to_lowercase();
            egui::ScrollArea::vertical()
                .max_height(280.0)
                .show(ui, |ui| {
                    if ql.is_empty()
                        && ui
                            .selectable_label(family.is_empty(), t.tr("text-font-default"))
                            .clicked()
                    {
                        family.clear();
                        changed = true;
                    }
                    for f in families().iter().filter(|f| f.to_lowercase().contains(&ql)) {
                        let r = ui.selectable_label(f == family, f);
                        if f == family && resp.clicked() {
                            r.scroll_to_me(Some(egui::Align::Center));
                        }
                        if r.clicked() {
                            *family = f.clone();
                            changed = true;
                        }
                    }
                });
            if changed {
                ui.data_mut(|m| m.remove::<String>(qid));
                ui.close();
            }
        });
    changed
}

/// The "B" / "I" toggle.
pub fn style_toggles(ui: &mut egui::Ui, t: &I18n, bold: &mut bool, italic: &mut bool) {
    if ui
        .selectable_label(*bold, RichText::new(t.tr("text-bold")).strong())
        .on_hover_text(t.tr("text-bold-tip"))
        .clicked()
    {
        *bold = !*bold;
    }
    if ui
        .selectable_label(*italic, RichText::new(t.tr("text-italic")).italics())
        .on_hover_text(t.tr("text-italic-tip"))
        .clicked()
    {
        *italic = !*italic;
    }
}

/// Alignment buttons.
pub fn align_buttons(ui: &mut egui::Ui, t: &I18n, a: &mut TextAlign) {
    for v in TextAlign::ALL {
        if ui.selectable_label(*a == v, t.tr(align_key(v))).clicked() {
            *a = v;
        }
    }
}

/// The "Text" and "Warp" sections.
pub fn sections(ui: &mut egui::Ui, t: &I18n, id: LayerId, tx: &mut TextLayer, doc: [u32; 2]) {
    section(
        ui,
        ("insp-text", id),
        &t.tr("insp-text"),
        true,
        None,
        None,
        |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut tx.text)
                    .id_salt(("text-body", id))
                    .desired_rows(2)
                    .desired_width(f32::INFINITY),
            );
            ui.add_space(2.0);
            grid(ui, ("text-grid", id), |ui| {
                ui.label(t.tr("text-font"));
                ui.horizontal(|ui| {
                    font_picker(ui, t, ("text-font", id), &mut tx.font.family);
                });
                ui.end_row();
                ui.label("");
                ui.horizontal(|ui| {
                    style_toggles(ui, t, &mut tx.font.bold, &mut tx.font.italic);
                    ui.separator();
                    align_buttons(ui, t, &mut tx.align);
                });
                ui.end_row();
                let big = doc[0].max(doc[1]) as f32;
                widgets::slider(
                    ui,
                    &t.tr("text-size"),
                    &mut tx.size,
                    4.0..=big.max(64.0),
                    1.0,
                );
                widgets::slider_d(
                    ui,
                    &t.tr("text-spacing"),
                    &mut tx.letter_spacing,
                    -0.5..=2.0,
                    0.01,
                    0.0,
                );
                widgets::slider_d(
                    ui,
                    &t.tr("text-line"),
                    &mut tx.line_height,
                    0.5..=3.0,
                    0.01,
                    1.2,
                );
                let mut wrap = tx.box_width.is_some();
                ui.label(t.tr("text-wrap"));
                ui.horizontal(|ui| {
                    ui.checkbox(&mut wrap, "");
                    if wrap {
                        let w = tx.box_width.get_or_insert(doc[0] as f32 * 0.6);
                        ui.add(egui::DragValue::new(w).range(8.0..=big * 4.0).suffix(" px"));
                    }
                });
                ui.end_row();
                if !wrap {
                    tx.box_width = None;
                }
            });
            ui.add_space(4.0);
            fill_ui(ui, t, id, &mut tx.fill);
            ui.add_space(4.0);
            grid(ui, ("text-pos", id), |ui| {
                ui.label(t.tr("text-pos"));
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut tx.x).prefix("x ").speed(1.0));
                    ui.add(egui::DragValue::new(&mut tx.y).prefix("y ").speed(1.0));
                });
                ui.end_row();
                widgets::slider_d(
                    ui,
                    &t.tr("text-rotation"),
                    &mut tx.rotation,
                    -180.0..=180.0,
                    0.5,
                    0.0,
                );
            });
        },
    );
    let mut kind = tx.warp.kind();
    let reset = section(
        ui,
        ("insp-warp", id),
        &t.tr("insp-warp"),
        tx.warp != Warp::None,
        None,
        Some(&t.tr("props-reset")),
        |ui| {
            grid(ui, ("warp-grid", id), |ui| {
                ui.label(t.tr("warp-kind"));
                egui::ComboBox::from_id_salt(("warp-kind", id))
                    .selected_text(t.tr(&format!("warp-{kind}")))
                    .show_ui(ui, |ui| {
                        for k in Warp::KINDS {
                            ui.selectable_value(&mut kind, k, t.tr(&format!("warp-{k}")));
                        }
                    });
                ui.end_row();
                warp_params(ui, t, &mut tx.warp);
            });
        },
    );
    if reset {
        tx.warp = Warp::None;
    } else if kind != tx.warp.kind() {
        tx.warp = warp_of_kind(tx, kind);
    }
}

/// A new warp; for a circle the radius is picked so the text lies on about a third of the circle
/// (short words — on a gentle arc).
pub fn warp_of_kind(tx: &TextLayer, kind: &str) -> Warp {
    match Warp::of_kind(kind, tx.size) {
        Warp::Circle { start, .. } => {
            let (w, _) = gc_algos::typeset::block_size(tx);
            Warp::Circle {
                radius: (w * 3.0 / std::f32::consts::TAU).max(tx.size * 2.0),
                start,
            }
        }
        w => w,
    }
}

fn warp_params(ui: &mut egui::Ui, t: &I18n, w: &mut Warp) {
    match w {
        Warp::None => {}
        Warp::Arc { bend } => {
            widgets::slider_d(ui, &t.tr("warp-bend"), bend, -1.0..=1.0, 0.01, 0.4)
        }
        Warp::Circle { radius, start } => {
            ui.label(t.tr("warp-radius"));
            ui.add(
                egui::DragValue::new(radius)
                    .range(4.0..=20000.0)
                    .suffix(" px"),
            );
            ui.end_row();
            widgets::slider_d(ui, &t.tr("warp-start"), start, -180.0..=180.0, 1.0, 0.0);
        }
        Warp::Wave {
            amplitude,
            length,
            phase,
        } => {
            ui.label(t.tr("warp-amplitude"));
            ui.add(
                egui::DragValue::new(amplitude)
                    .range(-2000.0..=2000.0)
                    .suffix(" px"),
            );
            ui.end_row();
            ui.label(t.tr("warp-length"));
            ui.add(
                egui::DragValue::new(length)
                    .range(4.0..=20000.0)
                    .suffix(" px"),
            );
            ui.end_row();
            widgets::slider_d(ui, &t.tr("warp-phase"), phase, -180.0..=180.0, 1.0, 0.0);
        }
        Warp::Perspective { amount } => {
            widgets::slider_d(ui, &t.tr("warp-amount"), amount, -1.0..=1.0, 0.01, 0.4)
        }
    }
}

pub(super) fn color_button(ui: &mut egui::Ui, c: &mut Rgb) -> bool {
    let mut a = [c.0, c.1, c.2];
    let changed = super::color_picker::edit_srgb(ui, &mut a).changed();
    if changed {
        *c = Rgb(a[0], a[1], a[2]);
    }
    changed
}

/// Fill: a colour or a gradient (stops, angle, radial).
pub(super) fn fill_ui(
    ui: &mut egui::Ui,
    t: &I18n,
    id: impl std::hash::Hash + std::fmt::Debug,
    fill: &mut Fill,
) {
    let solid = matches!(fill, Fill::Solid { .. });
    ui.horizontal(|ui| {
        ui.label(t.tr("text-fill"));
        if ui
            .selectable_label(solid, t.tr("text-fill-solid"))
            .clicked()
            && !solid
        {
            let c = match fill {
                Fill::Gradient { stops, .. } => stops.first().map_or(Rgb(255, 255, 255), |s| s.1),
                _ => Rgb(255, 255, 255),
            };
            *fill = Fill::Solid { color: c };
        }
        if ui
            .selectable_label(!solid, t.tr("text-fill-gradient"))
            .clicked()
            && solid
        {
            *fill = Fill::gradient();
        }
        if let Fill::Solid { color } = fill {
            color_button(ui, color);
        }
    });
    let Fill::Gradient {
        stops,
        angle,
        radial,
    } = fill
    else {
        return;
    };
    gradient_ui(ui, t, id, stops, angle, radial);
}

/// The gradient stops, the preview strip, radial and the angle.
pub(super) fn gradient_ui(
    ui: &mut egui::Ui,
    t: &I18n,
    id: impl std::hash::Hash + std::fmt::Debug,
    stops: &mut Vec<(f32, Rgb)>,
    angle: &mut f32,
    radial: &mut bool,
) {
    // The gradient preview strip.
    let (r, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 10.0), egui::Sense::hover());
    let mut sorted = stops.clone();
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
    let n = 48;
    for i in 0..n {
        let x = i as f32 / (n - 1) as f32;
        let c = sample(&sorted, x);
        let seg = egui::Rect::from_min_max(
            egui::pos2(r.left() + r.width() * i as f32 / n as f32, r.top()),
            egui::pos2(r.left() + r.width() * (i + 1) as f32 / n as f32, r.bottom()),
        );
        ui.painter()
            .rect_filled(seg, 0.0, egui::Color32::from_rgb(c.0, c.1, c.2));
    }
    let mut remove = None;
    let can_remove = stops.len() > 2;
    for (i, (pos, c)) in stops.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            color_button(ui, c);
            ui.spacing_mut().slider_width = (ui.available_width() - 90.0).max(40.0);
            ui.add(egui::Slider::new(pos, 0.0..=1.0).fixed_decimals(2));
            if can_remove
                && ui
                    .add(
                        egui::Button::new(RichText::new(icons::CLOSE).color(theme::TEXT_DIM))
                            .frame(false),
                    )
                    .clicked()
            {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        stops.remove(i);
    }
    ui.horizontal(|ui| {
        if stops.len() < 16 && ui.button(t.tr("text-stop-add")).clicked() {
            let c = sample(&sorted, 0.5);
            stops.push((0.5, c));
        }
        ui.checkbox(radial, t.tr("text-radial"));
    });
    if !*radial {
        grid(ui, ("text-grad", id), |ui| {
            widgets::slider_d(ui, &t.tr("text-angle"), angle, -180.0..=180.0, 1.0, 0.0);
        });
    }
}

/// The gradient colour at a point (the stops are sorted).
fn sample(stops: &[(f32, Rgb)], x: f32) -> Rgb {
    let Some(first) = stops.first() else {
        return Rgb(255, 255, 255);
    };
    if x <= first.0 {
        return first.1;
    }
    for w in stops.windows(2) {
        let ((a, ca), (b, cb)) = (w[0], w[1]);
        if x <= b {
            let k = if b > a { (x - a) / (b - a) } else { 1.0 };
            let l = |p: u8, q: u8| (p as f32 + (q as f32 - p as f32) * k).round() as u8;
            return Rgb(l(ca.0, cb.0), l(ca.1, cb.1), l(ca.2, cb.2));
        }
    }
    stops.last().expect("non-empty").1
}
