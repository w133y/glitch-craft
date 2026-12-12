//! "Library": effects, presets and lenses with live thumbnails on the current image.
//! A large drawer above the canvas (the A key, "⊞ Library", "+ Add", the menu) or
//! a docked panel ("📌"). Click — try on, double click / "Apply" — add
//! (with a selection — only in the area), Esc — close and cancel the try-on. Lenses are added
//! right away: their handles are adjusted on the canvas.
use super::falloff::LensTool;
use super::widgets::{self, CATEGORIES, category_key};
use crate::presets::{BUILTIN, PresetCat};
use crate::state::Addition;
use crate::styles::BUILTIN as STYLES;
use crate::{Shell, theme};
use eframe::egui::{self, RichText, Sense, TextureHandle, vec2};
use gc_core::preset::{Preset, PresetKind};
use gc_core::{EffectInstance, Layer, LayerKind};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LibTab {
    #[default]
    Effects,
    Presets,
    Lenses,
    Styles,
}

impl LibTab {
    pub const ALL: [LibTab; 4] = [
        LibTab::Effects,
        LibTab::Presets,
        LibTab::Lenses,
        LibTab::Styles,
    ];

    pub fn key(self) -> &'static str {
        match self {
            LibTab::Effects => "lib-effects",
            LibTab::Presets => "lib-presets",
            LibTab::Lenses => "lib-lenses",
            LibTab::Styles => "lib-styles",
        }
    }
}

/// The tile thumbnail size.
pub const TILE: egui::Vec2 = vec2(150.0, 100.0);
const BIG: egui::Vec2 = vec2(280.0, 190.0);
/// The category column width (in a narrow panel — chips above the grid).
const CATS_W: f32 = 170.0;
const BOTTOM_H: f32 = 62.0;

#[derive(Clone, Copy)]
enum Kind {
    Effect(&'static str),
    Preset(usize),
    Lens(LensTool),
    Style(usize),
}

struct Item {
    kind: Kind,
    name: String,
    /// A group heading in "All" mode.
    group: String,
}

impl Item {
    /// The try-on key (for highlighting the tile).
    fn key(&self) -> String {
        match self.kind {
            Kind::Effect(id) => fx_key(id),
            Kind::Preset(i) => preset_key(BUILTIN[i].key),
            Kind::Lens(l) => format!("lens/{}", l.key()),
            Kind::Style(i) => style_key(STYLES[i].key),
        }
    }

    fn description(&self, s: &Shell) -> String {
        match self.kind {
            Kind::Effect(id) => gc_algos::get(id)
                .map(|e| widgets::fx_description(&s.i18n, e.meta()))
                .unwrap_or_default(),
            Kind::Preset(i) => s.tr(&format!("pdesc-{}", BUILTIN[i].key)),
            Kind::Lens(l) => s.tr(&l.tip_key()),
            Kind::Style(i) => s.tr(&format!("lsdesc-{}", STYLES[i].key)),
        }
    }

