//! Панель «Ефекти»: галерея живих мініатюр (ефект на поточному зображенні) або список.
//! Клік — застосувати до вибраного шару-ефекту (або новий шар); Ctrl+клік — новий шар.
//! Якщо є виділення — новий шар з маскою виділення.
use super::widgets::{self, CATEGORIES, category_key};
use crate::{Shell, theme};
use eframe::egui::{self, RichText, Sense, TextureHandle, vec2};
use gc_algos::EffectMeta;
use gc_core::{EffectInstance, Layer, LayerKind};
use gc_palette::Palette;

const TILE: egui::Vec2 = vec2(100.0, 70.0);
const BIG: egui::Vec2 = vec2(280.0, 190.0);

/// Налаштування, з якими показуються мініатюри: палітра й глибина вибраного шару-ефекту.
struct Look {
    palette: Palette,
    depth: usize,
}

fn thumb_layers(id: &str, look: &Look) -> Vec<Layer> {
    let mut e = EffectInstance::new(id);
    e.params = crate::state::default_params(id);
    e.palette = look.palette.clone();
    e.color_depth = look.depth;
    vec![Layer::new(1, id, LayerKind::Effect(Box::new(e)))]
}

fn px(ui: &egui::Ui, size: egui::Vec2) -> [u32; 2] {
    let ppp = ui.ctx().pixels_per_point();
    [(size.x * ppp) as u32, (size.y * ppp) as u32]
}

fn effect_thumb(
    ui: &egui::Ui,
    s: &mut Shell,
    m: &EffectMeta,
    look: &Look,
    size: egui::Vec2,
) -> Option<TextureHandle> {
    let px = px(ui, size);
    let uid = s.tab()?.uid;
    let key = format!(
        "fx/{uid}/{}/{}/{}/{}x{}",
        m.id, look.palette.name, look.depth, px[0], px[1]
    );
    s.thumb(&key, px, || thumb_layers(m.id, look))
}

/// Мініатюра 1:1 у фізичних пікселях, по центру `rect`.
pub fn paint_thumb(ui: &egui::Ui, rect: egui::Rect, tex: Option<&TextureHandle>) {
    let p = ui.painter();
    p.rect_filled(rect, 2.0, theme::CANVAS);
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

fn tooltip(ui: &mut egui::Ui, s: &mut Shell, m: &EffectMeta, look: &Look, hint: &str) {
    let big = effect_thumb(ui, s, m, look, BIG);
    let (rect, _) = ui.allocate_exact_size(BIG, Sense::hover());
    paint_thumb(ui, rect, big.as_ref());
    ui.label(RichText::new(m.name).strong());
    ui.set_max_width(BIG.x);
    ui.label(widgets::fx_description(&s.i18n, m));
    ui.label(RichText::new(hint).small().color(theme::TEXT_DIM));
}

/// Плитка: мініатюра + підпис. Повертає відповідь на клік.
pub fn tile(
    ui: &mut egui::Ui,
    tex: Option<&TextureHandle>,
    name: &str,
    selected: bool,
) -> egui::Response {
    tile_sized(ui, tex, name, selected, TILE)
}

/// Плитка заданого розміру мініатюри (підпис — під нею).
pub fn tile_sized(
    ui: &mut egui::Ui,
    tex: Option<&TextureHandle>,
    name: &str,
    selected: bool,
    size: egui::Vec2,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(size.x, size.y + 18.0), Sense::click());
    let img = egui::Rect::from_min_size(rect.min, size);
    paint_thumb(ui, img, tex);
    let stroke = if selected {
        egui::Stroke::new(2.0, theme::ACCENT)
    } else if resp.hovered() {
        egui::Stroke::new(1.0, theme::TEXT)
    } else {
        egui::Stroke::new(1.0, theme::BORDER)
    };
    ui.painter()
        .rect_stroke(img, 2.0, stroke, egui::StrokeKind::Inside);
    let color = if selected { theme::ACCENT } else { theme::TEXT };
    let text_rect = egui::Rect::from_min_max(egui::pos2(rect.min.x, img.max.y), rect.max);
    ui.painter().with_clip_rect(text_rect).text(
        text_rect.center(),
        egui::Align2::CENTER_CENTER,
        name,
        egui::FontId::proportional(11.5),
        color,
    );
    resp
}

