//! Панель «Шари»: накладання й непрозорість вибраного, список (верхній — зверху) з мініатюрами,
//! мультивибір (Ctrl / Shift), перетягування з лінією вставки, перейменування на місці,
//! контекстне меню; спільні дії шарів для меню й гарячих клавіш.
use super::widgets;
use crate::i18n::I18n;
use crate::state::DocTab;
use crate::{Shell, theme};
use eframe::egui::{self, Color32, Rect, RichText, Sense, Stroke, vec2};
use gc_core::{BlendMode, Layer, LayerId, LayerKind};

const ROW_H: f32 = 30.0;
const THUMB: egui::Vec2 = vec2(36.0, 26.0);
const INDENT: f32 = 14.0;

/// Перейменування шару на місці.
pub struct Rename {
    pub id: LayerId,
    pub text: String,
    focused: bool,
}

impl Rename {
    pub fn new(id: LayerId, text: String) -> Self {
        Self {
            id,
            text,
            focused: false,
        }
    }
}

/// Дії над шарами — спільні для контекстного меню, меню «Шар» і гарячих клавіш.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    PlaceImage,
    NewEffect,
    NewAdjust,
    Group,
    Ungroup,
    Duplicate,
    Delete,
    Up,
    Down,
    Rename,
    Lock,
    Rasterize,
    MergeDown,
    Flatten,
}

impl Act {
    fn key(self, s: &Shell) -> &'static str {
        match self {
            Act::PlaceImage => "layer-place-image",
            Act::NewEffect => "layer-new-effect",
            Act::NewAdjust => "layer-new-adjust",
            Act::Group => "layer-group",
            Act::Ungroup => "layer-ungroup",
            Act::Duplicate => "layer-duplicate",
            Act::Delete => "layer-delete",
            Act::Up => "layer-up",
            Act::Down => "layer-down",
            Act::Rename => "layer-rename",
            Act::Lock => {
                let all_locked = s.tab().is_some_and(|t| {
                    let ids = t.targets();
                    !ids.is_empty()
                        && ids
                            .iter()
                            .all(|&id| t.doc.find(id).is_some_and(|l| l.locked))
                });
                if all_locked {
                    "layer-unlock"
                } else {
                    "layer-lock"
                }
            }
            Act::Rasterize => "layer-rasterize",
            Act::MergeDown => "layer-merge-down",
            Act::Flatten => "layer-flatten",
        }
    }

    pub fn shortcut(self) -> &'static str {
        match self {
            Act::Group => "Ctrl+G",
            Act::Ungroup => "Ctrl+Shift+G",
            Act::Duplicate => "Ctrl+J",
            Act::Delete => "Delete",
            Act::Up => "Ctrl+]",
            Act::Down => "Ctrl+[",
            Act::Rename => "F2",
            Act::Lock => "Ctrl+/",
            Act::MergeDown => "Ctrl+E",
            Act::Flatten => "Ctrl+Shift+E",
            Act::PlaceImage | Act::NewEffect | Act::NewAdjust | Act::Rasterize => "",
        }
    }
}

pub fn enabled(s: &Shell, a: Act) -> bool {
    let Some(t) = s.tab() else { return false };
    let sel = t.selected.filter(|&id| t.doc.find(id).is_some());
    match a {
        Act::PlaceImage | Act::NewEffect | Act::NewAdjust => true,
        Act::Group | Act::Duplicate | Act::Delete | Act::Lock | Act::Rename => sel.is_some(),
        Act::Up | Act::Down => sel.is_some(),
        Act::Ungroup => t
            .targets()
            .iter()
            .any(|&id| t.doc.find(id).is_some_and(|l| l.children().is_some())),
        Act::Rasterize => sel.is_some_and(|id| t.can_rasterize(id)),
        Act::MergeDown => sel.is_some_and(|id| t.can_rasterize(id) && t.merge_target(id).is_some()),
        Act::Flatten => !t.doc.layers.is_empty(),
    }
}