    fn layers(&self) -> Vec<Layer> {
        match self.kind {
            Kind::Effect(id) => {
                let mut e = EffectInstance::new(id);
                e.params = crate::state::default_params(id);
                vec![Layer::new(1, id, LayerKind::Effect(Box::new(e)))]
            }
            Kind::Preset(i) => (BUILTIN[i].layers)(),
            Kind::Lens(l) => {
                let (adj, falloff) = l.layer();
                let mut layer = Layer::new(1, l.key(), LayerKind::Adjustment(adj));
                layer.falloff = Some(falloff);
                vec![layer]
            }
            // The style thumbnail is built in `thumb` (it needs the size).
            Kind::Style(_) => Vec::new(),
        }
    }
}

pub fn style_key(key: &str) -> String {
    format!("style/{key}")
}

/// Style thumbnail layers: a dark background and "Aa" with the style within `w × h`.
fn style_thumb_layers(i: usize, w: u32, h: u32) -> Vec<Layer> {
    let bg = gc_core::Image::from_pixel(w, h, image::Rgba([46, 50, 60, 255]));
    let size = h as f32 * 0.62;
    let text = gc_core::TextLayer {
        text: "Aa".into(),
        size,
        x: w as f32 / 2.0,
        y: h as f32 / 2.0,
        font: gc_core::FontRef {
            family: String::new(),
            bold: true,
            italic: false,
        },
        fill: gc_core::Fill::Solid {
            color: gc_palette::Rgb(235, 235, 240),
        },
        ..Default::default()
    };
    let mut t = Layer::new(2, "Aa", LayerKind::Text(Box::new(text)));
    t.style = Some(Box::new((STYLES[i].make)().scaled(size / 96.0)));
    vec![
        Layer::new(
            1,
            "bg",
            LayerKind::Image(gc_core::ImageLayer {
                image: bg.into(),
                x: 0,
                y: 0,
            }),
        ),
        t,
    ]
}

pub fn fx_key(id: &str) -> String {
    format!("fx/{id}")
}

pub fn preset_key(key: &str) -> String {
    format!("preset/{key}")
}

/// A description of what is being tried on now (by the try-on key).
fn try_on_description(s: &Shell, key: &str) -> String {
    if let Some(id) = key.strip_prefix("fx/") {
        gc_algos::get(id)
            .map(|e| widgets::fx_description(&s.i18n, e.meta()))
            .unwrap_or_default()
    } else if let Some(k) = key.strip_prefix("preset/") {
        s.tr(&format!("pdesc-{k}"))
    } else if let Some(k) = key.strip_prefix("style/") {
        s.tr(&format!("lsdesc-{k}"))
    } else {
        s.tr("preset-random-tip")
    }
}

fn thumb(ui: &egui::Ui, s: &mut Shell, it: &Item, size: egui::Vec2) -> Option<TextureHandle> {
    let ppp = ui.ctx().pixels_per_point();
    let px = [(size.x * ppp) as u32, (size.y * ppp) as u32];
    let uid = s.tab()?.uid;
    let key = format!("lib/{uid}/{}/{}x{}", it.key(), px[0], px[1]);
    if let Kind::Style(i) = it.kind {
        // The thumbnail source size — the document fitted into `px`.
        let t = s.tab()?;
        let k = (px[0] as f32 / t.doc.width as f32)
            .min(px[1] as f32 / t.doc.height as f32)
            .min(1.0);
        let w = ((t.doc.width as f32 * k).round() as u32).max(1);
        let h = ((t.doc.height as f32 * k).round() as u32).max(1);
        return s.thumb(&key, px, || style_thumb_layers(i, w, h));
    }
    s.thumb(&key, px, || it.layers())
}

/// A 1:1 thumbnail in physical pixels, centred in `rect`.
pub fn paint_thumb(ui: &egui::Ui, rect: egui::Rect, tex: Option<&TextureHandle>) {
    let p = ui.painter();
    p.rect_filled(rect, 3.0, theme::CANVAS);
    match tex {
        Some(t) => {
            let ppp = ui.ctx().pixels_per_point();
            let [w, h] = t.resolution();
            let r = egui::Rect::from_center_size(rect.center(), vec2(w as f32, h as f32) / ppp);
            p.image(
                t.id(),
                r,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        }
        None => {
            p.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "…",
                egui::FontId::proportional(16.0),
                theme::TEXT_DIM,
            );
        }
    }
}

/// A tile: the thumbnail (only when visible — the rest are not rendered) and the label.
fn tile(ui: &mut egui::Ui, s: &mut Shell, it: &Item, selected: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(TILE.x, TILE.y + 20.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, &it.name));
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let img = egui::Rect::from_min_size(rect.min, TILE);
    let tex = thumb(ui, s, it, TILE);
    paint_thumb(ui, img, tex.as_ref());
    let stroke = if selected {
        egui::Stroke::new(2.0, theme::ACCENT)
    } else if resp.hovered() {
        egui::Stroke::new(1.0, theme::TEXT)
    } else {
        egui::Stroke::new(1.0, theme::BORDER)
    };
    ui.painter()
        .rect_stroke(img, 3.0, stroke, egui::StrokeKind::Inside);
    let color = if selected { theme::ACCENT } else { theme::TEXT };
    let text_rect = egui::Rect::from_min_max(egui::pos2(rect.min.x, img.max.y), rect.max);
    ui.painter().with_clip_rect(text_rect).text(
        text_rect.center(),
        egui::Align2::CENTER_CENTER,
        &it.name,
        egui::FontId::proportional(12.0),
        color,
    );
    resp
}

