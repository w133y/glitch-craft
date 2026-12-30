//! The window "chrome": menu, options bar, toolbar, status bar, document tabs and canvas.
use super::icons;
use super::widgets::{CATEGORIES, category_key, effects_in, section_starting};
use crate::canvas::{self, CanvasInput};
use crate::{Shell, Tool, theme};
use eframe::egui::{self, RichText};

fn item(ui: &mut egui::Ui, text: String, shortcut: &str, enabled: bool) -> bool {
    let b = egui::Button::new(text).shortcut_text(super::widgets::keys(shortcut));
    ui.add_enabled(enabled, b).clicked()
}

pub fn menu(ui: &mut egui::Ui, s: &mut Shell) {
    let has_doc = s.tab().is_some();
    let can_undo = s.can_undo();
    let can_redo = s.tab().is_some_and(|t| t.history.can_redo());
    egui::MenuBar::new().ui(ui, |ui| {
        ui.menu_button(s.tr("menu-file"), |ui| {
            if item(ui, s.tr("file-new"), "Ctrl+N", true) {
                super::image_menu::run(s, super::image_menu::ImgAct::New);
            }
            if item(ui, s.tr("file-open"), "Ctrl+O", true) {
                s.open_dialog();
            }
            let recent: Vec<std::path::PathBuf> = s.recent.items().to_vec();
            ui.add_enabled_ui(!recent.is_empty(), |ui| {
                ui.menu_button(s.tr("start-recent"), |ui| {
                    for p in recent {
                        let name = p
                            .file_name()
                            .map_or_else(String::new, |n| n.to_string_lossy().to_string());
                        if ui
                            .button(name)
                            .on_hover_text(p.display().to_string())
                            .clicked()
                        {
                            s.open_recent(p);
                        }
                    }
                });
            });
            if item(ui, s.tr("file-save"), "Ctrl+S", has_doc) {
                s.save(false);
            }
            if item(ui, s.tr("file-save-as"), "Ctrl+Shift+S", has_doc) {
                s.save(true);
            }
            if item(ui, s.tr("menu-export"), "Ctrl+Alt+E", has_doc) {
                s.open_export();
            }
            let tip = s.tr("file-export-ora-tip");
            if ui
                .add_enabled(has_doc, egui::Button::new(s.tr("file-export-ora")))
                .on_hover_text(&tip)
                .clicked()
            {
                s.export_ora();
            }
            if item(ui, s.tr("file-print"), "Ctrl+P", has_doc) {
                s.open_print();
            }
            let tip = s.tr("file-export-ascii-tip");
            if ui
                .add_enabled(
                    s.ascii_layer().is_some(),
                    egui::Button::new(s.tr("file-export-ascii")),
                )
                .on_hover_text(&tip)
                .on_disabled_hover_text(&tip)
                .clicked()
            {
                s.export_ascii();
            }
            if item(ui, s.tr("file-close"), "Ctrl+W", has_doc) {
                s.close_tab(s.active);
            }
            if ui
                .add_enabled(
                    s.autosave.enabled(),
                    egui::Button::new(s.tr("file-recover")),
                )
                .clicked()
            {
                s.show_recovery = true;
            }
            ui.separator();
            if item(ui, s.tr("file-quit"), "", true) {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });
        ui.menu_button(s.tr("menu-edit"), |ui| {
            if item(ui, s.tr("edit-undo"), "Ctrl+Z", can_undo) {
                s.undo();
            }
            if item(ui, s.tr("edit-redo"), "Ctrl+Y", can_redo) {
                s.redo();
            }
            ui.separator();
            let has_sel = s.tab().is_some_and(|t| !t.targets().is_empty());
            if item(ui, s.tr("edit-cut"), "Ctrl+X", has_sel) {
                let ctx = ui.ctx().clone();
                s.copy(&ctx, true);
            }
            if item(ui, s.tr("edit-copy"), "Ctrl+C", has_sel) {
                let ctx = ui.ctx().clone();
                s.copy(&ctx, false);
            }
            if item(ui, s.tr("edit-copy-result"), "Ctrl+Shift+C", has_doc) {
                s.copy_result();
            }
            if item(ui, s.tr("edit-paste"), "Ctrl+V", true) {
                s.paste();
            }
            ui.separator();
            let sel = s.tab().is_some_and(|t| t.selection.is_some());
            if item(ui, s.tr("sel-clear"), "Delete", sel) {
                super::select_menu::clear(s);
            }
            if item(ui, s.tr("sel-fill"), "Shift+F5", has_doc) {
                s.fill_selection();
            }
            ui.add_enabled_ui(has_doc, |ui| {
                ui.menu_button(s.tr("edit-transform"), |ui| {
                    super::select_menu::transform_items(ui, s);
                });
            });
            ui.separator();
            if item(ui, s.tr("settings-menu"), "Ctrl+,", true) {
                s.show_settings = true;
            }
        });
        ui.menu_button(s.tr("menu-image"), |ui| super::image_menu::menu(ui, s));
        ui.menu_button(s.tr("menu-layer"), |ui| layer_menu(ui, s));
        ui.menu_button(s.tr("menu-select"), |ui| super::select_menu::menu(ui, s));
        ui.menu_button(s.tr("menu-effects"), |ui| {
            if item(ui, s.tr("menu-library"), "A", has_doc) {
                s.open_library(super::library::LibTab::Effects);
            }
            ui.separator();
            lens_menu(ui, s);
            ui.separator();
            for cat in CATEGORIES {
                if let Some(k) = section_starting(cat) {
                    if cat != CATEGORIES[0] {
                        ui.separator();
                    }
                    ui.label(RichText::new(s.tr(k)).small().color(theme::TEXT_DIM));
                }
                ui.add_enabled_ui(has_doc, |ui| {
                    ui.menu_button(s.tr(category_key(cat)), |ui| {
                        for m in effects_in(cat) {
                            if ui.button(m.name).clicked() {
                                s.with_tab(|t| {
                                    t.add_effect(m.id);
                                });
                            }
                        }
                    });
                });
            }
        });
        ui.menu_button(s.tr("menu-view"), |ui| {
            if item(ui, s.tr("view-fit"), "Ctrl+0", has_doc) {
                s.with_tab(|t| t.view.fit_pending = true);
            }
            if item(ui, s.tr("view-100"), "Ctrl+1", has_doc) {
                s.with_tab(|t| t.view.actual_pixels());
            }
            ui.separator();
            super::guides::view_menu(ui, s, has_doc);
            ui.separator();
            let mut gpu = s.use_gpu;
            let has_gpu = s.has_gpu();
            if ui
                .add_enabled(has_gpu, egui::Checkbox::new(&mut gpu, s.tr("view-gpu")))
                .changed()
            {
                s.set_use_gpu(gpu, ui.ctx());
                s.prefs.gpu = gpu;
                s.save_prefs();
            }
            if ui.button(s.tr("mem-menu")).clicked() {
                s.show_memory = true;
            }
        });
        ui.menu_button(s.tr("menu-window"), |ui| {
            if ui.button(s.tr("menu-palettes")).clicked() {
                s.palette_editor.open = true;
            }
            ui.separator();
            super::panels::list(ui, s);
            ui.separator();
            let mut alone = s.solo.is_some_and(|x| !x.bars);
            let label = format!("{} (Tab)", s.tr("panel-solo"));
            if ui.checkbox(&mut alone, label).clicked() {
                s.solo = alone.then_some(super::panels::Solo {
                    panel: super::Panel::Canvas,
                    bars: false,
                });
            }
            let mut full = ui.input(|i| i.viewport().fullscreen.unwrap_or(false));
            let label = format!("{} (F)", s.tr("panel-fullscreen"));
            if ui.checkbox(&mut full, label).clicked() {
                s.toggle_fullscreen(ui.ctx());
            }
            ui.separator();
            ui.menu_button(s.tr("ws-menu"), |ui| {
                for w in super::Workspace::ALL {
                    if ui.button(s.tr(w.key())).clicked() {
                        s.workspace = Some(w);
                    }
                }
                ui.separator();
                if ui.button(s.tr("window-reset")).clicked() {
                    s.workspace = Some(super::Workspace::Standard);
                }
            });
        });
        ui.menu_button(s.tr("menu-help"), |ui| {
            if item(ui, s.tr("help-shortcuts"), "F1", true) {
                s.show_shortcuts = true;
            }
            if ui.button(s.tr("help-tour")).clicked() {
                super::tour::start(s);
            }
            if ui.button(s.tr("help-ai")).clicked() {
                s.ai.dialog = true;
            }
            if ui.button(s.tr("help-about")).clicked() {
                s.show_about = true;
            }
        });
    });
}

fn layer_menu(ui: &mut egui::Ui, s: &mut Shell) {
    use super::layers::{Act, menu_items};
    menu_items(
        ui,
        s,
        &[
            &[
                Act::NewEmpty,
                Act::PlaceImage,
                Act::NewEffect,
                Act::NewAdjust,
                Act::NewText,
                Act::NewColor,
            ],
            &[Act::Group, Act::Ungroup, Act::Duplicate, Act::Delete],
            &[Act::Up, Act::Down],
            &[Act::Rename, Act::Lock, Act::Clip],
            &[Act::Style, Act::ClearStyle],
            &[Act::Rasterize, Act::MergeDown, Act::Flatten],
        ],
    );
    ui.separator();
    lens_menu(ui, s);
}

/// "Lens and light": adjustment layers with a ready blend.
pub(super) fn lens_menu(ui: &mut egui::Ui, s: &mut Shell) {
    use super::falloff::LensTool;
    let has_doc = s.tab().is_some();
    ui.add_enabled_ui(has_doc, |ui| {
        ui.menu_button(s.tr("lens-menu"), |ui| {
            for tool in LensTool::ALL {
                let name = s.tr(tool.key());
                if ui
                    .button(&name)
                    .on_hover_text(s.tr(&tool.tip_key()))
                    .clicked()
                {
                    s.with_tab(|t| {
                        t.add_lens_tool(tool, &name);
                    });
                    s.focus_panel = Some(super::Panel::Inspector);
                    ui.close();
                }
            }
        });
    });
}

pub(super) fn tool_key(t: Tool) -> &'static str {
    match t {
        Tool::Move => "tool-move",
        Tool::Hand => "tool-hand",
        Tool::Zoom => "tool-zoom",
        Tool::RectSelect => "tool-select",
        Tool::EllipseSelect => "tool-ellipse",
        Tool::Lasso => "tool-lasso",
        Tool::Brush => "tool-brush",
        Tool::Paint => "tool-paint",
        Tool::Pencil => "tool-pencil",
        Tool::Eraser => "tool-eraser",
        Tool::Text => "tool-text",
        Tool::Pen => "tool-pen",
        Tool::MagicWand => "tool-wand",
        Tool::Crop => "tool-crop",
        Tool::Shape => "tool-shape",
        Tool::Bucket => "tool-bucket",
        Tool::Eyedropper => "tool-picker",
        Tool::Dodge => "tool-dodge",
        Tool::Burn => "tool-burn",
        Tool::Liquify => "tool-liquify",
    }
}

