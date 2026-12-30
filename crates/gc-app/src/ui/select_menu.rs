//! The "Select" menu, the transform items of "Edit" and the canvas right-click menu: what
//! Photoshop users look for there (select all / deselect / inverse, layer pixels, modify,
//! a new layer from the selection, clear and fill, flip and rotate the selected layers).
use super::image_menu::{self, ImgAct};
use crate::selection::Modify;
use crate::{Shell, Tool};
use eframe::egui;

fn item(ui: &mut egui::Ui, text: String, shortcut: &str, enabled: bool) -> bool {
    let b = egui::Button::new(text).shortcut_text(super::widgets::keys(shortcut));
    ui.add_enabled(enabled, b).clicked()
}

fn has_selection(s: &Shell) -> bool {
    s.tab().is_some_and(|t| t.selection.is_some())
}

/// Select → All (Ctrl+A).
pub fn select_all(s: &mut Shell) {
    s.with_tab(|t| {
        let (w, h) = (t.doc.width as f32, t.doc.height as f32);
        let all = crate::selection::Shape::Rect {
            a: [0.0, 0.0],
            b: [w, h],
        };
        t.selection = Some(crate::selection::Selection::new(all, 0.0));
    });
}

/// Select → Inverse (Ctrl+Shift+I).
pub fn invert(s: &mut Shell) {
    s.with_tab(|t| {
        if let Some(x) = &mut t.selection {
            x.inverted = !x.inverted;
        }
    });
}

/// Delete / Backspace with a selection: clear the selected area of the selected layers.
pub fn clear(s: &mut Shell) {
    let photo = s.tr("layer-photo");
    let mut done = false;
    s.with_tab(|t| done = t.clear_selected_area(&photo));
    if !done {
        let msg = s.tr("msg-clear-nothing");
        s.notify(msg, false);
    }
}

/// Flip or turn the selected layers; an explanation when there is nothing to turn.
fn turn(s: &mut Shell, f: impl FnOnce(&mut crate::state::DocTab) -> bool) {
    let mut done = false;
    s.with_tab(|t| done = f(t));
    if !done {
        let msg = s.tr("msg-flip-nothing");
        s.notify(msg, false);
    }
}

/// Edit → Transform: free transform, flips and quarter turns of the selected layers.
pub fn transform_items(ui: &mut egui::Ui, s: &mut Shell) {
    let has_doc = s.tab().is_some();
    if item(
        ui,
        s.tr("image-free-transform"),
        "Ctrl+T",
        ImgAct::FreeTransform.enabled(s),
    ) {
        image_menu::run(s, ImgAct::FreeTransform);
        ui.close();
    }
    // During a free transform the box itself flips (as in Photoshop; Enter applies it).
    if let Some(x) = &mut s.xform {
        let (h, v) = (s.i18n.tr("edit-flip-h"), s.i18n.tr("edit-flip-v"));
        if ui.button(h).clicked() {
            x.frame.half[0] = -x.frame.half[0];
            ui.close();
        }
        if ui.button(v).clicked() {
            x.frame.half[1] = -x.frame.half[1];
            ui.close();
        }
        return;
    }
    let can = s.tab().is_some_and(|t| t.can_flip());
    ui.add_enabled_ui(has_doc, |ui| {
        if item(ui, s.tr("edit-flip-h"), "", can) {
            turn(s, |t| t.flip_layers(true));
            ui.close();
        }
        if item(ui, s.tr("edit-flip-v"), "", can) {
            turn(s, |t| t.flip_layers(false));
            ui.close();
        }
        ui.separator();
        if item(ui, s.tr("edit-rotate-cw"), "", can) {
            turn(s, |t| t.rotate_layers(90.0));
            ui.close();
        }
        if item(ui, s.tr("edit-rotate-ccw"), "", can) {
            turn(s, |t| t.rotate_layers(-90.0));
            ui.close();
        }
        if item(ui, s.tr("edit-rotate-180"), "", can) {
            turn(s, |t| t.rotate_layers(180.0));
            ui.close();
        }
    });
}