fn tooltip(ui: &mut egui::Ui, s: &mut Shell, it: &Item) {
    let big = thumb(ui, s, it, BIG);
    let (rect, _) = ui.allocate_exact_size(BIG, Sense::hover());
    paint_thumb(ui, rect, big.as_ref());
    ui.label(RichText::new(&it.name).strong());
    ui.set_max_width(BIG.x);
    ui.label(it.description(s));
}

/// The selected tab's category: an index into the category list (`None` — all).
fn category(s: &Shell) -> Option<usize> {
    match s.library_tab {
        LibTab::Effects => s
            .effects_cat
            .and_then(|c| CATEGORIES.iter().position(|x| *x == c)),
        LibTab::Presets => s
            .presets_cat
            .and_then(|c| PresetCat::ALL.iter().position(|x| *x == c)),
        LibTab::Lenses | LibTab::Styles => None,
    }
}

fn set_category(s: &mut Shell, i: Option<usize>) {
    match s.library_tab {
        LibTab::Effects => s.effects_cat = i.map(|i| CATEGORIES[i]),
        LibTab::Presets => s.presets_cat = i.map(|i| PresetCat::ALL[i]),
        LibTab::Lenses | LibTab::Styles => {}
    }
}

/// The tab's category names.
fn categories(s: &Shell) -> Vec<String> {
    match s.library_tab {
        LibTab::Effects => CATEGORIES.iter().map(|c| s.tr(category_key(*c))).collect(),
        LibTab::Presets => PresetCat::ALL.iter().map(|c| s.tr(c.key())).collect(),
        LibTab::Lenses | LibTab::Styles => Vec::new(),
    }
}

/// All items of the tab that match the search: (category index, item).
fn items(s: &Shell, tab: LibTab) -> Vec<(usize, Item)> {
    let q = match tab {
        LibTab::Presets => s.presets_filter.to_lowercase(),
        _ => s.effects_filter.to_lowercase(),
    };
    let hit = |a: &str, b: &str| q.is_empty() || a.to_lowercase().contains(&q) || b.contains(&q);
    match tab {
        LibTab::Effects => CATEGORIES
            .iter()
            .enumerate()
            .flat_map(|(c, &cat)| {
                widgets::effects_in(cat)
                    .into_iter()
                    .filter(|m| hit(m.name, m.id))
                    .map(move |m| (c, m))
            })
            .map(|(c, m)| {
                (
                    c,
                    Item {
                        kind: Kind::Effect(m.id),
                        name: m.name.into(),
                        group: s.tr(category_key(m.category)),
                    },
                )
            })
            .collect(),
        LibTab::Presets => (0..BUILTIN.len())
            .filter_map(|i| {
                let p = &BUILTIN[i];
                let name = s.tr(&format!("preset-{}", p.key));
                let desc = s.tr(&format!("pdesc-{}", p.key)).to_lowercase();
                hit(&name, &desc).then(|| {
                    let c = PresetCat::ALL.iter().position(|c| *c == p.cat).unwrap_or(0);
                    (
                        c,
                        Item {
                            kind: Kind::Preset(i),
                            name,
                            group: s.tr(p.cat.key()),
                        },
                    )
                })
            })
            .collect(),
        LibTab::Lenses => LensTool::ALL
            .iter()
            .filter_map(|&l| {
                let name = s.tr(l.key());
                hit(&name, "").then(|| {
                    (
                        0,
                        Item {
                            kind: Kind::Lens(l),
                            name,
                            group: String::new(),
                        },
                    )
                })
            })
            .collect(),
        LibTab::Styles => (0..STYLES.len())
            .filter_map(|i| {
                let name = s.tr(&format!("lstyle-{}", STYLES[i].key));
                hit(&name, STYLES[i].key).then(|| {
                    (
                        0,
                        Item {
                            kind: Kind::Style(i),
                            name,
                            group: String::new(),
                        },
                    )
                })
            })
            .collect(),
    }
}

