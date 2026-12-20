//! "Library": effects, presets and lenses with live thumbnails on the current image.
//! A large drawer above the canvas (the A key, "⊞ Library", "+ Add", the menu) or
//! a docked panel ("📌"). Click — try on, double click / "Apply" — add
//! (with a selection — only in the area), Esc — close and cancel the try-on. Lenses are added
//! right away: their handles are adjusted on the canvas.
use super::falloff::LensTool;
use super::icons;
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
    /// From the resources folder: (an effect, not a preset; its index).
    Own(bool, usize),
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
            Kind::Own(fx, i) => own_key(fx, i),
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
            Kind::Own(fx, i) => own_description(s, fx, i),
        }
    }

    /// The layers to show or add (own items — see [`own`]).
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
            Kind::Style(_) | Kind::Own(..) => Vec::new(),
        }
    }
}

fn own_key(fx: bool, i: usize) -> String {
    format!("own/{}/{i}", if fx { "fx" } else { "preset" })
}

/// An own effect or preset from the resources folder.
fn own(s: &Shell, fx: bool, i: usize) -> Option<&crate::resources::Own> {
    let r = &s.resources;
    if fx {
        r.effects.get(i)
    } else {
        r.presets.get(i)
    }
}

fn own_description(s: &Shell, fx: bool, i: usize) -> String {
    own(s, fx, i).map_or_else(String::new, |o| {
        let file = o.file.file_name().unwrap_or_default().to_string_lossy();
        if o.description.is_empty() {
            s.tr1("lib-own-file", "file", file.to_string())
        } else {
            format!(
                "{}\n{}",
                o.description,
                s.tr1("lib-own-file", "file", file.to_string())
            )
        }
    })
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
                frame: None,
                round: 0.0,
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
    } else if let Some(k) = key.strip_prefix("own/") {
        let (kind, i) = k.split_once('/').unwrap_or_default();
        own_description(s, kind == "fx", i.parse().unwrap_or(usize::MAX))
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
        return s.thumb(&key, px, false, || style_thumb_layers(i, w, h));
    }
    if let Kind::Own(fx, i) = it.kind {
        let layers = own(s, fx, i).map(|o| o.layers.clone()).unwrap_or_default();
        return s.thumb(&key, px, true, || layers);
    }
    s.thumb(&key, px, true, || it.layers())
}

/// A 1:1 thumbnail in physical pixels, centred in `rect`.
pub fn paint_thumb(ui: &egui::Ui, rect: egui::Rect, tex: Option<&TextureHandle>) {
    // A thumbnail wider than a narrow tile does not spill over its neighbours.
    let p = &ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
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

/// The tile width that fills a row of `w` with whole tiles (no ragged gap on the right):
/// as many as fit at the usual size, widened to share what is left. The thumbnail keeps its
/// size (it is not re-rendered while the panel is resized), centred in the wider tile.
fn cell_width(w: f32, gap: f32) -> f32 {
    if w < TILE.x {
        return w.max(60.0).floor();
    }
    let cols = ((w + gap) / (TILE.x + gap)).floor().max(1.0);
    ((w - gap * (cols - 1.0)) / cols).floor().min(TILE.x * 2.0)
}

/// A tile: the thumbnail (only when visible — the rest are not rendered) and the label.
fn tile(ui: &mut egui::Ui, s: &mut Shell, it: &Item, selected: bool, w: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(w, TILE.y + 20.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, &it.name));
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let img = egui::Rect::from_min_size(rect.min, vec2(w, TILE.y));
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
/// The "Mine" category (own items) comes after the built-in ones.
fn category(s: &Shell) -> Option<usize> {
    match s.library_tab {
        LibTab::Effects if s.effects_mine => Some(CATEGORIES.len()),
        LibTab::Presets if s.presets_mine => Some(PresetCat::ALL.len()),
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
        LibTab::Effects => {
            s.effects_mine = i == Some(CATEGORIES.len());
            s.effects_cat = i.and_then(|i| CATEGORIES.get(i).copied());
        }
        LibTab::Presets => {
            s.presets_mine = i == Some(PresetCat::ALL.len());
            s.presets_cat = i.and_then(|i| PresetCat::ALL.get(i).copied());
        }
        LibTab::Lenses | LibTab::Styles => {}
    }
}

/// The tab's category names ("Mine" — when the resources folder has some).
fn categories(s: &Shell) -> Vec<String> {
    let mine = |has: bool| has.then(|| s.tr("lib-mine"));
    match s.library_tab {
        LibTab::Effects => CATEGORIES
            .iter()
            .map(|c| s.tr(category_key(*c)))
            .chain(mine(!s.resources.effects.is_empty()))
            .collect(),
        LibTab::Presets => PresetCat::ALL
            .iter()
            .map(|c| s.tr(c.key()))
            .chain(mine(!s.resources.presets.is_empty()))
            .collect(),
        LibTab::Lenses | LibTab::Styles => Vec::new(),
    }
}

/// The order categories are listed in: "Mine" (the last one, when there) goes first.
fn cat_order(s: &Shell, n: usize) -> Vec<usize> {
    let base = match s.library_tab {
        LibTab::Effects => CATEGORIES.len(),
        LibTab::Presets => PresetCat::ALL.len(),
        LibTab::Lenses | LibTab::Styles => n,
    };
    if n > base {
        std::iter::once(base).chain(0..base).collect()
    } else {
        (0..n).collect()
    }
}

/// The own items of a tab that match the search.
fn own_items(s: &Shell, fx: bool, hit: &dyn Fn(&str, &str) -> bool) -> Vec<(usize, Item)> {
    let (list, c) = if fx {
        (&s.resources.effects, CATEGORIES.len())
    } else {
        (&s.resources.presets, PresetCat::ALL.len())
    };
    list.iter()
        .enumerate()
        .filter(|(_, o)| hit(&o.name, &o.description.to_lowercase()))
        .map(|(i, o)| {
            (
                c,
                Item {
                    kind: Kind::Own(fx, i),
                    name: o.name.clone(),
                    group: s.tr("lib-mine"),
                },
            )
        })
        .collect()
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
            .chain(own_items(s, true, &hit))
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
            .chain(own_items(s, false, &hit))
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
    Import,
    Folder,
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
                // Chips while they take at most two rows, otherwise a drop-down list.
                let chips: f32 = std::iter::once(s.tr("pcat-all"))
                    .chain(cats.iter().cloned())
                    .map(|c| text_w(ui, &c, 14.0) + ui.spacing().button_padding.x * 2.0 + 4.0)
                    .sum();
                if chips <= ui.available_width() * 2.0 - 40.0 {
                    ui.horizontal_wrapped(|ui| category_chips(ui, s, &cats, current));
                } else {
                    category_combo(ui, s, &cats, &all, current);
                }
                ui.add_space(4.0);
            }
            let h = ui.available_height();
            tiles(ui, s, &all, current, h, &mut action);
        }
    });
    ui.separator();
    bottom_bar(ui, s, &mut action);
    run(s, action, in_drawer);
}