pub fn run(s: &mut Shell, a: Act) {
    match a {
        Act::PlaceImage => s.place_image_dialog(),
        Act::NewEffect => s.with_tab(|t| {
            t.add_effect("floyd-steinberg");
        }),
        Act::NewAdjust => {
            let n = s.tr("layer-name-adjust");
            s.with_tab(|t| {
                t.add_adjustment(&n);
            });
        }
        Act::Group => {
            let n = s.tr("layer-name-group");
            s.with_tab(|t| t.group_targets(&n));
        }
        Act::Ungroup => s.with_tab(DocTab::ungroup),
        Act::Duplicate => {
            let n = s.tr("layer-name-copy");
            s.with_tab(|t| t.duplicate_targets(&n));
        }
        Act::Delete => s.with_tab(DocTab::delete_targets),
        Act::Up => s.with_tab(|t| t.move_selected(true)),
        Act::Down => s.with_tab(|t| t.move_selected(false)),
        Act::Rename => {
            let target = s.tab().and_then(|t| {
                let l = t.doc.find(t.selected?)?;
                Some((l.id, l.name.clone()))
            });
            if let Some((id, name)) = target {
                s.layer_rename = Some(Rename::new(id, name));
            }
        }
        Act::Lock => s.with_tab(|t| {
            t.toggle_lock();
        }),
        Act::Rasterize => s.rasterize_selected(),
        Act::MergeDown => s.merge_down_selected(),
        Act::Flatten => s.flatten_active(),
    }
}

/// Пункти меню групами (між групами — роздільник).
pub fn menu_items(ui: &mut egui::Ui, s: &mut Shell, groups: &[&[Act]]) {
    for (i, g) in groups.iter().enumerate() {
        if i > 0 {
            ui.separator();
        }
        for &a in *g {
            let b = egui::Button::new(s.tr(a.key(s))).shortcut_text(a.shortcut());
            if ui.add_enabled(enabled(s, a), b).clicked() {
                run(s, a);
            }
        }
    }
}

/// Підменю маски вибраного шару.
pub fn mask_menu(ui: &mut egui::Ui, s: &mut Shell) {
    let has_sel = s.tab().is_some_and(|t| t.selection.is_some());
    let has_mask = s
        .tab()
        .and_then(|t| t.doc.find(t.selected?))
        .is_some_and(|l| l.mask.is_some());
    if ui
        .add_enabled(has_sel, egui::Button::new(s.tr("mask-from-selection")))
        .clicked()
    {
        s.with_tab(|t| t.mask_from_selection());
    }
    if ui
        .add_enabled(has_mask, egui::Button::new(s.tr("mask-invert")))
        .clicked()
    {
        s.with_tab(|t| t.invert_mask());
    }
    if ui
        .add_enabled(has_mask, egui::Button::new(s.tr("mask-delete")))
        .clicked()
    {
        s.with_tab(|t| t.remove_mask());
    }
    ui.separator();
    ui.label(
        RichText::new(s.tr("mask-hint"))
            .small()
            .color(theme::TEXT_DIM),
    );
}

struct Row {
    depth: usize,
    id: LayerId,
    parent: Option<LayerId>,
    index: usize,
    name: String,
    icon: &'static str,
    visible: bool,
    locked: bool,
    masked: bool,
    /// Кількість дочірніх, якщо це група.
    children: Option<usize>,
    collapsed: bool,
    /// Непрозорість / режим, якщо не за замовчуванням.
    extra: String,
}