/// The user's choice in the library.
enum Action {
    TryOn(Item),
    Add(Item),
    Apply,
    Cancel,
    Close,
    Pin,
    Random,
    Save,
    Load,
}

/// The drawer above the canvas (if open and not docked).
pub fn drawer(ui: &egui::Ui, s: &mut Shell, canvas: egui::Rect) {
    if !s.library_open {
        return;
    }
    let h = (canvas.height() * 0.7)
        .max(300.0)
        .min(canvas.height() - 16.0);
    let size = vec2(canvas.width() - 16.0, h);
    egui::Area::new(egui::Id::unique("library-drawer"))
        .order(egui::Order::Foreground)
        .fixed_pos(canvas.min + vec2(8.0, 8.0))
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style())
                .fill(theme::PANEL)
                .inner_margin(8)
                .show(ui, |ui| {
                    let inner = size - vec2(16.0, 16.0);
                    ui.set_min_size(inner);
                    ui.set_max_size(inner);
                    content(ui, s, true);
                });
        });
}

/// The docked "Library" panel.
pub fn show(ui: &mut egui::Ui, s: &mut Shell) {
    content(ui, s, false);
}

fn content(ui: &mut egui::Ui, s: &mut Shell, in_drawer: bool) {
    let mut action = None;
    top_bar(ui, s, in_drawer, &mut action);
    ui.separator();
    if s.tab().is_none() {
        ui.label(RichText::new(s.tr("effects-no-doc")).color(theme::TEXT_DIM));
        run(s, action, in_drawer);
        return;
    }
    let body_h = (ui.available_height() - BOTTOM_H).max(80.0);
    let wide = ui.available_width() >= 520.0;
    let all = items(s, s.library_tab);
    let cats = categories(s);
    let current = category(s);
    let w = ui.available_width();
    ui.allocate_ui(vec2(w, body_h), |ui| {
        if wide && !cats.is_empty() {
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(CATS_W);
                    egui::ScrollArea::vertical()
                        .id_salt("lib-cats")
                        .max_height(body_h)
                        .auto_shrink([false, false])
                        .show(ui, |ui| category_list(ui, s, &cats, &all, current));
                });
                ui.separator();
                ui.vertical(|ui| tiles(ui, s, &all, current, body_h, &mut action));
            });
        } else {
            if !cats.is_empty() {
                ui.horizontal_wrapped(|ui| category_chips(ui, s, &cats, current));
            }
            let h = ui.available_height();
            tiles(ui, s, &all, current, h, &mut action);
        }
    });
    ui.separator();
    bottom_bar(ui, s, &mut action);
    run(s, action, in_drawer);
}