/// The width of `text` in `size`-point type.
fn text_w(ui: &egui::Ui, text: &str, size: f32) -> f32 {
    ui.painter()
        .layout_no_wrap(
            text.to_string(),
            egui::FontId::proportional(size),
            egui::Color32::WHITE,
        )
        .size()
        .x
}

/// The narrowest the search field gets beside the tabs.
const SEARCH_MIN: f32 = 160.0;
const TAB_TEXT: f32 = 14.5;

/// The tabs, the search and the buttons: in one row when they fit, otherwise the tabs above
/// (wrapping) and the search across the panel below; in a very narrow panel "Import…" is
/// just its icon.
fn top_bar(ui: &mut egui::Ui, s: &mut Shell, in_drawer: bool, action: &mut Option<Action>) {
    let tabs: Vec<(LibTab, String)> = LibTab::ALL
        .into_iter()
        .map(|t| (t, format!("{} ({})", s.tr(t.key()), items(s, t).len())))
        .collect();
    let pad = ui.spacing().button_padding.x * 2.0 + ui.spacing().item_spacing.x;
    let tabs_w: f32 = tabs
        .iter()
        .map(|(_, t)| text_w(ui, t, TAB_TEXT) + pad)
        .sum();
    let import = format!("{} {}", icons::FOLDER_PLUS, s.tr("lib-import"));
    let icon_w = 18.0 + pad;
    let res = s.resources.dir.is_some();
    let import_w = if res {
        text_w(ui, &import, 14.0) + pad + icon_w
    } else {
        0.0
    };
    let drawer_w = if in_drawer { 2.0 * icon_w } else { 0.0 };
    let tools_w = drawer_w + import_w + SEARCH_MIN;
    let avail = ui.available_width();
    let tab_row = |ui: &mut egui::Ui, s: &mut Shell| {
        for (t, text) in &tabs {
            let text = RichText::new(text).size(TAB_TEXT);
            if ui.selectable_label(s.library_tab == *t, text).clicked() {
                s.library_tab = *t;
            }
        }
    };
    if tabs_w + 12.0 + tools_w <= avail {
        ui.horizontal(|ui| {
            tab_row(ui, s);
            ui.add_space(12.0);
            tools(ui, s, in_drawer, true, action);
        });
    } else {
        ui.horizontal_wrapped(|ui| tab_row(ui, s));
        let full = drawer_w + import_w + 200.0 <= avail;
        ui.horizontal(|ui| tools(ui, s, in_drawer, full, action));
    }
}