fn rows(
    layers: &[Layer],
    parent: Option<LayerId>,
    depth: usize,
    t: &DocTab,
    tr: &I18n,
    out: &mut Vec<Row>,
) {
    for (index, l) in layers.iter().enumerate().rev() {
        let icon = match l.kind {
            LayerKind::Effect(_) => "✨",
            LayerKind::Adjustment(_) => "◑",
            LayerKind::Image(_) => "🖼",
            LayerKind::Group { .. } => "📁",
        };
        let collapsed = t.collapsed.contains(&l.id);
        out.push(Row {
            depth,
            id: l.id,
            parent,
            index,
            name: l.name.clone(),
            icon,
            visible: l.visible,
            locked: l.locked,
            masked: l.mask.is_some(),
            children: l.children().map(Vec::len),
            collapsed,
            extra: [
                (l.blend != BlendMode::Normal).then(|| tr.tr(&widgets::blend_key(l.blend))),
                (l.opacity < 1.0).then(|| format!("{:.0}%", l.opacity * 100.0)),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · "),
        });
        if let Some(c) = l.children()
            && !collapsed
        {
            rows(c, Some(l.id), depth + 1, t, tr, out);
        }
    }
}

fn selected_props(ui: &mut egui::Ui, s: &mut Shell) {
    let Some(t) = s.tab() else { return };
    let Some(l) = t.selected.and_then(|id| t.doc.find(id)) else {
        return;
    };
    let id = l.id;
    let locked = t.is_locked(id);
    let (mut blend, mut opacity) = (l.blend, l.opacity * 100.0);
    ui.add_enabled_ui(!locked, |ui| {
        widgets::grid(ui, "layer-props", |ui| {
            ui.label(s.tr("layers-blend"));
            widgets::blend_combo(ui, "layer-blend", &s.i18n, &mut blend);
            ui.end_row();
            widgets::slider(ui, &s.tr("layers-opacity"), &mut opacity, 0.0..=100.0, 1.0);
        });
    });
    let opacity = opacity / 100.0;
    if !locked && (blend != l.blend || opacity != l.opacity) {
        s.with_tab(|t| {
            t.begin_edit(id);
            let l = t.doc.find_mut(id).expect("selected");
            l.blend = blend;
            l.opacity = opacity;
        });
    }
}

fn buttons(ui: &mut egui::Ui, s: &mut Shell) {
    ui.horizontal(|ui| {
        let mut b = |ui: &mut egui::Ui, a: Act, icon: &str| {
            let tip = s.tr(a.key(s));
            let tip = match a.shortcut() {
                "" => tip,
                k => format!("{tip} ({k})"),
            };
            if ui
                .add_enabled(
                    enabled(s, a),
                    egui::Button::new(icon).min_size(vec2(26.0, 22.0)),
                )
                .on_hover_text(tip)
                .clicked()
            {
                run(s, a);
            }
        };
        b(ui, Act::NewEffect, "✨");
        b(ui, Act::NewAdjust, "◑");
        b(ui, Act::Group, "📁");
        b(ui, Act::Duplicate, "⎘");
        b(ui, Act::Lock, "🔒");
        b(ui, Act::Delete, "🗑");
        ui.separator();
        let sel = s.tab().and_then(|t| t.selected).is_some();
        ui.add_enabled_ui(sel, |ui| {
            ui.menu_button("🎭", |ui| mask_menu(ui, s))
                .response
                .on_hover_text(s.tr("mask-menu"));
        });
    });
}

/// Куди впаде перетягнуте: (батьківська група, позиція, де малювати лінію).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Line {
    Above(usize),
    Below(usize),
    Into(usize),
    End,
}

fn drop_at(list: &[Row], rects: &[Rect], y: f32) -> Option<(Option<LayerId>, usize, Line)> {
    let first = rects.first()?;
    if y < first.top() {
        let r = &list[0];
        return Some((r.parent, r.index + 1, Line::Above(0)));
    }
    for (i, (r, rect)) in list.iter().zip(rects).enumerate() {
        if y > rect.bottom() {
            continue;
        }
        let f = (y - rect.top()) / rect.height();
        if let Some(n) = r.children {
            if (0.25..0.75).contains(&f) {
                return Some((Some(r.id), n, Line::Into(i)));
            }
            if f >= 0.75 && !r.collapsed && n > 0 {
                return Some((Some(r.id), n, Line::Below(i)));
            }
        }
        return Some(if f < 0.5 {
            (r.parent, r.index + 1, Line::Above(i))
        } else {
            (r.parent, r.index, Line::Below(i))
        });
    }
    Some((None, 0, Line::End))
}

