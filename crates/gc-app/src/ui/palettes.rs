//! The "Palettes" window: the list (custom ones are editable, built-in ones can only be duplicated),
//! colours, eyedropper, colours from an image, import / export, applying to an effect.
use super::icons;
use crate::palettes::{self, Sel};
use crate::{Shell, theme};
use eframe::egui::{self, Color32, RichText, Vec2};
use gc_palette::{Palette, Rgb};

const SWATCH: Vec2 = egui::vec2(30.0, 30.0);

enum Action {
    Select(Sel),
    New,
    Duplicate,
    Delete,
    FromImage,
    Import,
    Export,
    Apply,
}

pub fn window(ctx: &egui::Context, s: &mut Shell) {
    if !s.palette_editor.open {
        return;
    }
    // The index may have gone out of bounds after a deletion.
    if let Sel::Custom(i) = s.palette_editor.sel
        && i >= s.palettes.custom.len()
    {
        s.palette_editor.sel = Sel::Builtin(0);
    }
    let mut open = true;
    let mut action = None;
    egui::Window::new(s.tr("pal-title"))
        .open(&mut open)
        .default_size([620.0, 420.0])
        .resizable(true)
        .collapsible(false)
        .show(ctx, |ui| {
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(190.0);
                    list(ui, s, &mut action);
                });
                ui.separator();
                ui.vertical(|ui| editor(ui, s, &mut action));
            });
        });
    if !open {
        s.palette_editor.open = false;
        s.palette_editor.eyedropper = false;
    }
    if let Some(a) = action {
        run(s, a);
    }
}

fn list(ui: &mut egui::Ui, s: &Shell, action: &mut Option<Action>) {
    if ui.button(s.tr("pal-new")).clicked() {
        *action = Some(Action::New);
    }
    egui::ScrollArea::vertical()
        .id_salt("pal-list")
        .max_height(380.0)
        .show(ui, |ui| {
            ui.label(RichText::new(s.tr("pal-custom")).strong());
            if s.palettes.custom.is_empty() {
                ui.label(
                    RichText::new(s.tr("pal-custom-empty"))
                        .small()
                        .color(theme::TEXT_DIM),
                );
            }
            for (i, c) in s.palettes.custom.iter().enumerate() {
                row(
                    ui,
                    &c.palette,
                    s.palette_editor.sel == Sel::Custom(i),
                    || {
                        *action = Some(Action::Select(Sel::Custom(i)));
                    },
                );
            }
            ui.add_space(6.0);
            ui.label(RichText::new(s.tr("pal-builtin")).strong());
            for (i, p) in gc_palette::builtin().iter().enumerate() {
                row(ui, p, s.palette_editor.sel == Sel::Builtin(i), || {
                    *action = Some(Action::Select(Sel::Builtin(i)));
                });
            }
        });
}

fn row(ui: &mut egui::Ui, p: &Palette, on: bool, mut pick: impl FnMut()) {
    let r = ui.add(
        egui::Button::new(&p.name)
            .selected(on)
            .frame(on)
            .right_text("")
            .min_size(egui::vec2(ui.available_width(), 22.0)),
    );
    let strip = egui::Rect::from_min_size(
        egui::pos2(r.rect.left(), r.rect.bottom() - 3.0),
        egui::vec2(r.rect.width(), 3.0),
    );
    let n = p.colors.len().max(1) as f32;
    for (k, c) in p.colors.iter().enumerate() {
        let x0 = strip.left() + strip.width() * k as f32 / n;
        let x1 = strip.left() + strip.width() * (k + 1) as f32 / n;
        ui.painter().rect_filled(
            egui::Rect::from_x_y_ranges(x0..=x1, strip.y_range()),
            0.0,
            Color32::from_rgb(c.0, c.1, c.2),
        );
    }
    if r.clicked() {
        pick();
    }
}