/// The search field and the buttons, from the right; `full`: "Import…" with its name.
fn tools(
    ui: &mut egui::Ui,
    s: &mut Shell,
    in_drawer: bool,
    full: bool,
    action: &mut Option<Action>,
) {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if in_drawer {
            if ui
                .add(egui::Button::new(icons::CLOSE).frame(false))
                .on_hover_text(s.tr("lib-close"))
                .clicked()
            {
                *action = Some(Action::Close);
            }
            if ui
                .add(egui::Button::new(icons::PIN).frame(false))
                .on_hover_text(s.tr("lib-pin"))
                .clicked()
            {
                *action = Some(Action::Pin);
            }
        }
        if s.resources.dir.is_some() {
            if ui
                .add(egui::Button::new(icons::FOLDER_OPEN).frame(false))
                .on_hover_text(s.tr("lib-res-folder"))
                .clicked()
            {
                *action = Some(Action::Folder);
            }
            let label = if full {
                format!("{} {}", icons::FOLDER_PLUS, s.tr("lib-import"))
            } else {
                icons::FOLDER_PLUS.to_string()
            };
            if ui
                .button(label)
                .on_hover_text(s.tr("lib-import-tip"))
                .clicked()
            {
                *action = Some(Action::Import);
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
                .hint_text(format!("{} {hint}", icons::SEARCH))
                .desired_width(ui.available_width().min(320.0)),
        );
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
    for i in cat_order(s, cats.len()) {
        let name = &cats[i];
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
        .then(|| {
            CATEGORIES
                .get(i)
                .and_then(|c| widgets::section_starting(*c))
        })
        .flatten()
}

/// The categories as a drop-down list (in a narrow panel).
fn category_combo(
    ui: &mut egui::Ui,
    s: &mut Shell,
    cats: &[String],
    all: &[(usize, Item)],
    current: Option<usize>,
) {
    let name = match current {
        Some(i) => cats.get(i).cloned().unwrap_or_default(),
        None => s.tr("pcat-all"),
    };
    let n = all
        .iter()
        .filter(|(c, _)| current.is_none_or(|i| *c == i))
        .count();
    let w = ui.available_width();
    egui::ComboBox::from_id_salt(("lib-cat", s.library_tab as u8))
        .width(w)
        .height(420.0)
        .selected_text(format!("{name} ({n})"))
        .show_ui(ui, |ui| {
            ui.set_min_width(w - 12.0);
            category_list(ui, s, cats, all, current);
        });
}

fn category_chips(ui: &mut egui::Ui, s: &mut Shell, cats: &[String], current: Option<usize>) {
    ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
    if ui
        .selectable_label(current.is_none(), s.tr("pcat-all"))
        .clicked()
    {
        set_category(s, None);
    }
    for i in cat_order(s, cats.len()) {
        let name = &cats[i];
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
            // Stable by category: in "All" mode each group is one block, own items first.
            shown.sort_by_key(|&i| (!matches!(all[i].1.kind, Kind::Own(..)), all[i].0));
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
                    let cell = cell_width(ui.available_width(), 8.0);
                    for &i in &shown[start..end] {
                        let it = &all[i].1;
                        let on = trying.as_deref() == Some(&it.key());
                        let r = tile(ui, s, it, on, cell);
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
                    .button(format!("{} {}", icons::DICE, s.tr("preset-random")))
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
        Kind::Own(fx, i) => {
            let o = own(s, fx, i)?;
            let add = match o.layers.as_slice() {
                [one] if fx => Addition::Layer(Box::new(one.clone())),
                _ => Addition::Group {
                    name: o.name.clone(),
                    layers: o.layers.clone(),
                },
            };
            Some((own_key(fx, i), add))
        }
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
        Action::Import => s.import_resources(),
        Action::Folder => {
            if let Some(d) = &s.resources.dir {
                crate::resources::show_folder(d);
            }
        }
    }
}

fn save_preset(s: &mut Shell) {
    let Some(t) = s.tab() else { return };
    let json = Preset::from_layers(PresetKind::Stack, &t.doc.layers).to_json();
    let mut dlg = rfd::FileDialog::new()
        .add_filter(s.tr("dlg-preset"), &["gcpreset"])
        .set_file_name("preset.gcpreset");
    // Saved among the own presets, they show up under "Mine".
    if let Some(d) = s.resources.sub(crate::resources::PRESETS) {
        dlg = dlg.set_directory(d);
    }
    let Some(path) = dlg.save_file() else {
        return;
    };
    match std::fs::write(&path, json) {
        Ok(()) => {
            let m = s.tr1("msg-saved", "file", path.display().to_string());
            s.notify(m, false);
            s.reload_resources();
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