pub const TILE_SIZE: egui::Vec2 = TILE;

pub fn show(ui: &mut egui::Ui, s: &mut Shell) {
    ui.horizontal(|ui| {
        let hint = s.tr("effects-search");
        ui.add(
            egui::TextEdit::singleline(&mut s.effects_filter)
                .hint_text(hint)
                .desired_width(ui.available_width() - 60.0),
        );
        if ui
            .add(egui::Button::new("⊞").selected(s.effects_grid))
            .on_hover_text(s.tr("effects-grid"))
            .clicked()
        {
            s.effects_grid = true;
        }
        if ui
            .add(egui::Button::new("☰").selected(!s.effects_grid))
            .on_hover_text(s.tr("effects-list"))
            .clicked()
        {
            s.effects_grid = false;
        }
    });
    let has_selection = s.tab().is_some_and(|t| t.selection.is_some());
    let hint = if has_selection {
        s.tr("effects-hint-selection")
    } else {
        s.tr("effects-hint")
    };
    ui.label(RichText::new(&hint).small().color(if has_selection {
        theme::ACCENT
    } else {
        theme::TEXT_DIM
    }));
    ui.separator();
    if s.tab().is_none() {
        ui.label(RichText::new(s.tr("effects-no-doc")).color(theme::TEXT_DIM));
        return;
    }
    // Мініатюри показують те, що додасть «Застосувати»: ефект із типовими налаштуваннями.
    let look = {
        let d = EffectInstance::default();
        Look {
            palette: d.palette,
            depth: d.color_depth,
        }
    };
    let trying = s.try_on.as_ref().map(|t| t.key.clone());
    let filter = s.effects_filter.to_lowercase();
    let grid = s.effects_grid;
    // (id, назва, застосувати одразу — подвійний клік)
    let mut action: Option<(&'static str, &'static str, bool)> = None;
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for cat in CATEGORIES {
                let items: Vec<&EffectMeta> = gc_algos::all()
                    .iter()
                    .map(|e| e.meta())
                    .filter(|m| m.category == cat)
                    .filter(|m| filter.is_empty() || m.name.to_lowercase().contains(&filter))
                    .collect();
                if items.is_empty() {
                    continue;
                }
                let header = format!("{} ({})", s.tr(category_key(cat)), items.len());
                egui::CollapsingHeader::new(RichText::new(header).strong())
                    .id_salt(("cat", cat as u8))
                    .default_open(matches!(
                        cat,
                        gc_algos::Category::ErrorDiffusion | gc_algos::Category::Ordered
                    ))
                    .open((!filter.is_empty()).then_some(true))
                    .show(ui, |ui| {
                        if grid {
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                                for m in items {
                                    let on = trying.as_deref() == Some(&fx_key(m.id));
                                    let tex = effect_thumb(ui, s, m, &look, TILE);
                                    let r = tile(ui, tex.as_ref(), m.name, on);
                                    if r.clicked() || r.double_clicked() {
                                        action = Some((m.id, m.name, r.double_clicked()));
                                    }
                                    r.on_hover_ui(|ui| tooltip(ui, s, m, &look, &hint));
                                }
                            });
                        } else {
                            for m in items {
                                ui.horizontal(|ui| {
                                    let on = trying.as_deref() == Some(&fx_key(m.id));
                                    let w = ui.available_width();
                                    let r = ui.add_sized(
                                        [w, 18.0],
                                        egui::Button::new(m.name)
                                            .right_text("")
                                            .selected(on)
                                            .frame(false),
                                    );
                                    if r.clicked() || r.double_clicked() {
                                        action = Some((m.id, m.name, r.double_clicked()));
                                    }
                                    r.on_hover_ui(|ui| tooltip(ui, s, m, &look, &hint));
                                });
                            }
                        }
                    });
            }
        });
    if let Some((id, name, now)) = action {
        s.set_try_on(
            &fx_key(id),
            name.into(),
            crate::state::Addition::Effect(id.into()),
        );
        if now {
            s.apply_try_on();
        }
    }
}

fn fx_key(id: &str) -> String {
    format!("fx/{id}")
}