fn editor(ui: &mut egui::Ui, s: &mut Shell, action: &mut Option<Action>) {
    let sel = s.palette_editor.sel;
    let has_doc = s.tab().is_some();
    let effect_selected = s.tab().is_some_and(|t| {
        t.selected
            .and_then(|id| t.doc.find(id))
            .is_some_and(|l| matches!(l.kind, gc_core::LayerKind::Effect(_)))
    });
    let labels = [
        s.tr("pal-name"),
        s.tr("pal-add-color"),
        s.tr("pal-eyedropper"),
        s.tr("pal-eyedropper-tip"),
        s.tr("pal-from-image"),
        s.tr("pal-import"),
        s.tr("pal-export"),
        s.tr("pal-duplicate"),
        s.tr("pal-delete"),
        s.tr("pal-apply"),
        s.tr("pal-readonly"),
        s.tr("pal-swatch-tip"),
        s.tr("pal-remove-color"),
        s.tr("pal-move-left"),
        s.tr("pal-move-right"),
        s.tr("pal-count"),
    ];
    let [
        l_name,
        l_add,
        l_eye,
        l_eye_tip,
        l_from,
        l_import,
        l_export,
        l_dup,
        l_del,
        l_apply,
        l_ro,
        l_tip,
        l_rm,
        l_left,
        l_right,
        l_count,
    ] = labels;
    let ed = &mut s.palette_editor;
    match sel {
        Sel::Builtin(i) => {
            let Some(p) = gc_palette::builtin().get(i) else {
                return;
            };
            ui.heading(&p.name);
            ui.label(RichText::new(l_ro).small().color(theme::TEXT_DIM));
            ui.add_space(4.0);
            swatches_readonly(ui, &p.colors);
        }
        Sel::Custom(i) => {
            let Some(c) = s.palettes.custom.get_mut(i) else {
                return;
            };
            let p = &mut c.palette;
            ui.horizontal(|ui| {
                ui.label(l_name);
                if ui
                    .add(egui::TextEdit::singleline(&mut p.name).desired_width(240.0))
                    .changed()
                {
                    ed.unsaved = true;
                }
            });
            ui.add_space(4.0);
            if p.colors.is_empty() {
                p.colors.push(Rgb(128, 128, 128));
            }
            ed.color = ed.color.min(p.colors.len() - 1);
            if swatches_edit(ui, &mut p.colors, &mut ed.color, &l_tip, &l_add) {
                ed.unsaved = true;
            }
            ui.add_space(8.0);
            let k = ed.color;
            let n = p.colors.len();
            egui::Frame::group(ui.style())
                .fill(theme::CANVAS)
                .show(ui, |ui| {
                    let id = egui::Id::unique(("pal-picker", i));
                    if super::color_picker::picker(ui, id, &mut p.colors[k]) {
                        ed.unsaved = true;
                    }
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        let icon = |s: &str| RichText::new(s).size(15.0);
                        if ui
                            .add_enabled(k > 0, egui::Button::new(icon(icons::ARROW_LEFT)))
                            .on_hover_text(&l_left)
                            .clicked()
                        {
                            p.colors.swap(k, k - 1);
                            ed.color = k - 1;
                            ed.unsaved = true;
                        }
                        if ui
                            .add_enabled(k + 1 < n, egui::Button::new(icon(icons::ARROW_RIGHT)))
                            .on_hover_text(&l_right)
                            .clicked()
                        {
                            p.colors.swap(k, k + 1);
                            ed.color = k + 1;
                            ed.unsaved = true;
                        }
                        if ui
                            .add_enabled(n > 1, egui::Button::new(icon(icons::TRASH)))
                            .on_hover_text(&l_rm)
                            .clicked()
                        {
                            p.colors.remove(k);
                            ed.color = k.min(p.colors.len() - 1);
                            ed.unsaved = true;
                        }
                        let eye = ui
                            .add_enabled(
                                has_doc,
                                egui::Button::new(format!("{} {l_eye}", icons::EYEDROPPER))
                                    .selected(ed.eyedropper),
                            )
                            .on_hover_text(l_eye_tip);
                        if eye.clicked() {
                            ed.eyedropper = !ed.eyedropper;
                        }
                    });
                });
        }
    }
    ui.add_space(8.0);
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        ui.add_enabled_ui(has_doc, |ui| {
            if ui.button(l_from).clicked() {
                *action = Some(Action::FromImage);
            }
        });
        ui.add(egui::DragValue::new(&mut s.palette_editor.extract_n).range(2..=64))
            .on_hover_text(l_count);
    });
    ui.horizontal_wrapped(|ui| {
        if ui.button(l_import).clicked() {
            *action = Some(Action::Import);
        }
        if ui.button(l_export).clicked() {
            *action = Some(Action::Export);
        }
        if ui.button(l_dup).clicked() {
            *action = Some(Action::Duplicate);
        }
        if matches!(sel, Sel::Custom(_)) && ui.button(l_del).clicked() {
            *action = Some(Action::Delete);
        }
    });
    ui.add_space(6.0);
    let apply = ui.add_enabled(
        effect_selected,
        egui::Button::new(RichText::new(l_apply).color(Color32::WHITE)).fill(theme::ACCENT),
    );
    if apply.clicked() {
        *action = Some(Action::Apply);
    }
}

