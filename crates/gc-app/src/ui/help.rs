//! The "Keyboard shortcuts" window (F1, "Help ⏵ Keyboard shortcuts").
use crate::{Shell, theme};
use eframe::egui::{self, RichText};

/// Keys: literal (Ctrl+S) or a translation key (words: "Space", "Arrows").
#[derive(Clone, Copy)]
enum Keys {
    Lit(&'static str),
    Tr(&'static str),
}

use Keys::{Lit, Tr};

type Group = (&'static str, &'static [(Keys, &'static str)]);

const LEFT: &[Group] = &[
    (
        "keys-files",
        &[
            (Lit("Ctrl+N"), "file-new"),
            (Lit("Ctrl+O"), "file-open"),
            (Lit("Ctrl+S"), "file-save"),
            (Lit("Ctrl+Shift+S"), "file-save-as"),
            (Lit("Ctrl+Alt+E, Ctrl+Alt+Shift+W"), "menu-export"),
            (Lit("Ctrl+P"), "file-print"),
            (Lit("Ctrl+W"), "file-close"),
            (Lit("Ctrl+Tab / Ctrl+Shift+Tab"), "keys-next-doc"),
        ],
    ),
    (
        "keys-edit",
        &[
            (Lit("Ctrl+Z"), "edit-undo"),
            (Lit("Ctrl+Y, Ctrl+Shift+Z"), "edit-redo"),
            (Lit("Ctrl+C"), "edit-copy"),
            (Lit("Ctrl+X"), "edit-cut"),
            (Lit("Ctrl+Shift+C"), "edit-copy-result"),
            (Lit("Ctrl+V"), "edit-paste"),
            (Lit("Enter / Esc"), "keys-try-on"),
            (Lit("Ctrl+T"), "image-free-transform"),
            (Lit("Delete"), "sel-clear"),
            (Lit("Ctrl+J"), "sel-via-copy"),
            (Lit("Ctrl+Shift+J"), "sel-via-cut"),
            (Lit("Shift+F5"), "sel-fill"),
            (Lit("Ctrl+Alt+I"), "image-resize"),
            (Lit("Ctrl+Alt+C"), "image-canvas"),
            (Lit("Enter / Esc"), "keys-apply-transform"),
        ],
    ),
    (
        "keys-layers",
        &[
            (Lit("Ctrl+Shift+N"), "layer-new-empty"),
            (Lit("Ctrl+G"), "layer-group"),
            (Lit("Ctrl+Shift+G"), "layer-ungroup"),
            (Lit("Ctrl+J"), "layer-duplicate"),
            (Lit("Ctrl+E"), "layer-merge-down"),
            (Lit("Ctrl+Shift+E"), "layer-flatten"),
            (Lit("Ctrl+] / Ctrl+["), "keys-layer-order"),
            (Lit("Ctrl+/"), "layer-lock"),
            (Lit("F2"), "layer-rename"),
            (Lit("Delete"), "layer-delete"),
            (Lit("Alt+[ / Alt+]"), "keys-layer-select"),
            (Tr("keys-k-digits"), "keys-opacity"),
            (Lit("Ctrl+L, M, U, B"), "keys-adjust"),
            (Lit("Ctrl+I"), "keys-adjust-invert"),
            (Lit("Ctrl+Shift+U"), "keys-desaturate"),
            (Tr("keys-k-alt-eye"), "keys-solo"),
            (Tr("keys-k-ctrl-click"), "keys-multi-select"),
        ],
    ),
];

const RIGHT: &[Group] = &[
    (
        "keys-tools",
        &[
            (Lit("V"), "keys-move"),
            (Lit("C"), "tool-crop"),
            (Tr("keys-k-hand"), "keys-hand"),
            (Lit("Z"), "keys-zoom"),
            (Lit("M"), "keys-select"),
            (Lit("L"), "keys-lasso"),
            (Lit("P"), "keys-pen"),
            (Lit("B"), "keys-paint"),
            (Lit("N"), "keys-pencil"),
            (Lit("B B / E"), "keys-brush"),
            (Lit("O"), "keys-retouch"),
            (Lit("R"), "keys-liquify"),
            (Lit("[ / ]"), "keys-brush-size"),
            (Lit("Shift+[ / ]"), "keys-brush-hardness"),
            (Tr("keys-k-brush-drag"), "keys-brush-drag"),
            (Tr("keys-k-shift-click"), "keys-brush-line"),
            (Lit("X / D"), "keys-colors"),
            (Tr("keys-k-alt"), "keys-pick-alt"),
            (Tr("keys-k-ctrl"), "keys-move-ctrl"),
            (Tr("keys-k-arrows"), "keys-nudge"),
            (Lit("Ctrl+D, Esc"), "sel-deselect"),
            (Lit("Ctrl+Shift+I"), "keys-invert"),
            (Lit("Ctrl+A"), "keys-select-all"),
            (Lit("Ctrl+Shift+D"), "keys-reselect"),
        ],
    ),
    (
        "keys-view",
        &[
            (Lit("Tab"), "panel-solo"),
            (Lit("Shift+Tab"), "keys-solo-bars"),
            (Lit("`"), "keys-solo-panel"),
            (Lit("F, F11"), "panel-fullscreen"),
            (Lit("Ctrl+0"), "view-fit"),
            (Lit("Ctrl+1"), "view-100"),
            (Lit("Ctrl+R"), "view-rulers"),
            (Lit("Ctrl+Shift+;"), "view-snap"),
            (Lit("Ctrl (drag)"), "keys-snap-off"),
            (Lit("J / K"), "keys-kf-jump"),
            (Lit("Ctrl+'"), "keys-guides"),
            (Lit("O"), "keys-spiral"),
            (Lit("Ctrl+ + / -"), "keys-zoom-step"),
            (Tr("keys-k-backslash"), "keys-original"),
            (Lit("F1"), "keys-this"),
        ],
    ),
    (
        "keys-video",
        &[
            (Tr("keys-k-space"), "keys-play"),
            (Tr("keys-k-arrows"), "keys-frame"),
            (Lit("I / O"), "keys-in-out"),
            (Lit("Home / End"), "keys-home-end"),
        ],
    ),
];

/// One grid per column — the keys and descriptions of all groups are aligned.
fn column(ui: &mut egui::Ui, s: &Shell, id: &str, groups: &[Group]) {
    egui::Grid::new(("keys", id))
        .num_columns(2)
        .spacing([14.0, 3.0])
        .show(ui, |ui| {
            for (i, (title, rows)) in groups.iter().enumerate() {
                if i > 0 {
                    // An empty row between groups (add_space does not work in a grid).
                    ui.label("");
                    ui.end_row();
                }
                ui.label(RichText::new(s.tr(title)).strong());
                ui.end_row();
                for (keys, what) in *rows {
                    let k = match keys {
                        Lit(k) => super::widgets::keys(k),
                        Tr(k) => s.tr(k),
                    };
                    ui.label(RichText::new(k).monospace().color(theme::ACCENT));
                    ui.label(s.tr(what));
                    ui.end_row();
                }
            }
        });
}

pub fn window(ctx: &egui::Context, s: &mut Shell) {
    let mut open = s.show_shortcuts;
    egui::Window::new(s.tr("help-shortcuts"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            // The list is taller than a small screen: the title and its × stay in sight.
            let most = ctx.content_rect().height() - 90.0;
            egui::ScrollArea::vertical()
                .max_height(most)
                .min_scrolled_height(most)
                .show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        ui.vertical(|ui| column(ui, s, "left", LEFT));
                        ui.add_space(24.0);
                        ui.vertical(|ui| column(ui, s, "right", RIGHT));
                        ui.add_space(12.0);
                    });
                });
        });
    s.show_shortcuts = open;
}

/// All translation keys of the window (for the translation completeness test).
#[cfg(test)]
fn translation_keys() -> Vec<&'static str> {
    let mut v = vec!["help-shortcuts"];
    for (title, rows) in LEFT.iter().chain(RIGHT) {
        v.push(title);
        for (k, what) in *rows {
            if let Tr(k) = k {
                v.push(k);
            }
            v.push(what);
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use crate::i18n::{I18n, Lang};

    #[test]
    fn every_shortcut_label_is_translated() {
        for lang in [Lang::Uk, Lang::En] {
            let i = I18n::new(lang);
            for k in super::translation_keys() {
                assert_ne!(i.tr(k), k, "{lang:?}: {k}");
            }
        }
    }
}