/// The context bar above the canvas: on the left — the tool and its options (for "Move"
/// with a selected layer — blend mode and opacity), on the right — random, compare, zoom.
pub fn options(ui: &mut egui::Ui, s: &mut Shell) {
    let left = |ui: &mut egui::Ui, s: &mut Shell| {
        if s.xform.is_some() {
            ui.label(RichText::new(s.tr("image-free-transform")).strong());
            ui.separator();
            super::xform::options(ui, s);
        } else {
            ui.label(RichText::new(s.tr(tool_key(s.tool))).strong());
            ui.separator();
            tool_options(ui, s);
            layer_options(ui, s);
        }
    };
    // The widths of the last frame: of the tool's options, and of the right side when it has
    // all the words, when the library and the search have lost theirs, when all have, and when
    // only those two are left.
    let id = options_id();
    let mut w = ui
        .ctx()
        .data(|d| d.get_temp::<[f32; 5]>(id))
        .unwrap_or_default();
    let before = w;
    ui.horizontal(|ui| {
        let gap = ui.spacing().item_spacing.x;
        let room = ui.available_width();
        let most = room - w[4] - gap;
        if w[0] > most && most > 0.0 {
            // No room even so: the wheel moves the options.
            let r = egui::ScrollArea::horizontal()
                .id_salt("options-scroll")
                .max_width(most)
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show(ui, |ui| ui.horizontal(|ui| left(ui, s)));
            w[0] = r.content_size.x;
            let more = r.content_size.x - r.inner_rect.width() - r.state.clamped_offset().x > 1.0;
            if more {
                let c = r.inner_rect.right_center();
                let x = egui::Rect::from_center_size(c, egui::vec2(10.0, 22.0));
                ui.painter().rect_filled(x, 2.0, theme::PANEL);
                ui.painter().text(
                    c,
                    egui::Align2::CENTER_CENTER,
                    icons::MORE,
                    egui::FontId::proportional(12.0),
                    theme::TEXT_DIM,
                );
            }
        } else {
            let from = ui.cursor().left();
            left(ui, s);
            w[0] = ui.min_rect().right() - from;
        }
        let room = ui.available_width();
        let level = w[1..4].iter().filter(|&&x| room < x).count();
        let words = |shown: bool, icon: &str, text: String| {
            if shown {
                format!("{icon} {text}")
            } else {
                icon.to_owned()
            }
        };
        let word = |icon: &str, text: String| words(level < 2, icon, text);
        let short = |icon: &str, text: String| words(level == 0, icon, text);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .button(short(icons::SEARCH, s.tr("cmd-open")))
                .on_hover_text(s.tr("cmd-open-tip"))
                .clicked()
            {
                s.command = Some(Default::default());
            }
            let open = s.library_open;
            let lib = ui
                .add_enabled(
                    s.tab().is_some(),
                    egui::Button::new(short(icons::LIBRARY, s.tr("lib-open"))).selected(open),
                )
                .on_hover_text(s.tr("lib-open-tip"));
            super::tour::mark(s, super::tour::LIBRARY, lib.rect.expand(3.0));
            if lib.clicked() {
                if open {
                    s.cancel_try_on();
                    s.library_open = false;
                } else {
                    s.open_library(s.library_tab);
                }
            }
            if level < 3 {
                ui.separator();
                zoom(ui, s, level == 2);
                ui.separator();
                compare_and_random(ui, s, &word);
            }
            w[level + 1] = ui.min_rect().width();
        });
    });
    if w.iter().zip(before).any(|(a, b)| (a - b).abs() > 1.0) {
        // Another tool or language: the next frame lays the bar out by the new widths.
        ui.ctx().request_repaint();
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, w));
}

fn options_id() -> egui::Id {
    egui::Id::unique("options-widths")
}

/// The width the options bar needs over the canvas: the tool's options, and the right side
/// without the words (see [`options`]).
pub(super) fn options_width(ctx: &egui::Context) -> f32 {
    let w = ctx
        .data(|d| d.get_temp::<[f32; 5]>(options_id()))
        .unwrap_or_default();
    // Not measured yet: too little room for the words, so it is measured in the next frames.
    let right = if w[3] > 0.0 { w[3] } else { 300.0 };
    w[0].max(200.0) + right + 32.0
}

/// Zoom (in a right-to-left layout — hence the reverse order).
fn zoom(ui: &mut egui::Ui, s: &mut Shell, compact: bool) {
    let rect = ui
        .ctx()
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::unique("canvas-rect")));
    let has = s.tab().is_some();
    ui.add_enabled_ui(has, |ui| {
        let actual = ui.button("100%").clicked();
        let name = s.tr("view-fit");
        let fit = if compact {
            ui.button(icons::FIT).on_hover_text(name).clicked()
        } else {
            ui.button(name).clicked()
        };
        let mut step = None;
        if ui
            .button(icons::PLUS)
            .on_hover_text(s.tr("view-zoom-in"))
            .clicked()
        {
            step = Some(true);
        }
        let z = s.tab().map_or(1.0, |t| t.view.zoom);
        ui.label(format!("{:.0}%", z * 100.0));
        if ui
            .button(icons::MINUS)
            .on_hover_text(s.tr("view-zoom-out"))
            .clicked()
        {
            step = Some(false);
        }
        if !compact {
            ui.label(s.tr("opt-zoom"));
        }
        if let Some(t) = s.tab_mut() {
            if let (Some(up), Some(r)) = (step, rect) {
                t.view.zoom_at(t.view.step(up), r.center(), r);
            }
            if fit {
                t.view.fit_pending = true;
            }
            if actual {
                t.view.actual_pixels();
            }
        }
    });
}

fn compare_and_random(ui: &mut egui::Ui, s: &mut Shell, word: &dyn Fn(&str, String) -> String) {
    let on = s.compare.is_some();
    if ui
        .add_enabled(
            s.tab().is_some(),
            egui::Button::new(word(icons::COMPARE, s.tr("opt-compare"))).selected(on),
        )
        .on_hover_text(s.tr("opt-compare-tip"))
        .clicked()
    {
        s.compare = if on { None } else { Some(0.5) };
    }
    let can_random = s.tab().is_some_and(|t| {
        t.selected.and_then(|id| t.doc.find(id)).is_some_and(|l| {
            matches!(
                l.kind,
                gc_core::LayerKind::Effect(_) | gc_core::LayerKind::Group { .. }
            )
        })
    });
    if ui
        .add_enabled(
            can_random,
            egui::Button::new(word(icons::DICE, s.tr("opt-random"))),
        )
        .on_hover_text(s.tr("opt-random-tip"))
        .on_disabled_hover_text(s.tr("opt-random-tip"))
        .clicked()
    {
        let seed = crate::random::fresh_seed();
        s.with_tab(|t| {
            t.randomize_selected(seed);
        });
    }
}