fn color32(c: Rgb) -> Color32 {
    Color32::from_rgb(c.0, c.1, c.2)
}

fn swatches_readonly(ui: &mut egui::Ui, colors: &[Rgb]) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(3.0, 3.0);
        for c in colors {
            let (r, resp) = ui.allocate_exact_size(SWATCH, egui::Sense::hover());
            ui.painter().rect_filled(r, 3.0, color32(*c));
            resp.on_hover_text(c.to_hex());
        }
    });
}

/// The colour grid: click — edit that colour below, drag — move it, the last tile adds a copy
/// of the selected colour. `true` if changed.
fn swatches_edit(
    ui: &mut egui::Ui,
    colors: &mut Vec<Rgb>,
    sel: &mut usize,
    tip: &str,
    add: &str,
) -> bool {
    let mut changed = false;
    let drag_id = ui.scope_id().with("pal-drag");
    let dragging: Option<usize> = ui.data(|d| d.get_temp(drag_id));
    let mut rects = Vec::with_capacity(colors.len());
    let mut drop = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
        for (k, c) in colors.iter().enumerate() {
            let (r, resp) = ui.allocate_exact_size(SWATCH, egui::Sense::click_and_drag());
            rects.push(r);
            let p = ui.painter();
            let lifted = dragging == Some(k);
            let fill = if lifted {
                color32(*c).gamma_multiply(0.35)
            } else {
                color32(*c)
            };
            p.rect_filled(r, 4.0, fill);
            p.rect_stroke(
                r,
                4.0,
                egui::Stroke::new(1.0, Color32::from_black_alpha(160)),
                egui::StrokeKind::Inside,
            );
            if *sel == k {
                p.rect_stroke(
                    r.expand(2.0),
                    5.0,
                    egui::Stroke::new(2.0, theme::ACCENT),
                    egui::StrokeKind::Outside,
                );
            }
            if resp.drag_started() {
                ui.data_mut(|d| d.insert_temp(drag_id, k));
            }
            if resp.drag_stopped() {
                drop = Some(k);
            }
            if resp.clicked() {
                *sel = k;
            }
            let hex = c.to_hex();
            resp.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::Button, true, *sel == k, &hex)
            });
            resp.on_hover_text(format!("{}\n{tip}", c.to_hex()))
                .on_hover_cursor(egui::CursorIcon::PointingHand);
        }
        let plus = ui
            .add_sized(
                SWATCH,
                egui::Button::new(RichText::new(super::icons::PLUS).size(16.0)),
            )
            .on_hover_text(add);
        plus.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, add));
        if plus.clicked() {
            let at = (*sel + 1).min(colors.len());
            let c = colors.get(*sel).copied().unwrap_or(Rgb(128, 128, 128));
            colors.insert(at, c);
            *sel = at;
            changed = true;
        }
    });
    // While dragging: a bar where the colour will land; on release it moves there.
    if let Some(from) = dragging {
        let target = ui.ctx().pointer_latest_pos().and_then(|p| {
            rects
                .iter()
                .position(|r| r.expand(2.0).contains(p))
                .or_else(|| {
                    // Past the last swatch — to the end.
                    rects
                        .last()
                        .filter(|r| p.y >= r.top() && p.x > r.right())
                        .map(|_| rects.len() - 1)
                })
        });
        if let Some(to) = target
            && to != from
        {
            let r = rects[to];
            let x = if to > from {
                r.right() + 2.0
            } else {
                r.left() - 2.0
            };
            ui.painter().line_segment(
                [
                    egui::pos2(x, r.top() - 2.0),
                    egui::pos2(x, r.bottom() + 2.0),
                ],
                egui::Stroke::new(3.0, theme::ACCENT),
            );
        }
        if drop.is_some() || !ui.input(|i| i.pointer.any_down()) {
            ui.data_mut(|d| d.remove::<usize>(drag_id));
            if let Some(to) = target
                && to != from
                && from < colors.len()
            {
                let c = colors.remove(from);
                colors.insert(to, c);
                *sel = to;
                changed = true;
            } else {
                *sel = from;
            }
        }
    }
    changed
}