fn top_bar(ui: &mut egui::Ui, s: &mut Shell, in_drawer: bool, action: &mut Option<Action>) {
    ui.horizontal(|ui| {
        for t in LibTab::ALL {
            let n = items(s, t).len();
            let text = RichText::new(format!("{} ({n})", s.tr(t.key()))).size(14.5);
            if ui.selectable_label(s.library_tab == t, text).clicked() {
                s.library_tab = t;
            }
        }
        ui.add_space(12.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if in_drawer {
                if ui
                    .add(egui::Button::new("✖").frame(false))
                    .on_hover_text(s.tr("lib-close"))
                    .clicked()
                {
                    *action = Some(Action::Close);
                }
                if ui
                    .add(egui::Button::new("📌").frame(false))
                    .on_hover_text(s.tr("lib-pin"))
                    .clicked()
                {
                    *action = Some(Action::Pin);
                }
            }
            let hint = s.tr(match s.library_tab {
                LibTab::Presets => "presets-search",
                _ => "effects-search",
            });
            let text = match s.library_tab {
                LibTab::Presets => &mut s.presets_filter,
                _ => &mut s.effects_filter,
            };
            ui.add(
                egui::TextEdit::singleline(text)
                    .hint_text(format!("🔍 {hint}"))
                    .desired_width(ui.available_width().min(320.0)),
            );
        });
    });
}

fn category_list(
    ui: &mut egui::Ui,
    s: &mut Shell,
    cats: &[String],
    all: &[(usize, Item)],
    current: Option<usize>,
) {
    let w = ui.available_width();
    let row = |ui: &mut egui::Ui, on: bool, name: &str, n: usize| {
        ui.add(egui::Button::selectable(on, format!("{name} ({n})")).min_size(vec2(w, 24.0)))
            .clicked()
    };
    if row(ui, current.is_none(), &s.tr("pcat-all"), all.len()) {
        set_category(s, None);
    }
    for (i, name) in cats.iter().enumerate() {
        let n = all.iter().filter(|(c, _)| *c == i).count();
        if let Some(k) = section_heading(s, i) {
            ui.add_space(6.0);
            ui.label(
                RichText::new(s.tr(k))
                    .small()
                    .strong()
                    .color(theme::TEXT_DIM),
            );
        }
        if n > 0 && row(ui, current == Some(i), name, n) {
            set_category(s, Some(i));
        }
    }
}

/// The section heading shown before category `i` of the effects list.
fn section_heading(s: &Shell, i: usize) -> Option<&'static str> {
    (s.library_tab == LibTab::Effects)
        .then(|| widgets::section_starting(CATEGORIES[i]))
        .flatten()
}

fn category_chips(ui: &mut egui::Ui, s: &mut Shell, cats: &[String], current: Option<usize>) {
    ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
    if ui
        .selectable_label(current.is_none(), s.tr("pcat-all"))
        .clicked()
    {
        set_category(s, None);
    }
    for (i, name) in cats.iter().enumerate() {
        if ui.selectable_label(current == Some(i), name).clicked() {
            set_category(s, (current != Some(i)).then_some(i));
        }
    }
}