/// "Move" with a selected layer: blend mode and opacity (for a group — "Strength").
/// Dragging — one history step (`begin_edit`).
fn layer_options(ui: &mut egui::Ui, s: &mut Shell) {
    if s.tool != Tool::Move {
        return;
    }
    let Some(t) = s.tab() else { return };
    let Some(l) = t.selected.and_then(|id| t.doc.find(id)) else {
        return;
    };
    let id = l.id;
    let locked = t.is_locked(id);
    let mut blend = l.blend;
    // Keyed opacity: this frame's value, and a change sets a key there.
    let kc = super::keys::KeyCtx {
        phase: t.doc.anim.phase(t.anim.frame),
        frames: t.doc.anim.frames(),
        seek: None,
    };
    let keyed = super::keys::opacity_track(l)
        .and_then(|tr| tr.value(kc.phase))
        .map(|v| v.clamp(0.0, 1.0) as f32);
    let before = (keyed.unwrap_or(l.opacity) * 100.0).round();
    let mut pct = before;
    let label = if matches!(l.kind, gc_core::LayerKind::Group { .. }) {
        s.tr("props-strength")
    } else {
        s.tr("layers-opacity")
    };
    let old_blend = l.blend;
    let clipped = l.clip;
    let has_style = l.style.as_deref().is_some_and(|st| st.is_active());
    let mut toggle_clip = false;
    let mut open_fx = false;
    ui.add_enabled_ui(!locked, |ui| {
        ui.label(s.tr("layers-blend"));
        ui.scope(|ui| {
            ui.set_max_width(140.0);
            super::widgets::blend_combo(ui, "ctx-blend", &s.i18n, &mut blend);
        });
        small_slider(ui, label, &mut pct, 0.0..=100.0, "%");
        toggle_clip = ui
            .add(egui::Button::selectable(clipped, s.tr("opt-clip")))
            .on_hover_text(s.tr("opt-clip-tip"))
            .clicked();
        open_fx = ui
            .add(egui::Button::selectable(
                has_style,
                RichText::new("fx").strong(),
            ))
            .on_hover_text(s.tr("layer-style"))
            .clicked();
    });
    if open_fx {
        s.open_style(id, "");
        return;
    }
    ui.separator();
    super::snap::align_bar(ui, s);
    if toggle_clip {
        s.with_tab(|t| {
            t.set_clip(id, !clipped);
        });
        return;
    }
    if !locked && (blend != old_blend || pct != before) {
        s.with_tab(|t| {
            t.begin_edit(id);
            let l = t.doc.find_mut(id).expect("selected");
            l.blend = blend;
            if pct != before && !super::keys::set_opacity_key(l, pct as f64 / 100.0, &kc) {
                l.opacity = pct / 100.0;
            }
        });
    }
}

/// The current colour: a swatch that opens a colour picker.
fn color_button(ui: &mut egui::Ui, s: &mut Shell) {
    let c = s.color;
    let mut rgb = [c.0, c.1, c.2];
    super::color_picker::edit_srgb(ui, &mut rgb).on_hover_text(s.tr("color-current"));
    s.color = gc_palette::Rgb(rgb[0], rgb[1], rgb[2]);
}

/// The two colours of the tools panel: the current one in front, the second one behind it,
/// and the arrow that swaps them (X).
fn color_pair(ui: &mut egui::Ui, s: &mut Shell) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), egui::Sense::hover());
    let side = egui::vec2(20.0, 20.0);
    let mut one = |key: &str, id: &str, rect: egui::Rect, c: &mut gc_palette::Rgb, tr: String| {
        let mut rgb = [c.0, c.1, c.2];
        let resp = super::color_picker::edit_in(ui, rect, ui.scope_id().with(id), &mut rgb);
        let resp = resp.on_hover_text(&tr);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, key));
        *c = gc_palette::Rgb(rgb[0], rgb[1], rgb[2]);
    };
    let (cur, back) = (s.tr("color-current"), s.tr("color-back"));
    let behind = egui::Rect::from_min_size(r.max - side, side);
    one(&back, "color-back", behind, &mut s.color_back, back.clone());
    let front = egui::Rect::from_min_size(r.min, side);
    one(&cur, "color-front", front, &mut s.color, cur.clone());
    let corner = egui::Rect::from_min_size(r.min + egui::vec2(21.0, 0.0), egui::vec2(11.0, 11.0));
    let tip = s.tr("color-swap");
    let swap = ui
        .put(
            corner,
            egui::Button::new(RichText::new(icons::RESET).size(10.0))
                .frame(false)
                .min_size(egui::Vec2::ZERO),
        )
        .on_hover_text(&tip);
    if swap.clicked() {
        std::mem::swap(&mut s.color, &mut s.color_back);
    }
}

pub(super) fn small_slider(
    ui: &mut egui::Ui,
    label: String,
    v: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    suffix: &str,
) {
    ui.label(label);
    ui.spacing_mut().slider_width = 56.0;
    ui.add(egui::Slider::new(v, range).suffix(suffix).max_decimals(0));
}

/// "Text": font, size, colour, B / I, alignment of the selected text layer
/// (without it — a hint). Changes — one history step per series (`begin_edit`).
fn text_options(ui: &mut egui::Ui, s: &mut Shell) {
    use super::text;
    let sel = s.tab().and_then(|t| {
        let l = t.doc.find(t.selected?)?;
        match &l.kind {
            gc_core::LayerKind::Text(tx) => Some((l.id, (**tx).clone(), t.is_locked(l.id))),
            _ => None,
        }
    });
    let Some((id, before, locked)) = sel else {
        ui.label(
            RichText::new(s.tr("text-tool-hint"))
                .small()
                .color(theme::TEXT_DIM),
        );
        ui.separator();
        return;
    };
    let mut tx = before.clone();
    ui.add_enabled_ui(!locked, |ui| {
        ui.scope(|ui| {
            ui.set_max_width(170.0);
            text::font_picker(ui, &s.i18n, "ctx-font", &mut tx.font.family);
        });
        ui.add(
            egui::DragValue::new(&mut tx.size)
                .range(4.0..=4000.0)
                .speed(0.5)
                .max_decimals(0)
                .suffix(" px"),
        )
        .on_hover_text(s.tr("text-size"));
        if let gc_core::Fill::Solid { color } = &mut tx.fill {
            let mut a = [color.0, color.1, color.2];
            if super::color_picker::edit_srgb(ui, &mut a).changed() {
                *color = gc_palette::Rgb(a[0], a[1], a[2]);
            }
        }
        text::style_toggles(ui, &s.i18n, &mut tx.font.bold, &mut tx.font.italic);
        ui.separator();
        text::align_buttons(ui, &s.i18n, &mut tx.align);
    });
    ui.separator();
    if !locked && tx != before {
        s.with_tab(|t| {
            t.begin_edit(id);
            if let Some(gc_core::LayerKind::Text(v)) = t.doc.find_mut(id).map(|l| &mut l.kind) {
                **v = tx;
            }
        });
    }
}