/// The "Select" menu.
pub fn menu(ui: &mut egui::Ui, s: &mut Shell) {
    let has_doc = s.tab().is_some();
    let sel = has_selection(s);
    let can_reselect = s.can_reselect();
    if item(ui, s.tr("sel-all"), "Ctrl+A", has_doc) {
        select_all(s);
    }
    if item(ui, s.tr("sel-deselect"), "Ctrl+D", sel) {
        s.deselect();
    }
    if item(ui, s.tr("sel-reselect"), "Ctrl+Shift+D", can_reselect) {
        s.reselect();
    }
    if item(ui, s.tr("sel-invert"), "Ctrl+Shift+I", sel) {
        invert(s);
    }
    ui.separator();
    let pixels = s.tab().is_some_and(|t| t.selected.is_some());
    if item(ui, s.tr("sel-layer-pixels"), "", pixels) {
        s.select_layer_pixels();
    }
    ui.add_enabled_ui(sel, |ui| {
        ui.menu_button(s.tr("sel-modify"), |ui| modify(ui, s));
    });
    ui.separator();
    for tool in [
        Tool::RectSelect,
        Tool::EllipseSelect,
        Tool::Lasso,
        Tool::MagicWand,
    ] {
        let b = egui::Button::new(s.tr(super::chrome::tool_key(tool))).selected(s.tool == tool);
        if ui.add_enabled(has_doc, b).clicked() {
            s.tool = tool;
        }
    }
    ui.separator();
    selection_edits(ui, s, sel);
}

/// What is done with the selected area (the "Select" menu and the canvas menu).
fn selection_edits(ui: &mut egui::Ui, s: &mut Shell, sel: bool) {
    let layer = s.tab().is_some_and(|t| t.selected.is_some());
    if item(ui, s.tr("sel-via-copy"), "Ctrl+J", sel) {
        s.layer_via(false);
    }
    if item(ui, s.tr("sel-via-cut"), "Ctrl+Shift+J", sel) {
        s.layer_via(true);
    }
    if item(ui, s.tr("sel-clear"), "Delete", sel) {
        clear(s);
    }
    if item(ui, s.tr("sel-fill"), "Shift+F5", s.tab().is_some()) {
        s.fill_selection();
    }
    if item(ui, s.tr("mask-from-selection"), "", sel && layer) {
        s.with_tab(|t| t.mask_from_selection());
    }
    if item(ui, s.tr("image-crop"), "", ImgAct::CropSelection.enabled(s)) {
        image_menu::run(s, ImgAct::CropSelection);
    }
}

/// Select → Modify: by how many pixels, then expand / contract / feather.
fn modify(ui: &mut egui::Ui, s: &mut Shell) {
    ui.horizontal(|ui| {
        ui.label(s.tr("sel-modify-by"));
        ui.add(
            egui::DragValue::new(&mut s.sel_modify_px)
                .range(1.0..=500.0)
                .suffix(" px"),
        );
    });
    let r = s.sel_modify_px.round().max(1.0);
    let mut m = None;
    if ui.button(s.tr("sel-expand")).clicked() {
        m = Some(Modify::Expand(r as u32));
    }
    if ui.button(s.tr("sel-contract")).clicked() {
        m = Some(Modify::Contract(r as u32));
    }
    if ui.button(s.tr("sel-feather")).clicked() {
        m = Some(Modify::Feather(r));
    }
    if let Some(m) = m {
        s.with_tab(|t| {
            t.modify_selection(m);
        });
        ui.close();
    }
}

/// The right-click menu on the canvas.
pub fn canvas_menu(ui: &mut egui::Ui, s: &mut Shell) {
    let sel = has_selection(s);
    // The layers under the pointer, the topmost first.
    let here: Vec<(gc_core::LayerId, String, bool)> =
        s.menu_at.zip(s.tab()).map_or(Vec::new(), |(p, t)| {
            t.layers_at(p)
                .into_iter()
                .filter_map(|id| Some((id, t.doc.find(id)?.name.clone(), t.is_selected(id))))
                .collect()
        });
    if !here.is_empty() {
        ui.menu_button(s.tr("menu-layers-here"), |ui| {
            for (id, name, on) in here {
                if ui.selectable_label(on, name).clicked() {
                    s.with_tab(|t| t.select_only(id));
                    ui.close();
                }
            }
        });
        ui.separator();
    }
    let layer = s.tab().is_some_and(|t| t.selected.is_some());
    if sel {
        if item(ui, s.tr("sel-deselect"), "Ctrl+D", true) {
            s.deselect();
        }
        if item(ui, s.tr("sel-invert"), "Ctrl+Shift+I", true) {
            invert(s);
        }
        selection_edits(ui, s, true);
    } else {
        if item(ui, s.tr("sel-all"), "Ctrl+A", true) {
            select_all(s);
        }
        if item(ui, s.tr("sel-layer-pixels"), "", layer) {
            s.select_layer_pixels();
        }
        if item(ui, s.tr("sel-fill"), "Shift+F5", true) {
            s.fill_selection();
        }
    }
    ui.separator();
    transform_items(ui, s);
    ui.separator();
    use super::layers::{Act, enabled, run};
    for a in [Act::Duplicate, Act::Delete] {
        // With a selection Delete clears the area instead of deleting the layer.
        let keys = if sel && a == Act::Delete {
            ""
        } else {
            a.shortcut()
        };
        if item(ui, s.tr(a.key(s)), keys, enabled(s, a)) {
            run(s, a);
        }
    }
}