fn paint_thumb(ui: &egui::Ui, rect: Rect, tex: Option<&egui::TextureHandle>, selected: bool) {
    let p = ui.painter();
    p.rect_filled(rect, 2.0, theme::CANVAS);
    if let Some(tex) = tex {
        let sz = tex.resolution_vec2();
        let k = (rect.width() / sz.x).min(rect.height() / sz.y);
        let r = Rect::from_center_size(rect.center(), sz * k);
        p.image(
            tex.id(),
            r,
            Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    }
    let c = if selected {
        theme::ACCENT
    } else {
        theme::BORDER
    };
    p.rect_stroke(rect, 2.0, Stroke::new(1.0, c), egui::StrokeKind::Inside);
}

/// Подія рядка, яку обробити після малювання списку.
enum Ev {
    Click(LayerId),
    Eye(LayerId, bool),
    Fold(LayerId),
    Menu(LayerId),
    DragStart(LayerId),
    RenameStart(LayerId),
}

pub fn show(ui: &mut egui::Ui, s: &mut Shell) {
    let Some(t) = s.tab() else {
        return;
    };
    let mut list = Vec::new();
    rows(&t.doc.layers, None, 0, t, &s.i18n, &mut list);
    let errors = s
        .renders
        .get(&t.uid)
        .map(|r| r.errors.clone())
        .unwrap_or_default();
    selected_props(ui, s);
    ui.separator();
    egui::Panel::bottom(ui.scope_id().with("layer-buttons"))
        .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(0, 4)))
        .show(ui, |ui| buttons(ui, s));
    let drag_id = ui.scope_id().with("layers-drag");
    let dragging: Option<Vec<LayerId>> = ui.data(|d| d.get_temp(drag_id));
    let interacting = ui.input(|i| i.pointer.any_down());
    let ppp = ui.pixels_per_point();
    let size_px = [(THUMB.x * ppp) as u32, (THUMB.y * ppp) as u32];
    let eye_tip = s.tr("layers-visible");
    let mut events = Vec::new();
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if list.is_empty() {
                ui.label(RichText::new(s.tr("layers-empty")).color(theme::TEXT_DIM));
            }
            ui.spacing_mut().item_spacing.y = 1.0;
            let mut rects = Vec::with_capacity(list.len());
            for r in &list {
                let w = ui.available_width();
                let (rect, resp) = ui.allocate_exact_size(vec2(w, ROW_H), Sense::click_and_drag());
                rects.push(rect);
                // Вкладені віджети — у дочірньому Ui рядка, щоб не зсувати розкладку списку.
                let mut rui =
                    ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt(("row", r.id)));
                let selected = s.tab().is_some_and(|t| t.is_selected(r.id));
                let primary = s.tab().is_some_and(|t| t.selected == Some(r.id));
                let painter = ui.painter();
                if selected {
                    let a = if primary { 90 } else { 55 };
                    painter.rect_filled(rect, 3.0, theme::ACCENT.gamma_multiply_u8(a));
                } else if resp.hovered() && dragging.is_none() {
                    painter.rect_filled(rect, 3.0, Color32::from_white_alpha(10));
                }
                let mut x = rect.left() + 2.0;
                // Око: клік — показати / сховати, Alt+клік — лише цей шар.
                let eye =
                    egui::Rect::from_min_size(egui::pos2(x, rect.top() + 4.0), vec2(22.0, 22.0));
                let eye_resp = rui
                    .put(
                        eye,
                        egui::Button::new(if r.visible { "👁" } else { " " }).frame(false),
                    )
                    .on_hover_text(&eye_tip);
                if eye_resp.clicked() {
                    events.push(Ev::Eye(r.id, rui.input(|i| i.modifiers.alt)));
                }
                x += 24.0 + r.depth as f32 * INDENT;
                let fold =
                    egui::Rect::from_min_size(egui::pos2(x, rect.top() + 6.0), vec2(14.0, 18.0));
                if r.children.is_some()
                    && rui
                        .put(
                            fold,
                            egui::Button::new(if r.collapsed { "⏵" } else { "⏷" })
                                .frame(false)
                                .small(),
                        )
                        .clicked()
                {
                    events.push(Ev::Fold(r.id));
                }
                x += 16.0;
                let th = Rect::from_min_size(egui::pos2(x, rect.center().y - THUMB.y / 2.0), THUMB);
                let tex = s.layer_thumb(r.id, size_px, interacting || dragging.is_some());
                paint_thumb(ui, th, tex.as_ref(), selected);
                x += THUMB.x + 3.0;
                if r.masked {
                    let mr = Rect::from_min_size(egui::pos2(x, th.top()), THUMB);
                    let mt = s.mask_thumb(ui.ctx(), r.id, size_px);
                    paint_thumb(ui, mr, mt.as_ref(), false);
                    x += THUMB.x + 3.0;
                }
                // Праворуч: режим / непрозорість і замок.
                let mut right = rect.right() - 4.0;
                let dim = |c: Color32| if r.visible { c } else { theme::TEXT_DIM };
                if r.locked {
                    let g = ui.painter().text(
                        egui::pos2(right, rect.center().y),
                        egui::Align2::RIGHT_CENTER,
                        "🔒",
                        egui::FontId::proportional(12.0),
                        theme::TEXT_DIM,
                    );
                    right = g.left() - 4.0;
                }
                if !r.extra.is_empty() {
                    let g = ui.painter().text(
                        egui::pos2(right, rect.center().y),
                        egui::Align2::RIGHT_CENTER,
                        &r.extra,
                        egui::FontId::proportional(11.0),
                        theme::TEXT_DIM,
                    );
                    right = g.left() - 6.0;
                }
                let name_rect = Rect::from_min_max(
                    egui::pos2(x, rect.top() + 4.0),
                    egui::pos2(right.max(x + 20.0), rect.bottom() - 4.0),
                );
                let renaming = s.layer_rename.as_ref().is_some_and(|n| n.id == r.id);
                if renaming {
                    let rn = s.layer_rename.as_mut().expect("renaming");
                    let te = rui.put(
                        name_rect,
                        egui::TextEdit::singleline(&mut rn.text).id_salt(("rename", r.id)),
                    );
                    if !rn.focused {
                        te.request_focus();
                        rn.focused = true;
                    } else if te.lost_focus() {
                        let cancel = rui.input(|i| i.key_pressed(egui::Key::Escape));
                        let rn = s.layer_rename.take().expect("renaming");
                        if !cancel {
                            s.with_tab(|t| {
                                t.rename(rn.id, &rn.text);
                            });
                        }
                    }
                } else {
                    let text = format!("{}  {}", r.icon, r.name);
                    ui.painter_at(name_rect).text(
                        egui::pos2(name_rect.left(), name_rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        text,
                        egui::FontId::proportional(13.0),
                        dim(theme::TEXT),
                    );
                }
                let label = r.name.clone();
                resp.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::Button, true, selected, &label)
                });
                if resp.double_clicked() {
                    events.push(Ev::RenameStart(r.id));
                } else if resp.clicked() {
                    events.push(Ev::Click(r.id));
                }
                if resp.secondary_clicked() {
                    events.push(Ev::Menu(r.id));
                }
                if resp.drag_started() {
                    events.push(Ev::DragStart(r.id));
                }
                if let Some((_, e)) = errors.iter().find(|(id, _)| *id == r.id) {
                    resp.clone().on_hover_text(
                        RichText::new(s.tr1("layers-error", "err", e.clone())).color(theme::WARN),
                    );
                }
                resp.context_menu(|ui| {
                    menu_items(
                        ui,
                        s,
                        &[
                            &[Act::Duplicate, Act::Delete],
                            &[Act::Group, Act::Ungroup],
                            &[Act::Rename, Act::Lock],
                        ],
                    );
                    ui.menu_button(s.tr("mask-menu-short"), |ui| mask_menu(ui, s));
                    ui.separator();
                    menu_items(ui, s, &[&[Act::Rasterize, Act::MergeDown, Act::Flatten]]);
                });
            }
            ui.add_space(4.0);
            ui.add_enabled(
                false,
                egui::Button::new(format!("🖼  {}", s.tr("layer-source")))
                    .min_size(vec2(ui.available_width(), 22.0)),
            );
            // Перетягування: лінія вставки й скидання при відпусканні.
            if let Some(ids) = &dragging {
                let pos = ui.input(|i| i.pointer.latest_pos());
                let inside = pos.is_some_and(|p| ui.clip_rect().contains(p));
                let target = pos
                    .filter(|_| inside)
                    .and_then(|p| drop_at(&list, &rects, p.y));
                let valid = |parent: Option<LayerId>| {
                    s.tab().is_some_and(|t| {
                        parent.is_none_or(|p| {
                            !ids.contains(&p) && !t.ancestors(p).iter().any(|a| ids.contains(a))
                        })
                    })
                };
                if let Some((parent, slot, line)) = target
                    && valid(parent)
                {
                    let stroke = Stroke::new(2.0, theme::ACCENT);
                    let p = ui.painter();
                    let indent = |i: usize, extra: usize| {
                        rects[i].left() + 26.0 + (list[i].depth + extra) as f32 * INDENT
                    };
                    match line {
                        Line::Above(i) => {
                            p.hline(indent(i, 0)..=rects[i].right(), rects[i].top(), stroke);
                        }
                        Line::Below(i) => {
                            let extra = usize::from(
                                list[i].children.is_some() && Some(list[i].id) == parent,
                            );
                            p.hline(
                                indent(i, extra)..=rects[i].right(),
                                rects[i].bottom(),
                                stroke,
                            );
                        }
                        Line::Into(i) => {
                            p.rect_stroke(rects[i], 3.0, stroke, egui::StrokeKind::Inside);
                        }
                        Line::End => {
                            if let Some(r) = rects.last() {
                                p.hline(r.left() + 26.0..=r.right(), r.bottom() + 1.0, stroke);
                            }
                        }
                    }
                    if ui.input(|i| i.pointer.any_released()) {
                        let ids = ids.clone();
                        s.with_tab(|t| {
                            t.move_layers(&ids, parent, slot);
                        });
                    }
                }
                if !ui.input(|i| i.pointer.any_down()) {
                    ui.data_mut(|d| d.remove::<Vec<LayerId>>(drag_id));
                }
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            }
        });
    let order: Vec<LayerId> = list.iter().map(|r| r.id).collect();
    for ev in events {
        match ev {
            Ev::Click(id) => {
                let m = ui.input(|i| i.modifiers);
                s.with_tab(|t| {
                    if m.command {
                        t.toggle_selected(id);
                    } else if m.shift {
                        t.select_range(&order, id);
                    } else {
                        t.select_only(id);
                    }
                });
            }
            Ev::Eye(id, alt) => s.with_tab(|t| {
                if alt {
                    t.solo(id);
                } else {
                    let v = t.doc.find(id).is_some_and(|l| l.visible);
                    t.set_visible(id, !v);
                }
            }),
            Ev::Fold(id) => s.with_tab(|t| {
                if !t.collapsed.remove(&id) {
                    t.collapsed.insert(id);
                }
            }),
            Ev::Menu(id) | Ev::DragStart(id) => {
                let drag = matches!(ev, Ev::DragStart(_));
                s.with_tab(|t| {
                    if !t.is_selected(id) {
                        t.select_only(id);
                    }
                });
                if drag {
                    let ids = s.tab().map(DocTab::targets).unwrap_or_default();
                    ui.data_mut(|d| d.insert_temp(drag_id, ids));
                }
            }
            Ev::RenameStart(id) => {
                let name = s.tab().and_then(|t| t.doc.find(id)).map(|l| l.name.clone());
                if let Some(name) = name {
                    s.with_tab(|t| t.select_only(id));
                    s.layer_rename = Some(Rename::new(id, name));
                }
            }
        }
    }
}