/// The current tool's options in the options bar.
fn tool_options(ui: &mut egui::Ui, s: &mut Shell) {
    match s.tool {
        Tool::Text => text_options(ui, s),
        Tool::Crop => super::crop::options(ui, s),
        Tool::Shape => {
            color_button(ui, s);
            super::shapes::options(ui, s);
        }
        Tool::Bucket => {
            color_button(ui, s);
            let mut tol = s.bucket_tolerance;
            small_slider(ui, s.tr("opt-tolerance"), &mut tol, 0.0..=255.0, "");
            s.bucket_tolerance = tol;
            let label = s.tr("opt-contiguous");
            ui.checkbox(&mut s.bucket_contiguous, label);
            super::widgets::info(ui, &s.tr("bucket-hint"));
            ui.separator();
        }
        Tool::Eyedropper => {
            color_button(ui, s);
            super::widgets::info(ui, &s.tr("picker-hint"));
            ui.separator();
        }
        Tool::RectSelect | Tool::EllipseSelect | Tool::Lasso | Tool::Pen | Tool::MagicWand => {
            if s.tool == Tool::MagicWand {
                let mut tol = s.wand_tolerance;
                small_slider(ui, s.tr("opt-tolerance"), &mut tol, 0.0..=255.0, "");
                s.wand_tolerance = tol;
                let label = s.tr("opt-contiguous");
                ui.checkbox(&mut s.wand_contiguous, label);
                let (label, tip) = (s.tr("opt-wand-result"), s.tr("opt-wand-result-tip"));
                ui.checkbox(&mut s.wand_result, label).on_hover_text(tip);
            }
            if s.tool != Tool::Pen {
                // New / add / subtract / intersect, as in Photoshop (Shift / Alt still work).
                for op in crate::selection::SelOp::ALL {
                    if sel_mode_button(ui, op, s.sel_mode == op, &s.tr(op.button())).clicked() {
                        s.sel_mode = op;
                    }
                }
                super::widgets::info(ui, &s.tr("sel-hint"));
            }
            if s.tool == Tool::Pen {
                let mut v = s.pen_round;
                super::widgets::info(ui, &s.tr("pen-hint"));
                small_slider(ui, s.tr("opt-rounding"), &mut v, 0.0..=100.0, "%");
                super::pen::set_round(s, v);
                let has_path = super::pen::guide_line(s).is_some();
                let to_layer = s.tab().is_some_and(|t| {
                    t.pen.as_ref().is_some_and(|d| d.nodes.len() >= 2)
                        || matches!(
                            t.selection.as_ref().map(|x| &x.shape),
                            Some(crate::selection::Shape::Pen { .. })
                        )
                });
                ui.add_enabled_ui(has_path || to_layer, |ui| {
                    ui.menu_button(s.tr("pen-path-menu"), |ui| {
                        if ui
                            .add_enabled(to_layer, egui::Button::new(s.tr("pen-to-layer")))
                            .on_hover_text(s.tr("pen-to-layer-tip"))
                            .clicked()
                        {
                            super::pen::to_layer(s);
                        }
                        if ui
                            .add_enabled(has_path, egui::Button::new(s.tr("pen-to-ornament")))
                            .on_hover_text(s.tr("pen-to-ornament-tip"))
                            .clicked()
                        {
                            super::pen::to_ornament_guide(s);
                        }
                    });
                });
            }
            let mut f = s.feather;
            small_slider(ui, s.tr("opt-feather"), &mut f, 0.0..=200.0, " px");
            s.feather = f;
            let has_sel = s.tab().is_some_and(|t| t.selection.is_some());
            let has_layer = s.tab().is_some_and(|t| t.selected.is_some());
            if ui
                .add_enabled(has_sel, egui::Button::new(icons::CLOSE))
                .on_hover_text(format!("{} (Ctrl+D)", s.tr("sel-deselect")))
                .clicked()
            {
                s.with_tab(|t| t.selection = None);
            }
            if ui
                .add_enabled(has_sel, egui::Button::new(icons::ADJUSTMENT))
                .on_hover_text(format!("{} (Ctrl+Shift+I)", s.tr("sel-invert")))
                .clicked()
            {
                s.with_tab(|t| {
                    if let Some(x) = &mut t.selection {
                        x.inverted = !x.inverted;
                    }
                });
            }
            if ui
                .add_enabled(
                    has_sel && has_layer,
                    egui::Button::new(s.tr("mask-from-selection")),
                )
                .clicked()
            {
                s.with_tab(|t| t.mask_from_selection());
            }
            ui.separator();
        }
        Tool::Brush | Tool::Eraser => {
            super::brushes::sliders(ui, s);
            let hint = if s.tool == Tool::Brush {
                s.tr("brush-hint")
            } else {
                s.tr("eraser-hint")
            };
            super::widgets::info(ui, &hint);
            ui.separator();
        }
        Tool::Paint => {
            color_button(ui, s);
            super::brushes::sliders(ui, s);
            let mut b = s.paint_brush;
            scatter(ui, s, &mut b);
            s.paint_brush = b;
            super::widgets::info(ui, &s.tr("paint-hint"));
            ui.separator();
        }
        Tool::Pencil => {
            // The grid of the last picture or effect selected.
            let from = s.pencil_hover.as_ref().map(|g| g.1.clone());
            let grid = s.pencil_hover.as_ref().map(|g| g.0.cell);
            color_button(ui, s);
            super::brushes::sliders(ui, s);
            let mut p = s.pencil;
            scatter(ui, s, &mut p);
            s.pencil = p;
            let label = match (grid, from) {
                (Some((w, h)), Some(from)) => {
                    let from = if from.is_empty() {
                        s.tr("pencil-grid-source")
                    } else {
                        from
                    };
                    s.i18n.tr_args(
                        "pencil-grid",
                        &[("size", format!("{w}×{h}").into()), ("layer", from.into())],
                    )
                }
                _ => s.tr("pencil-grid-off"),
            };
            let mut snap = s.pencil_grid;
            let tip = if grid.is_some() {
                s.tr("pencil-grid-tip")
            } else {
                format!(
                    "{}\n\n{}",
                    s.tr("pencil-grid-tip"),
                    s.tr("pencil-grid-none")
                )
            };
            ui.checkbox(&mut snap, label).on_hover_text(&tip);
            s.pencil_grid = snap;
            super::widgets::info(ui, &s.tr("pencil-hint"));
            ui.separator();
        }
        Tool::Dodge | Tool::Burn | Tool::Liquify => super::brushes::options(ui, s),
        Tool::Move => {
            let (label, tip) = (s.tr("opt-auto-select"), s.tr("opt-auto-select-tip"));
            let mut on = s.prefs.auto_select;
            if ui.checkbox(&mut on, label).on_hover_text(tip).changed() {
                s.prefs.auto_select = on;
                s.save_prefs();
            }
            ui.separator();
        }
        _ => {}
    }
}

/// Scatter: the brush and the pencil have it.
fn scatter(ui: &mut egui::Ui, s: &Shell, o: &mut crate::paint::PaintOpts) {
    let mut v = o.scatter * 100.0;
    small_slider(ui, s.tr("opt-scatter"), &mut v, 0.0..=200.0, "%");
    o.scatter = v / 100.0;
}

/// A selection mode button: two overlapping squares drawn the way the mode combines them.
fn sel_mode_button(
    ui: &mut egui::Ui,
    op: crate::selection::SelOp,
    on: bool,
    tip: &str,
) -> egui::Response {
    use crate::selection::SelOp;
    let resp = ui
        .add(
            egui::Button::new("")
                .selected(on)
                .min_size(egui::vec2(26.0, 22.0)),
        )
        .on_hover_text(tip);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
    let p = ui.painter();
    let c = resp.rect.center();
    let fill = if on { theme::TEXT } else { theme::TEXT_DIM };
    let bg = ui.visuals().widgets.style(&resp).weak_bg_fill;
    let bg = if on {
        ui.visuals().selection.bg_fill
    } else {
        bg
    };
    let a = egui::Rect::from_min_size(c + egui::vec2(-7.0, -6.0), egui::vec2(9.0, 8.0));
    let b = a.translate(egui::vec2(5.0, 4.0));
    let line = egui::Stroke::new(1.0, fill);
    match op {
        SelOp::Replace => {
            p.rect_filled(a.translate(egui::vec2(2.5, 2.0)), 1.0, fill);
        }
        SelOp::Add => {
            p.rect_filled(a, 1.0, fill);
            p.rect_filled(b, 1.0, fill);
        }
        SelOp::Subtract => {
            p.rect_filled(a, 1.0, fill);
            p.rect_filled(b, 1.0, bg);
            p.rect_stroke(b, 1.0, line, egui::StrokeKind::Inside);
        }
        SelOp::Intersect => {
            p.rect_stroke(a, 1.0, line, egui::StrokeKind::Inside);
            p.rect_stroke(b, 1.0, line, egui::StrokeKind::Inside);
            p.rect_filled(a.intersect(b), 0.0, fill);
        }
    }
    resp
}

/// A tool's icon on the panel.
pub(super) fn tool_icon(t: Tool) -> &'static str {
    match t {
        Tool::Move => icons::MOVE,
        Tool::Crop => icons::CROP,
        Tool::Text => icons::TEXT,
        Tool::Hand => icons::HAND,
        Tool::Zoom => icons::SEARCH,
        Tool::RectSelect => icons::RECT_SELECT,
        Tool::EllipseSelect => icons::ELLIPSE_SELECT,
        Tool::Lasso => icons::LASSO,
        Tool::Pen => icons::PEN,
        Tool::MagicWand => icons::MAGIC_WAND,
        Tool::Paint => icons::BRUSH,
        Tool::Pencil => icons::PENCIL,
        Tool::Brush => icons::MASK_BRUSH,
        Tool::Eraser => icons::ERASER,
        Tool::Shape => icons::SHAPES,
        Tool::Bucket => icons::BUCKET,
        Tool::Eyedropper => icons::EYEDROPPER,
        Tool::Dodge => icons::DODGE,
        Tool::Burn => icons::BURN,
        Tool::Liquify => icons::LIQUIFY,
    }
}

/// Where a tool dragged on the panel goes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Drop {
    /// Into the group of this button (block, slot).
    Group(usize, usize),
    /// On its own button at this place (block, index).
    At(usize, usize),
}

