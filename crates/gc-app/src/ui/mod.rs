//! Розкладка вікна: меню, options bar, тулбар, вкладки документів + полотно, dock-панелі, статус.
mod chrome;
mod effects;
mod export;
mod history;
mod layers;
mod palettes;
mod postfx;
mod presets;
mod properties;
mod timeline;
mod tools;
pub mod widgets;

use crate::{Shell, theme};
use eframe::egui;
use egui_dock::{DockArea, DockState, NodeIndex, Style, TabViewer};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Panel {
    Effects,
    Presets,
    Properties,
    PostFx,
    Layers,
    History,
}

/// Зробити панель активною вкладкою (якщо вона є в розкладці).
pub fn focus_panel(dock: &mut DockState<Panel>, p: Panel) {
    if let Some(path) = dock.find_tab(&p) {
        let _ = dock.set_active_tab(path);
    }
}

/// Праворуч: Ефекти + Історія зверху, Властивості посередині, Шари знизу.
pub fn default_dock() -> DockState<Panel> {
    let mut d = DockState::new(vec![Panel::Effects, Panel::Presets, Panel::History]);
    let s = d.main_surface_mut();
    let [_, rest] = s.split_below(
        NodeIndex::root(),
        0.42,
        vec![Panel::Properties, Panel::PostFx],
    );
    s.split_below(rest, 0.56, vec![Panel::Layers]);
    d
}

struct Viewer<'a> {
    shell: &'a mut Shell,
}

impl TabViewer for Viewer<'_> {
    type Tab = Panel;

    fn id(&mut self, tab: &mut Panel) -> egui::Id {
        egui::Id::unique(("panel", *tab))
    }

    fn title(&mut self, tab: &mut Panel) -> egui::WidgetText {
        let key = match tab {
            Panel::Effects => "panel-effects",
            Panel::Presets => "panel-presets",
            Panel::Properties => "panel-properties",
            Panel::PostFx => {
                let n = self.shell.tab().and_then(|t| {
                    let l = t.doc.find(t.selected?)?;
                    match &l.kind {
                        gc_core::LayerKind::Effect(e) => Some(postfx::enabled_count(&e.post)),
                        _ => None,
                    }
                });
                let title = self.shell.tr("panel-postfx");
                return match n {
                    Some(n) if n > 0 => format!("{title} ({n})").into(),
                    _ => title.into(),
                };
            }
            Panel::Layers => "panel-layers",
            Panel::History => "panel-history",
        };
        self.shell.tr(key).into()
    }

    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut Panel) {
        match tab {
            Panel::Effects => effects::show(ui, self.shell),
            Panel::Presets => presets::show(ui, self.shell),
            Panel::Properties => properties::show(ui, self.shell),
            Panel::PostFx => postfx::show(ui, self.shell),
            Panel::Layers => layers::show(ui, self.shell),
            Panel::History => history::show(ui, self.shell),
        }
    }

    fn is_closeable(&self, _tab: &Panel) -> bool {
        false
    }

    fn allowed_in_windows(&self, _tab: &mut Panel) -> bool {
        false
    }

    fn scroll_bars(&self, tab: &Panel) -> [bool; 2] {
        // Шари й Ефекти прокручуються самі (щоб кнопки/пошук лишалися на місці).
        match tab {
            Panel::Properties | Panel::PostFx | Panel::History => [false, true],
            Panel::Effects | Panel::Presets | Panel::Layers => [false, false],
        }
    }
}

pub fn show(ui: &mut egui::Ui, shell: &mut Shell, dock: &mut DockState<Panel>) {
    let bar = egui::Frame::new()
        .fill(theme::PANEL)
        .inner_margin(egui::Margin::symmetric(6, 3));
    egui::Panel::top("menu")
        .frame(bar)
        .show(ui, |ui| chrome::menu(ui, shell));
    egui::Panel::top("options")
        .frame(bar.stroke(egui::Stroke::new(1.0, theme::BORDER)))
        .show(ui, |ui| chrome::options(ui, shell));
    egui::Panel::bottom("status")
        .frame(bar)
        .show(ui, |ui| chrome::status(ui, shell));
    egui::Panel::left("tools")
        .exact_size(40.0)
        .resizable(false)
        .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(4))
        .show(ui, |ui| chrome::toolbar(ui, shell));
    egui::Panel::right("dock")
        .default_size(340.0)
        .min_size(260.0)
        .resizable(true)
        .frame(egui::Frame::new().fill(theme::PANEL))
        .show(ui, |ui| {
            let mut style = Style::from_egui(ui.style());
            style.tab_bar.fill_tab_bar = true;
            DockArea::new(dock)
                .style(style)
                .show_close_buttons(false)
                .show_leaf_close_all_buttons(false)
                .show_leaf_collapse_buttons(false)
                .show_inside(ui, &mut Viewer { shell });
        });
    if shell.tab().is_some_and(|t| t.video.is_some()) {
        egui::Panel::bottom("timeline")
            .frame(
                egui::Frame::new()
                    .fill(theme::PANEL)
                    .inner_margin(egui::Margin::symmetric(8, 4))
                    .stroke(egui::Stroke::new(1.0, theme::BORDER)),
            )
            .show(ui, |ui| timeline::show(ui, shell));
    }
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(theme::CANVAS))
        .show(ui, |ui| chrome::documents(ui, shell));
    chrome::about(ui.ctx(), shell);
    export::window(ui.ctx(), shell);
    palettes::window(ui.ctx(), shell);
}