fn tiles(
    ui: &mut egui::Ui,
    s: &mut Shell,
    all: &[(usize, Item)],
    current: Option<usize>,
    h: f32,
    action: &mut Option<Action>,
) {
    let trying = s.try_on.as_ref().map(|t| t.key.clone());
    let mut clicked: Option<(usize, bool)> = None;
    egui::ScrollArea::vertical()
        .id_salt(("lib-tiles", s.library_tab as u8))
        .max_height(h)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let mut shown: Vec<usize> = (0..all.len())
                .filter(|&i| current.is_none_or(|c| all[i].0 == c))
                .collect();
            // Stable by category: in "All" mode each group is one block.
            shown.sort_by_key(|&i| all[i].0);
            if shown.is_empty() {
                ui.label(RichText::new(s.tr("presets-none-found")).color(theme::TEXT_DIM));
            }
            let mut group: Option<&str> = None;
            let mut start = 0;
            // Groups (in "All" mode) — a heading and wrapping tiles.
            while start < shown.len() {
                let g = all[shown[start]].1.group.as_str();
                let end = shown[start..]
                    .iter()
                    .position(|&i| current.is_none() && all[i].1.group != g)
                    .map_or(shown.len(), |p| start + p);
                if current.is_none() && !g.is_empty() && group != Some(g) {
                    if let Some(k) = section_heading(s, all[shown[start]].0) {
                        ui.add_space(4.0);
                        ui.label(RichText::new(s.tr(k).to_uppercase()).size(15.0).strong());
                    }
                    ui.label(RichText::new(g).strong().color(theme::TEXT_DIM));
                    group = Some(g);
                }
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                    for &i in &shown[start..end] {
                        let it = &all[i].1;
                        let on = trying.as_deref() == Some(&it.key());
                        let r = tile(ui, s, it, on);
                        if r.clicked() || r.double_clicked() {
                            clicked = Some((i, r.double_clicked()));
                        }
                        r.on_hover_ui(|ui| tooltip(ui, s, it));
                    }
                });
                ui.add_space(6.0);
                start = end;
            }
        });
    if let Some((i, now)) = clicked {
        let it = Item {
            kind: all[i].1.kind,
            name: all[i].1.name.clone(),
            group: String::new(),
        };
        *action = Some(if now || matches!(it.kind, Kind::Lens(_)) {
            Action::Add(it)
        } else {
            Action::TryOn(it)
        });
    }
}

/// At the bottom: what is being tried on (or a hint), the buttons under it.
fn bottom_bar(ui: &mut egui::Ui, s: &mut Shell, action: &mut Option<Action>) {
    let trying = s.try_on.as_ref().map(|t| (t.key.clone(), t.label.clone()));
    match &trying {
        Some((key, label)) => {
            ui.horizontal(|ui| {
                ui.label(RichText::new(label).strong().color(theme::ACCENT));
                ui.add(
                    egui::Label::new(
                        RichText::new(try_on_description(s, key))
                            .small()
                            .color(theme::TEXT_DIM),
                    )
                    .truncate(),
                );
            });
        }
        None => {
            let has_selection = s.tab().is_some_and(|t| t.selection.is_some());
            let hint = match (s.library_tab, has_selection) {
                (LibTab::Lenses, _) => s.tr("lib-lens-hint"),
                (LibTab::Styles, _) => s.tr("lib-style-hint"),
                (_, true) => s.tr("effects-hint-selection"),
                (_, false) => s.tr("lib-hint"),
            };
            let color = if has_selection {
                theme::ACCENT
            } else {
                theme::TEXT_DIM
            };
            ui.add(egui::Label::new(RichText::new(hint).small().color(color)).truncate());
        }
    }
    if trying.is_none() && s.library_tab != LibTab::Presets {
        return;
    }
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if trying.is_some() {
                if ui.button(s.tr("tryon-cancel")).clicked() {
                    *action = Some(Action::Cancel);
                }
                let apply = egui::Button::new(
                    RichText::new(s.tr("tryon-apply")).color(egui::Color32::WHITE),
                )
                .fill(theme::ACCENT);
                if ui.add(apply).clicked() {
                    *action = Some(Action::Apply);
                }
            }
            if s.library_tab == LibTab::Presets {
                if ui.button(s.tr("presets-load")).clicked() {
                    *action = Some(Action::Load);
                }
                if ui.button(s.tr("presets-save")).clicked() {
                    *action = Some(Action::Save);
                }
                if ui
                    .button(format!("🎲 {}", s.tr("preset-random")))
                    .on_hover_text(s.tr("preset-random-tip"))
                    .clicked()
                {
                    *action = Some(Action::Random);
                }
            }
        });
    });
}