/// The drop place for pointer `p` over buttons `rects` (block, slot, rect) in `cols` columns;
/// `None` — away from the panel.
fn drop_at(rects: &[(usize, usize, egui::Rect)], p: egui::Pos2, cols: usize) -> Option<Drop> {
    let &(b, i, r) = rects.iter().min_by(|a, c| {
        let d = |r: &egui::Rect| match cols {
            1 => (r.center().y - p.y).abs(),
            _ => r.center().distance(p),
        };
        d(&a.2).total_cmp(&d(&c.2))
    })?;
    if (p.x - r.center().x).abs() > r.width() * 1.5 {
        return None;
    }
    // One column: between the buttons above and below; more — beside them.
    let k = usize::from(cols == 1);
    let (at, mid, half) = (p[k], r.center()[k], r.size()[k] * 0.25);
    Some(if (at - mid).abs() <= half {
        Drop::Group(b, i)
    } else if at < mid {
        Drop::At(b, i)
    } else {
        Drop::At(b, i + 1)
    })
}

/// How long a press on a tool button opens its group.
const HOLD: f64 = 0.4;
/// How far the pointer moves before a press becomes a drag.
const DRAG_START: f32 = 6.0;

/// The tools in `cols` columns.
pub fn toolbar(ui: &mut egui::Ui, s: &mut Shell, cols: usize) {
    // The tool picked (a shortcut picks too) shows on its group's button.
    if let Some((b, sl, i)) = s.toolbar.find(s.tool)
        && s.toolbar.blocks[b][sl].face != i
    {
        s.toolbar.show(s.tool);
        s.save_prefs();
    }
    let layout = s.toolbar.clone();
    let mut rects = Vec::new();
    ui.vertical_centered(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
        super::panels::grip(ui, s, super::panels::Bar::Tools);
        for (b, block) in layout.blocks.iter().enumerate() {
            for (row, slots) in block.chunks(cols).enumerate() {
                let i = row * cols;
                if cols == 1 {
                    rects.push((b, i, tool_button(ui, s, &slots[0])));
                    continue;
                }
                ui.horizontal(|ui| {
                    for (j, slot) in slots.iter().enumerate() {
                        rects.push((b, i + j, tool_button(ui, s, slot)));
                    }
                });
            }
            ui.separator();
        }
        color_pair(ui, s);
    });
    tool_drag(ui.ctx(), s, &rects, cols);
    tool_flyout(ui.ctx(), s);
}

fn tool_button(ui: &mut egui::Ui, s: &mut Shell, slot: &crate::toolbar::Slot) -> egui::Rect {
    let (press, now, moved) = ui.input(|i| {
        let moved = match (i.pointer.press_origin(), i.pointer.latest_pos()) {
            (Some(a), Some(b)) => a.distance(b),
            _ => 0.0,
        };
        (i.pointer.press_start_time(), i.time, moved)
    });
    let t = slot.shown();
    let r = ui.add(
        egui::Button::new(RichText::new(tool_icon(t)).size(16.0))
            .selected(slot.tools.contains(&s.tool))
            .min_size(egui::vec2(30.0, 30.0))
            .sense(egui::Sense::click_and_drag()),
    );
    if slot.tools.len() > 1 {
        // A group: a small triangle in the corner.
        let c = r.rect.right_bottom() + egui::vec2(-3.0, -3.0);
        ui.painter().add(egui::Shape::convex_polygon(
            vec![c, c + egui::vec2(-5.0, 0.0), c + egui::vec2(0.0, -5.0)],
            theme::TEXT_DIM,
            egui::Stroke::NONE,
        ));
    }
    let (name, hint) = (s.tr(tool_key(t)), s.tr("tool-drag-tip"));
    let r = r.on_hover_ui(|ui| {
        ui.label(&name);
        ui.label(RichText::new(&hint).small().color(theme::TEXT_DIM));
    });
    if r.clicked() {
        s.tool = t;
    }
    // As in Photoshop: twice on the hand fits the picture, on the zoom — 100 %.
    if r.double_clicked() {
        s.with_tab(|tab| match t {
            Tool::Hand => tab.view.fit_pending = true,
            Tool::Zoom => tab.view.actual_pixels(),
            _ => {}
        });
    }
    let held = r.is_pointer_button_down_on()
        && moved < DRAG_START
        && press.is_some_and(|t0| now - t0 >= HOLD);
    if r.is_pointer_button_down_on() && s.tool_drag.is_none() {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(50));
    }
    if r.secondary_clicked() || (held && s.tool_flyout.is_none()) {
        s.tool_flyout = Some((t, r.rect.right_top() + egui::vec2(4.0, 0.0)));
    }
    if r.dragged() && moved >= DRAG_START && s.tool_drag.is_none() {
        s.tool_drag = Some(t);
        s.tool_flyout = None;
    }
    r.rect
}

/// A tool being dragged: where it would go, and putting it there on release.
fn tool_drag(
    ctx: &egui::Context,
    s: &mut Shell,
    rects: &[(usize, usize, egui::Rect)],
    cols: usize,
) {
    let Some(t) = s.tool_drag else { return };
    let (p, down) = ctx.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down()));
    let target = p.and_then(|p| drop_at(rects, p, cols));
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        egui::Id::unique("tool-drag"),
    ));
    let rect_of = |b: usize, i: usize| rects.iter().find(|r| r.0 == b && r.1 == i).map(|r| r.2);
    match target {
        Some(Drop::Group(b, i)) => {
            if let Some(r) = rect_of(b, i) {
                painter.rect_stroke(
                    r.expand(2.0),
                    4.0,
                    egui::Stroke::new(2.0, theme::ACCENT),
                    egui::StrokeKind::Outside,
                );
            }
        }
        Some(Drop::At(b, i)) if cols > 1 => {
            let before = rect_of(b, i).map(|r| (r.left() - 2.0, r.y_range()));
            let after = || rect_of(b, i.checked_sub(1)?).map(|r| (r.right() + 2.0, r.y_range()));
            if let Some((x, y)) = before.or_else(after) {
                painter.vline(x, y, egui::Stroke::new(2.0, theme::ACCENT));
            }
        }
        Some(Drop::At(b, i)) => {
            let line = match (rect_of(b, i), i.checked_sub(1).and_then(|j| rect_of(b, j))) {
                (Some(r), _) => Some((r.x_range(), r.top() - 2.0)),
                (None, Some(r)) => Some((r.x_range(), r.bottom() + 2.0)),
                _ => None,
            };
            if let Some((x, y)) = line {
                painter.hline(x, y, egui::Stroke::new(2.0, theme::ACCENT));
            }
        }
        None => {}
    }
    if let Some(p) = p {
        painter.text(
            p + egui::vec2(10.0, 10.0),
            egui::Align2::LEFT_TOP,
            tool_icon(t),
            egui::FontId::proportional(16.0),
            theme::TEXT,
        );
    }
    ctx.request_repaint();
    if !down {
        s.tool_drag = None;
        let before = s.toolbar.clone();
        match target {
            Some(Drop::Group(b, i)) => {
                let with = before.blocks[b][i].shown();
                s.toolbar.group_with(t, with);
            }
            Some(Drop::At(b, i)) => s.toolbar.move_to(t, b, i),
            None => {}
        }
        if s.toolbar != before {
            s.tool = t;
            s.toolbar.show(t);
            s.save_prefs();
        }
    }
}

/// The tools of a group beside its button; taking one out of the group; resetting the panel.
fn tool_flyout(ctx: &egui::Context, s: &mut Shell) {
    let Some((t, at)) = s.tool_flyout else { return };
    let Some((b, i, _)) = s.toolbar.find(t) else {
        s.tool_flyout = None;
        return;
    };
    let slot = s.toolbar.blocks[b][i].clone();
    let mut close = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    let area = egui::Area::new(egui::Id::unique("tool-flyout"))
        .order(egui::Order::Foreground)
        .fixed_pos(at)
        .show(ctx, |ui| {
            egui::containers::menu::menu_style(ui.style_mut());
            let menu = egui::Frame::menu(ui.style());
            menu.show(ui, |ui| {
                ui.set_width(190.0);
                ui.with_layout(egui::Layout::top_down_justified(egui::Align::Min), |ui| {
                    for &tool in &slot.tools {
                        let text = format!("{}  {}", tool_icon(tool), s.tr(tool_key(tool)));
                        if ui.selectable_label(s.tool == tool, text).clicked() {
                            s.tool = tool;
                            s.toolbar.show(tool);
                            s.save_prefs();
                            close = true;
                        }
                    }
                    ui.separator();
                    let shown = slot.shown();
                    if slot.tools.len() > 1 && ui.button(s.tr("tool-ungroup")).clicked() {
                        s.toolbar.ungroup(shown);
                        s.save_prefs();
                        close = true;
                    }
                    if ui.button(s.tr("tool-reset")).clicked() {
                        s.toolbar = crate::toolbar::Layout::default();
                        s.save_prefs();
                        close = true;
                    }
                    ui.separator();
                    super::panels::items(
                        ui,
                        s,
                        super::panels::What::Bar(super::panels::Bar::Tools),
                    );
                    close |= !s.prefs.bars.tools.shown;
                });
            });
        });
    // A press anywhere else closes it (not the release of the press that opened it).
    let outside = ctx.input(|i| {
        i.pointer.any_pressed()
            && i.pointer
                .interact_pos()
                .is_some_and(|p| !area.response.rect.contains(p))
    });
    if close || outside {
        s.tool_flyout = None;
    }
}