fn run(s: &mut Shell, a: Action) {
    let notify_err = |s: &mut Shell, e: String| {
        let t = s.tr1("msg-palette-failed", "err", e);
        s.notify(t, true);
    };
    match a {
        Action::Select(sel) => {
            s.palette_editor.sel = sel;
            s.palette_editor.color = 0;
            s.palette_editor.eyedropper = false;
        }
        Action::New => {
            let name = s.tr("pal-new-name");
            let p = Palette::new(&name, "", vec![Rgb(0, 0, 0), Rgb(255, 255, 255)]);
            match s.palettes.add(&p) {
                Ok(i) => s.palette_editor.sel = Sel::Custom(i),
                Err(e) => notify_err(s, e),
            }
        }
        Action::Duplicate => {
            let Some(p) = s.palette_editor.palette(&s.palettes).cloned() else {
                return;
            };
            match s.palettes.add(&p) {
                Ok(i) => s.palette_editor.sel = Sel::Custom(i),
                Err(e) => notify_err(s, e),
            }
        }
        Action::Delete => {
            if let Sel::Custom(i) = s.palette_editor.sel {
                if let Err(e) = s.palettes.delete(i) {
                    notify_err(s, e);
                }
                s.palette_editor.sel = if i > 0 {
                    Sel::Custom(i - 1)
                } else {
                    Sel::Builtin(0)
                };
            }
        }
        Action::FromImage => {
            let Some(t) = s.tab() else { return };
            let colors = palettes::from_image(&t.doc.source, s.palette_editor.extract_n);
            let stem = std::path::Path::new(&t.title)
                .file_stem()
                .map_or_else(String::new, |x| x.to_string_lossy().to_string());
            let name = s.tr1("pal-from-image-name", "name", stem);
            match s.palettes.add(&Palette::new(&name, "", colors)) {
                Ok(i) => s.palette_editor.sel = Sel::Custom(i),
                Err(e) => notify_err(s, e),
            }
        }
        Action::Import => {
            let Some(path) = rfd::FileDialog::new()
                .add_filter(s.tr("dlg-palette"), &["gpl", "hex", "txt", "json"])
                .pick_file()
            else {
                return;
            };
            match s.palettes.import(&path) {
                Ok(i) => s.palette_editor.sel = Sel::Custom(i),
                Err(e) => notify_err(s, e),
            }
        }
        Action::Export => {
            let Some(p) = s.palette_editor.palette(&s.palettes).cloned() else {
                return;
            };
            let Some(path) = rfd::FileDialog::new()
                .add_filter("GIMP", &["gpl"])
                .add_filter("HEX", &["hex"])
                .add_filter("JSON", &["json"])
                .set_file_name(format!("{}.gpl", p.name))
                .save_file()
            else {
                return;
            };
            match palettes::export(&p, &path) {
                Ok(()) => {
                    let t = s.tr1("msg-saved", "file", path.display().to_string());
                    s.notify(t, false);
                }
                Err(e) => notify_err(s, e),
            }
        }
        Action::Apply => {
            let Some(p) = s.palette_editor.palette(&s.palettes).cloned() else {
                return;
            };
            s.with_tab(|t| {
                t.set_effect_palette(&p);
            });
        }
    }
}