fn addition(s: &Shell, it: &Item) -> Option<(String, Addition)> {
    match it.kind {
        Kind::Effect(id) => Some((fx_key(id), Addition::Effect(id.into()))),
        Kind::Preset(i) => {
            let p = &BUILTIN[i];
            let name = s.tr(&format!("preset-{}", p.key));
            Some((
                preset_key(p.key),
                Addition::Group {
                    name,
                    layers: (p.layers)(),
                },
            ))
        }
        Kind::Lens(_) => None,
        Kind::Style(i) => Some((
            style_key(STYLES[i].key),
            Addition::Style(Box::new((STYLES[i].make)())),
        )),
    }
}

/// Whether there is a selected unlocked layer a style can be tried on.
fn style_target(s: &Shell) -> bool {
    s.tab()
        .is_some_and(|t| t.selected.is_some_and(|id| !t.is_locked(id)))
}

fn run(s: &mut Shell, action: Option<Action>, in_drawer: bool) {
    let Some(a) = action else { return };
    match a {
        Action::TryOn(it) | Action::Add(it)
            if matches!(it.kind, Kind::Style(_)) && !style_target(s) =>
        {
            let m = s.tr("msg-select-layer");
            s.notify(m, true);
        }
        Action::TryOn(it) => {
            if let Some((key, add)) = addition(s, &it) {
                s.set_try_on(&key, it.name, add);
            }
        }
        Action::Add(it) => {
            if let Kind::Lens(l) = it.kind {
                s.cancel_try_on();
                s.with_tab(|t| {
                    t.add_lens_tool(l, &it.name);
                });
            } else if let Some((key, add)) = addition(s, &it) {
                s.set_try_on(&key, it.name, add);
                s.apply_try_on();
            }
            if in_drawer {
                s.library_open = false;
            }
            s.focus_panel = Some(super::Panel::Inspector);
        }
        Action::Apply => {
            s.apply_try_on();
            if in_drawer {
                s.library_open = false;
            }
        }
        Action::Cancel => s.cancel_try_on(),
        Action::Close => {
            s.cancel_try_on();
            s.library_open = false;
        }
        Action::Pin => {
            s.library_open = false;
            s.focus_panel = Some(super::Panel::Library);
        }
        Action::Random => {
            let seed = crate::random::fresh_seed();
            let name = s.tr("preset-random");
            let addition = Addition::Group {
                name: name.clone(),
                layers: crate::random::random_style(seed),
            };
            s.set_try_on(&format!("random/{seed}"), name, addition);
        }
        Action::Save => save_preset(s),
        Action::Load => load_preset(s),
    }
}

fn save_preset(s: &mut Shell) {
    let Some(t) = s.tab() else { return };
    let json = Preset::from_layers(PresetKind::Stack, &t.doc.layers).to_json();
    let Some(path) = rfd::FileDialog::new()
        .add_filter(s.tr("dlg-preset"), &["gcpreset"])
        .set_file_name("preset.gcpreset")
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

fn load_preset(s: &mut Shell) {
    let Some(path) = rfd::FileDialog::new()
        .add_filter(s.tr("dlg-preset"), &["gcpreset", "json"])
        .pick_file()
    else {
        return;
    };
    let name = path
        .file_stem()
        .map_or_else(String::new, |n| n.to_string_lossy().to_string());
    let loaded = std::fs::read_to_string(&path)
        .map_err(|e| e.to_string())
        .and_then(|txt| Preset::from_json(&txt).map_err(|e| e.to_string()));
    match loaded {
        Ok((p, mut warnings)) => {
            let mut layers = p.layers;
            warnings.extend(gc_algos::sanitize_layers(&mut layers));
            s.with_tab(|t| {
                t.add_group(&name, layers);
            });
            if !warnings.is_empty() {
                let m = s.tr1("msg-warnings", "n", warnings.len());
                s.notify(format!("{m}: {}", warnings.join("; ")), true);
            }
        }
        Err(e) => {
            let m = s.i18n.tr_args(
                "msg-open-failed",
                &[("file", name.into()), ("err", e.into())],
            );
            s.notify(m, true);
        }
    }
}