pub fn status(ui: &mut egui::Ui, s: &mut Shell) {
    ui.horizontal(|ui| {
        if let Some(t) = s.tab() {
            ui.label(format!("{:.0}%", t.view.zoom * 100.0));
            ui.separator();
            ui.label(format!("{} × {} px", t.doc.width, t.doc.height));
            ui.separator();
            let n = t.doc.layers.len();
            ui.label(s.tr1("status-layers", "n", n));
            ui.separator();
            if let Some(r) = s.renders.get(&t.uid) {
                if s.rendering() {
                    ui.spinner();
                    ui.label(s.tr("status-rendering"));
                } else {
                    let mut text = format!("{:.0} ms", r.elapsed.as_secs_f64() * 1000.0);
                    if r.preview {
                        text += &format!(" · {}", s.tr("status-preview"));
                    }
                    ui.label(text);
                }
                if !r.errors.is_empty() {
                    ui.separator();
                    ui.colored_label(theme::WARN, s.tr1("status-errors", "n", r.errors.len()));
                }
            }
        } else {
            ui.label(s.tr("status-ready"));
        }
        if let Some(m) = &s.message {
            ui.separator();
            let c = if m.error { theme::WARN } else { theme::TEXT };
            ui.colored_label(c, &m.text);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let text = match (&s.gpu_name, s.use_gpu) {
                (Some(n), true) => s.tr1("status-gpu", "name", n.clone()),
                _ => s.tr("status-cpu"),
            };
            ui.label(RichText::new(text).color(theme::TEXT_DIM));
            memory_indicator(ui, s);
            super::ai::indicator(ui, s);
            if s.message.is_none() && s.prefs.tips {
                tip(ui, s);
            }
        });
    });
}

/// How many tips the status bar has (`tip-1` … `tip-N` in the translations).
pub const TIPS: usize = 14;

/// A tip in the status bar: changes every 25 s, click — the next one.
fn tip(ui: &mut egui::Ui, s: &mut Shell) {
    ui.separator();
    let t = ui.input(|i| i.time);
    let k = ((t / 25.0) as usize + s.tip_offset) % TIPS;
    let text = format!("{} {}", icons::TIP, s.tr(&format!("tip-{}", k + 1)));
    let r = ui
        .add(
            egui::Label::new(RichText::new(text).color(theme::TEXT_DIM))
                .truncate()
                .sense(egui::Sense::click()),
        )
        .on_hover_text(s.tr("tip-next"));
    if r.clicked() {
        s.tip_offset += 1;
    }
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_secs_f64(25.0 - t % 25.0));
}

/// A recent work card: size.
const CARD: egui::Vec2 = egui::vec2(176.0, 150.0);
const CARD_GAP: f32 = 10.0;

fn start_screen(ui: &mut egui::Ui, s: &mut Shell) {
    const W: f32 = 760.0;
    let recent: Vec<std::path::PathBuf> = s.recent.items().to_vec();
    let cols = ((W + CARD_GAP) / (CARD.x + CARD_GAP)).floor().max(1.0) as usize;
    let rows = recent.len().div_ceil(cols);
    // The approximate content height — to centre it.
    let h = 330.0
        + if recent.is_empty() {
            0.0
        } else {
            44.0 + rows as f32 * (CARD.y + CARD_GAP)
        };
    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.add_space(((ui.available_height() - h) / 2.0).max(16.0));
        ui.vertical_centered(|ui| {
            ui.set_max_width(W);
            ui.label(RichText::new(s.tr("start-title")).size(24.0).strong());
            ui.add_space(4.0);
            ui.label(RichText::new(s.tr("start-hint")).color(theme::TEXT_DIM));
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                // Three buttons in the centre.
                let bw = 200.0;
                ui.add_space(((ui.available_width() - bw * 3.0 - 16.0) / 2.0).max(0.0));
                let new = egui::Button::new(format!("+ {}", s.tr("start-new")))
                    .shortcut_text(super::widgets::keys("Ctrl+N"))
                    .min_size(egui::vec2(bw, 30.0));
                if ui.add(new).clicked() {
                    super::image_menu::run(s, super::image_menu::ImgAct::New);
                }
                let open =
                    egui::Button::new(format!("{} {}", icons::FOLDER_OPEN, s.tr("file-open")))
                        .shortcut_text(super::widgets::keys("Ctrl+O"))
                        .min_size(egui::vec2(bw, 30.0));
                if ui.add(open).clicked() {
                    s.open_dialog();
                }
                let paste = egui::Button::new(format!("{} {}", icons::PASTE, s.tr("start-paste")))
                    .shortcut_text(super::widgets::keys("Ctrl+V"))
                    .min_size(egui::vec2(bw, 30.0));
                if ui.add(paste).clicked() {
                    s.paste();
                }
            });
            if !recent.is_empty() {
                ui.add_space(22.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(s.tr("start-recent-projects")).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let clear = egui::Label::new(
                            RichText::new(s.tr("start-recent-clear"))
                                .small()
                                .color(theme::TEXT_DIM),
                        )
                        .sense(egui::Sense::click());
                        if ui.add(clear).clicked() {
                            s.recent.clear();
                        }
                    });
                });
                ui.add_space(6.0);
                for row in recent.chunks(cols) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = CARD_GAP;
                        let n = row.len() as f32;
                        let used = n * CARD.x + (n - 1.0) * CARD_GAP;
                        ui.add_space(((ui.available_width() - used) / 2.0).max(0.0));
                        for p in row {
                            recent_card(ui, s, p.clone());
                        }
                    });
                    ui.add_space(CARD_GAP - ui.spacing().item_spacing.y);
                }
            }
            ui.add_space(22.0);
            ui.label(RichText::new(s.tr("start-samples")).strong());
            ui.label(
                RichText::new(s.tr("start-samples-hint"))
                    .small()
                    .color(theme::TEXT_DIM),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let tw = 180.0;
                let n = crate::samples::Sample::ALL.len() as f32;
                ui.add_space(((ui.available_width() - tw * n - 8.0 * (n - 1.0)) / 2.0).max(0.0));
                for (i, sample) in crate::samples::Sample::ALL.into_iter().enumerate() {
                    let Some(tex) = s.sample_texture(ui.ctx(), i) else {
                        continue;
                    };
                    let name = s.tr(sample.key());
                    ui.vertical(|ui| {
                        ui.set_width(tw);
                        let img =
                            egui::Image::new(&tex).fit_to_exact_size(egui::vec2(tw, tw / 1.5));
                        let resp = ui
                            .add(egui::Button::image(img).frame(true))
                            .on_hover_text(s.tr("start-sample-tip"));
                        resp.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::Button, true, &name)
                        });
                        if resp.clicked() {
                            s.open_sample(sample);
                        }
                        ui.vertical_centered(|ui| {
                            ui.label(&name);
                        });
                    });
                }
            });
        });
    });
}

/// A recent file card: thumbnail (a project — with effects), name and folder; click — open.
fn recent_card(ui: &mut egui::Ui, s: &mut Shell, p: std::path::PathBuf) {
    let name = p.file_name().map_or_else(
        || p.display().to_string(),
        |n| n.to_string_lossy().to_string(),
    );
    let dir = p
        .parent()
        .and_then(|d| d.file_name())
        .map(|d| d.to_string_lossy().to_string())
        .unwrap_or_default();
    let (rect, resp) = ui.allocate_exact_size(CARD, egui::Sense::click());
    let painter = ui.painter_at(rect);
    let hovered = resp.hovered();
    painter.rect_filled(rect, 6.0, theme::CANVAS);
    if hovered {
        painter.rect_stroke(
            rect,
            6.0,
            egui::Stroke::new(1.0, theme::ACCENT),
            egui::StrokeKind::Inside,
        );
    }
    let thumb_rect = egui::Rect::from_min_size(rect.min, egui::vec2(CARD.x, 110.0)).shrink(6.0);
    painter.rect_filled(thumb_rect, 4.0, theme::BORDER);
    let exists = p.exists();
    let ctx = ui.ctx().clone();
    match exists.then(|| s.recent_thumbs.get(&ctx, &p)).flatten() {
        Some(crate::recent_thumbs::Thumb::Ready(tex)) => {
            let ts = tex.resolution_vec2();
            let k = (thumb_rect.width() / ts.x).min(thumb_rect.height() / ts.y);
            let r = egui::Rect::from_center_size(thumb_rect.center(), ts * k);
            painter.image(
                tex.id(),
                r,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        }
        other => {
            let (icon, note) = if !exists {
                (icons::WARNING, s.tr("start-recent-missing"))
            } else if other.is_some() {
                (icons::FILM, String::new())
            } else {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(200));
                ("…", String::new())
            };
            painter.text(
                thumb_rect.center(),
                egui::Align2::CENTER_CENTER,
                icon,
                egui::FontId::proportional(26.0),
                theme::TEXT_DIM,
            );
            if !note.is_empty() {
                painter.text(
                    thumb_rect.center_bottom() - egui::vec2(0.0, 8.0),
                    egui::Align2::CENTER_BOTTOM,
                    note,
                    egui::FontId::proportional(11.0),
                    theme::TEXT_DIM,
                );
            }
        }
    }
    let text_w = CARD.x - 12.0;
    let line = |text: &str, size: f32, color| {
        let mut job = egui::text::LayoutJob::simple_singleline(
            text.to_string(),
            egui::FontId::proportional(size),
            color,
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width(text_w);
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let g1 = line(&name, 13.0, theme::TEXT);
    let g2 = line(&dir, 11.0, theme::TEXT_DIM);
    painter.galley(rect.min + egui::vec2(6.0, 112.0), g1, theme::TEXT);
    painter.galley(rect.min + egui::vec2(6.0, 130.0), g2, theme::TEXT_DIM);
    let resp = resp.on_hover_text(p.display().to_string());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if resp.clicked() {
        s.open_recent(p);
    }
}

fn doc_tabs(ui: &mut egui::Ui, s: &mut Shell) {
    let mut close = None;
    egui::Frame::new()
        .fill(theme::PANEL)
        .inner_margin(egui::Margin::symmetric(4, 2))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                for (i, t) in s.tabs.iter().enumerate() {
                    let title = if t.dirty {
                        format!("{} •", t.title)
                    } else {
                        t.title.clone()
                    };
                    if ui
                        .add(
                            egui::Button::new(title)
                                .selected(i == s.active)
                                .frame(false),
                        )
                        .clicked()
                    {
                        s.active = i;
                    }
                    if ui.small_button("×").clicked() {
                        close = Some(i);
                    }
                    ui.separator();
                }
            });
        });
    if let Some(i) = close {
        s.close_tab(i);
    }
}

/// The try-on strip above the canvas: what is being tried on, "Apply" / "Cancel".
fn try_on_bar(ui: &egui::Ui, s: &mut Shell, rect: egui::Rect) {
    let Some(label) = s.try_on.as_ref().map(|t| t.label.clone()) else {
        return;
    };
    let (title, apply_t, cancel_t) = (
        s.tr1("tryon-label", "name", label),
        s.tr("tryon-apply"),
        s.tr("tryon-cancel"),
    );
    let (mut apply, mut cancel) = (false, false);
    egui::Area::new(egui::Id::unique("try-on-bar"))
        .order(egui::Order::Foreground)
        .pivot(egui::Align2::CENTER_TOP)
        .fixed_pos(rect.center_top() + egui::vec2(0.0, 10.0))
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style())
                .inner_margin(egui::Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(title).strong());
                        ui.add_space(8.0);
                        apply = ui
                            .add(
                                egui::Button::new(
                                    RichText::new(apply_t).color(egui::Color32::WHITE),
                                )
                                .fill(theme::ACCENT),
                            )
                            .clicked();
                        cancel = ui.button(cancel_t).clicked();
                    });
                });
        });
    if apply {
        s.apply_try_on();
    } else if cancel {
        s.cancel_try_on();
    }
}

/// A label in the canvas corner while the shown image is not final.
fn rendering_badge(ui: &egui::Ui, s: &Shell, rect: egui::Rect) {
    let Some(t) = s.tab() else { return };
    // During playback frames are always "in flight" — the label would only get in the way.
    if t.video.as_ref().is_some_and(|v| v.playing()) {
        return;
    }
    let pending = s
        .renders
        .get(&t.uid)
        .is_none_or(|r| r.pending(t.generation));
    if !pending {
        return;
    }
    let painter = ui.painter_at(rect);
    let text = s.tr("status-rendering");
    let galley = painter.layout_no_wrap(text, egui::FontId::proportional(12.0), theme::TEXT);
    let pos = rect.right_top() + egui::vec2(-galley.size().x - 18.0, 8.0);
    let bg = egui::Rect::from_min_size(pos, galley.size()).expand2(egui::vec2(8.0, 4.0));
    painter.rect_filled(bg, 4.0, egui::Color32::from_black_alpha(170));
    painter.galley(pos, galley, theme::TEXT);
}

pub fn documents(ui: &mut egui::Ui, s: &mut Shell) {
    if s.tabs.is_empty() {
        start_screen(ui, s);
        return;
    }
    doc_tabs(ui, s);
    // The tab may have just been closed.
    if s.tabs.is_empty() {
        start_screen(ui, s);
        return;
    }
    let checker = s.checker(ui.ctx());
    // "Compare": the curtain or holding \ — the original in full.
    let hold =
        !ui.ctx().egui_wants_keyboard_input() && ui.input(|i| i.key_down(egui::Key::Backslash));
    let original = if hold || s.compare.is_some() {
        s.source_texture(ui.ctx())
    } else {
        None
    };
    // Space during a drag belongs to the drag (it moves what is being drawn).
    let drawing = s.pen_drag.is_some() || s.sel_drag.is_some() || s.shape_drag.is_some();
    let space = s.space_down && !drawing;
    // Ctrl + Space — the Zoom tool for a moment (as in Photoshop).
    let zooming = (s.tool == Tool::Zoom && !space && !s.palette_editor.eyedropper)
        || (space && ui.input(|i| i.modifiers.command));
    let pan_mode = !zooming && (s.tool == Tool::Hand || space);
    let rotation = super::crop::view_angle(s);
    let ppp = ui.ctx().pixels_per_point();
    let display_key = s.want_display(ppp);
    let (bg, cell) = (s.prefs.canvas_bg, s.prefs.checker_cell as f32);
    let (wheel_zooms, zoom_speed) = (s.prefs.wheel_zooms, s.prefs.zoom_speed);
    let Shell {
        tabs,
        active,
        renders,
        compare,
        ..
    } = s;
    let tab = &mut tabs[*active];
    let tex = renders.get(&tab.uid).map_or(&[][..], |r| &r.textures[..]);
    let display = renders
        .get(&tab.uid)
        .and_then(|r| r.display.as_ref())
        .filter(|(k, _)| Some(*k) == display_key)
        .map(|(_, t)| t);
    let img = egui::vec2(tab.doc.width as f32, tab.doc.height as f32);
    let resp = canvas::show(
        ui,
        &mut tab.view,
        img,
        tex,
        &checker,
        CanvasInput {
            pan_mode,
            compare: compare.as_mut().zip(original.as_ref()),
            force_full: original.as_ref().filter(|_| hold),
            rotation,
            display,
            bg: egui::Color32::from_rgb(bg[0], bg[1], bg[2]),
            checker_cell: cell,
            wheel_zooms,
            zoom_speed,
        },
    );
    let rect = resp.rect;
    ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::unique("canvas-rect"), rect));
    let zoom_out = ui.input(|i| i.modifiers.alt);
    if zooming {
        if resp.clicked()
            && let Some(p) = resp.interact_pointer_pos()
        {
            let z = tab.view.step(!zoom_out);
            tab.view.zoom_at(z, p, rect);
        }
        // Dragging right zooms in around the press, left — out.
        if resp.dragged_by(egui::PointerButton::Primary)
            && let Some(p) = ui.input(|i| i.pointer.press_origin())
        {
            let k = (resp.drag_delta().x / 110.0).exp();
            if k != 1.0 {
                tab.view.zoom_at(tab.view.zoom * k, p, rect);
            }
        }
    }
    if rotation == 0.0 {
        super::beyond::paint(ui, s, rect);
    }
    super::guides::canvas_overlay(ui, s, rect);
    super::tools::canvas(ui, s, &resp, pan_mode || zooming);
    // The right-click menu (not while cropping: it owns the clicks); the pen and the brushes
    // have their own.
    if !pan_mode && !zooming && s.tool != Tool::Crop {
        if resp.secondary_clicked() {
            s.menu_at = resp.interact_pointer_pos().and_then(|p| {
                let t = s.tab()?;
                let q = t.view.to_image(p, rect, img);
                Some([q.x, q.y])
            });
        }
        let pen = s.tool == Tool::Pen && super::pen::has_menu(s);
        let brush = super::brushes::is_brush(s.tool);
        let popup = egui::Popup::context_menu(&resp);
        if brush {
            // Sliders: a click on one must not close it.
            popup
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| super::brushes::menu(ui, s));
        } else {
            popup.show(|ui| {
                if pen {
                    super::pen::menu(ui, s);
                } else {
                    super::select_menu::canvas_menu(ui, s);
                }
            });
        }
    }
    super::guides::rulers(ui, s, rect);
    rendering_badge(ui, s, rect);
    if s.library_open {
        super::library::drawer(ui, s, rect);
    } else {
        try_on_bar(ui, s, rect);
    }
    if pan_mode {
        let icon = if resp.dragged() {
            egui::CursorIcon::Grabbing
        } else {
            egui::CursorIcon::Grab
        };
        resp.on_hover_cursor(icon);
    } else if zooming {
        resp.on_hover_cursor(if zoom_out {
            egui::CursorIcon::ZoomOut
        } else {
            egui::CursorIcon::ZoomIn
        });
    }
}

/// Megabytes for labels.
fn mb(bytes: u64) -> String {
    format!("{} MB", bytes.div_ceil(1 << 20))
}

/// Process memory in the status bar; click — the "Memory and cache" window.
fn memory_indicator(ui: &mut egui::Ui, s: &mut Shell) {
    let Some(ram) = crate::memory::process_ram() else {
        return;
    };
    let r = ui
        .add(
            egui::Label::new(RichText::new(format!("RAM {}", mb(ram))).color(theme::TEXT_DIM))
                .sense(egui::Sense::click()),
        )
        .on_hover_text(s.tr("mem-tip"));
    if r.clicked() {
        s.show_memory = true;
    }
    ui.separator();
    // Update once every few seconds and without other events.
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_secs(3));
}

/// "Unsaved changes" on quitting: which documents are not saved; save them (in place or
/// somewhere else) and close, close anyway, or stay.
pub fn quit_window(ctx: &egui::Context, s: &mut Shell) {
    if !s.quit_confirm {
        return;
    }
    let names = s.unsaved();
    let text = s.i18n.tr_args(
        "quit-unsaved",
        &[
            ("n", names.len().into()),
            ("names", names.join(", ").into()),
        ],
    );
    let exporting = s.export.progress().is_some();
    let mut open = true;
    let (mut quit, mut stay) = (false, false);
    let mut save: Option<bool> = None;
    egui::Window::new(s.tr("quit-title"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            ui.set_max_width(380.0);
            if !names.is_empty() {
                ui.label(text);
            }
            if exporting {
                ui.label(s.tr("quit-export"));
            }
            if !names.is_empty() && s.autosave.enabled() {
                ui.label(egui::RichText::new(s.tr("quit-autosaved")).color(theme::TEXT_DIM));
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if !names.is_empty() {
                    if ui
                        .button(RichText::new(s.tr("quit-save")).strong())
                        .clicked()
                    {
                        save = Some(false);
                    }
                    if ui.button(s.tr("quit-save-as")).clicked() {
                        save = Some(true);
                    }
                }
                quit = ui.button(s.tr("quit-discard")).clicked();
                stay = ui.button(s.tr("exp-cancel")).clicked();
            });
        });
    // Saved everything — close; a cancelled or failed save keeps the question open.
    if let Some(save_as) = save {
        quit = s.save_unsaved(save_as);
    }
    if quit {
        s.quit_confirm = false;
        s.quit_ok = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    } else if stay || !open || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        s.quit_confirm = false;
    }
}

/// The "Memory and cache" window: cache limits, current usage, the disk frame cache.
pub fn memory_window(ctx: &egui::Context, s: &mut Shell) {
    if !s.show_memory {
        return;
    }
    let mut open = true;
    let mut m = s.memory.clone();
    let mut clear_disk = false;
    egui::Window::new(s.tr("mem-title"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .show(ctx, |ui| {
            let auto = s.tr("mem-auto");
            let bar = |ui: &mut egui::Ui, used: u64, limit: u64| {
                let f = if limit == 0 {
                    0.0
                } else {
                    used as f32 / limit as f32
                };
                ui.horizontal(|ui| {
                    ui.add(
                        egui::ProgressBar::new(f.min(1.0))
                            .desired_width(120.0)
                            .desired_height(6.0),
                    );
                    ui.label(
                        RichText::new(format!("{} / {}", mb(used), mb(limit)))
                            .color(theme::TEXT_DIM),
                    );
                });
            };
            egui::Grid::new("mem-grid")
                .num_columns(2)
                .spacing([12.0, 8.0])
                .show(ui, |ui| {
                    ui.label(s.tr("mem-process"));
                    ui.label(crate::memory::process_ram().map_or("—".into(), mb));
                    ui.end_row();

                    let limit = |ui: &mut egui::Ui, v: &mut u32, max: u32| {
                        let mut on = *v == 0;
                        ui.horizontal(|ui| {
                            if ui.checkbox(&mut on, &auto).changed() {
                                *v = if on { 0 } else { 512 };
                            }
                            ui.add_enabled_ui(*v != 0, |ui| {
                                let mut x = if *v == 0 { 512 } else { *v };
                                if ui
                                    .add(egui::Slider::new(&mut x, 64..=max).suffix(" MB"))
                                    .changed()
                                {
                                    *v = x;
                                }
                            });
                        });
                    };
                    ui.label(s.tr("mem-layers"));
                    limit(ui, &mut m.layer_mb, 8192);
                    ui.end_row();
                    ui.label("");
                    bar(
                        ui,
                        crate::memory::layer_cache_used(),
                        m.layer_bytes() as u64,
                    );
                    ui.end_row();
                    ui.label(s.tr("mem-frames"));
                    limit(ui, &mut m.frame_mb, 16384);
                    ui.end_row();
                    ui.label("");
                    bar(
                        ui,
                        s.frame_cache.used() as u64,
                        s.frame_cache.limit() as u64,
                    );
                    ui.end_row();

                    ui.label(s.tr("mem-disk"));
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut m.disk, s.tr("mem-disk-on"));
                        ui.add_enabled(
                            m.disk,
                            egui::Slider::new(&mut m.disk_mb, 256..=65536)
                                .logarithmic(true)
                                .suffix(" MB"),
                        );
                    });
                    ui.end_row();
                    if let Some(d) = s.frame_cache.disk() {
                        ui.label("");
                        ui.horizontal(|ui| {
                            bar(ui, d.used(), d.limit());
                            if ui.button(s.tr("mem-disk-clear")).clicked() {
                                clear_disk = true;
                            }
                        });
                        ui.end_row();
                        ui.label("");
                        ui.add(
                            egui::Label::new(
                                RichText::new(d.dir().display().to_string())
                                    .small()
                                    .color(theme::TEXT_DIM),
                            )
                            .truncate(),
                        );
                        ui.end_row();
                    }
                });
            ui.label(
                RichText::new(s.tr("mem-hint"))
                    .small()
                    .color(theme::TEXT_DIM),
            );
        });
    if clear_disk && let Some(d) = s.frame_cache.disk() {
        d.clear();
    }
    if m != s.memory {
        s.memory = m;
        s.apply_memory();
        s.memory.save(s.memory_file.as_deref());
    }
    s.show_memory = open;
    ctx.request_repaint_after(std::time::Duration::from_millis(500));
}

pub fn about(ctx: &egui::Context, s: &mut Shell) {
    let mut open = s.show_about;
    egui::Window::new(s.tr("help-about"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            ui.heading(s.tr("app-title"));
            ui.label(format!("v{}", env!("CARGO_PKG_VERSION")));
            ui.label(s.tr("about-text"));
            ui.add_space(6.0);
            ui.label(
                RichText::new(s.tr("about-license"))
                    .small()
                    .color(theme::TEXT_DIM),
            );
            // Links open in the browser only when clicked.
            let l = &crate::links::LINKS;
            ui.add_space(6.0);
            ui.hyperlink_to(s.tr("about-source"), l.github);
            ui.separator();
            ui.label(RichText::new(s.tr("about-support")).strong());
            ui.label(s.tr("about-support-text"));
            ui.horizontal(|ui| {
                ui.hyperlink_to(s.tr("about-itch"), l.itch);
                ui.label("·");
                ui.hyperlink_to(s.tr("about-kofi"), l.kofi);
            });
            ui.separator();
            // FFmpeg is looked for on disk only (once).
            let found = s.video_tools().is_some();
            ui.horizontal(|ui| {
                ui.label(s.tr("about-ffmpeg"));
                if found {
                    ui.colored_label(theme::TEXT, s.tr("about-ffmpeg-found"));
                } else {
                    ui.colored_label(theme::WARN, s.tr("about-ffmpeg-missing"));
                }
            });
            if !found {
                ui.label(
                    RichText::new(s.tr(crate::links::ffmpeg_how_key()))
                        .small()
                        .color(theme::TEXT_DIM),
                );
                ui.hyperlink_to("ffmpeg.org", l.ffmpeg);
            }
        });
    s.show_about = open;
}
