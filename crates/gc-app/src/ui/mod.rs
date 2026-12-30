//! The window layout: menu, options bar, toolbar, document tabs + canvas, dock panels, status.
mod ai;
mod bands;
pub(crate) mod beyond;
pub mod brushes;
mod chrome;
pub mod color_picker;
pub mod command;
pub mod crop;
pub mod curves;
mod export;
pub mod falloff;
pub mod formula;
pub mod guides;
mod help;
pub mod history;
pub mod icons;
pub mod image_menu;
mod inspector;
pub mod keys;
mod layer_keys;
pub mod layers;
pub mod library;
mod motion;
pub mod new_doc;
pub mod objects;
mod palettes;
pub mod panels;
pub mod pen;
mod postfx;
pub mod prefs;
pub mod print;
mod recovery;
pub mod select_menu;
pub mod shapes;
pub mod snap;
pub mod style;
pub mod text;
pub mod text_tool;
mod timeline;
pub mod tools;
pub mod tour;
pub use chrome::TIPS;
pub mod widgets;
pub mod xform;

use crate::{Shell, theme};
use eframe::egui;
use egui_dock::{DockArea, DockState, NodeIndex, Style, TabViewer};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Panel {
    /// Document tabs and the canvas (cannot be closed).
    Canvas,
    Timeline,
    /// Everything about the selected layer (formerly "Properties" and "Post-processing").
    Inspector,
    Layers,
    History,
    /// The docked "Library" (usually a drawer above the canvas).
    Library,
}

/// Make a panel the active tab (if it is in the layout).
pub fn focus_panel(dock: &mut DockState<Panel>, p: Panel) {
    if let Some(path) = dock.find_tab(&p) {
        let _ = dock.set_active_tab(path);
    }
}

/// Panels that can be closed and reopened from the "Window" menu (all except the canvas).
pub const WINDOW_PANELS: [Panel; 5] = [
    Panel::Inspector,
    Panel::Layers,
    Panel::History,
    Panel::Library,
    Panel::Timeline,
];

/// The panel name translation key.
pub fn panel_key(p: Panel) -> &'static str {
    match p {
        Panel::Canvas => "panel-canvas",
        Panel::Timeline => "panel-timeline",
        Panel::Inspector => "panel-inspector",
        Panel::Layers => "panel-layers",
        Panel::History => "panel-history",
        Panel::Library => "panel-library",
    }
}

/// Ready panel layouts ("Window ⏵ Workspace").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Workspace {
    /// The canvas on the left; on the right the Inspector, with Layers / History under it.
    Standard,
    /// Like the standard one, plus a full-width timeline at the bottom.
    Video,
    /// The canvas and the Inspector.
    Minimal,
}

impl Workspace {
    pub const ALL: [Workspace; 3] = [Workspace::Standard, Workspace::Video, Workspace::Minimal];

    pub fn key(self) -> &'static str {
        match self {
            Workspace::Standard => "ws-standard",
            Workspace::Video => "ws-video",
            Workspace::Minimal => "ws-minimal",
        }
    }

    pub fn dock(self) -> DockState<Panel> {
        let mut d = DockState::new(vec![Panel::Canvas]);
        let s = d.main_surface_mut();
        let top = match self {
            Workspace::Video => {
                let [top, _] = s.split_below(NodeIndex::root(), 0.74, vec![Panel::Timeline]);
                top
            }
            _ => NodeIndex::root(),
        };
        let [canvas, right] = s.split_right(top, 0.72, vec![Panel::Inspector]);
        if self != Workspace::Minimal {
            s.split_below(right, 0.6, vec![Panel::Layers, Panel::History]);
        }
        // A strip with the single "Canvas" tab is not needed.
        s[canvas].set_tab_bar_hidden(true);
        d
    }
}

pub fn default_dock() -> DockState<Panel> {
    Workspace::Standard.dock()
}

/// A layout from JSON; `None` if it is corrupt or has no canvas.
pub fn layout_from_json(json: &str) -> Option<DockState<Panel>> {
    // The rectangles of nodes not shown yet are NaN, and in JSON they become `null`; egui_dock
    // recomputes them in the first frame anyway, so we put 0.
    fn fix(v: &mut serde_json::Value) {
        match v {
            serde_json::Value::Object(m) => {
                for (k, x) in m.iter_mut() {
                    if x.is_null() && (k == "x" || k == "y") {
                        *x = 0.0.into();
                    } else {
                        fix(x);
                    }
                }
            }
            serde_json::Value::Array(a) => a.iter_mut().for_each(fix),
            _ => {}
        }
    }
    let mut v: serde_json::Value = serde_json::from_str(json).ok()?;
    fix(&mut v);
    let d: DockState<Panel> = serde_json::from_value(v).ok()?;
    d.find_tab(&Panel::Canvas)?;
    Some(d)
}

pub fn layout_to_json(d: &DockState<Panel>) -> String {
    serde_json::to_string(d).expect("layout serializes")
}

/// The same with the places of the windows over the canvas (they are applied when it is loaded).
pub fn layout_with_windows(
    d: &DockState<Panel>,
    windows: &[(egui_dock::SurfaceIndex, egui::Rect)],
) -> String {
    let mut d = d.clone();
    for (i, r) in windows {
        if let Some(w) = d.get_window_state_mut(*i) {
            w.set_position(r.min).set_size(r.size());
        }
    }
    layout_to_json(&d)
}

/// Add a panel if it is missing: the timeline goes under the canvas, the rest to the right panels
/// (or as a new column to the right of the canvas).
pub fn ensure_panel(dock: &mut DockState<Panel>, p: Panel) {
    if dock.find_tab(&p).is_some() {
        return;
    }
    let s = dock.main_surface_mut();
    let canvas = s.find_tab(&Panel::Canvas).map(|(n, _)| n);
    if p == Panel::Timeline {
        match canvas {
            Some(n) => {
                // Room for the animation tracks under the controls.
                s.split_below(n, 0.76, vec![p]);
            }
            None => s.push_to_first_leaf(p),
        }
        return;
    }
    let neighbour = [
        Panel::Inspector,
        Panel::Layers,
        Panel::History,
        Panel::Library,
    ]
    .iter()
    .find_map(|q| s.find_tab(q));
    match (neighbour, canvas) {
        (Some((n, _)), _) => {
            if let Ok(leaf) = s.leaf_mut(n) {
                leaf.append_tab(p);
            }
        }
        (None, Some(n)) => {
            s.split_right(n, 0.76, vec![p]);
        }
        (None, None) => s.push_to_first_leaf(p),
    }
    focus_panel(dock, p);
}

/// Remove a panel (the canvas is not removed).
pub fn close_panel(dock: &mut DockState<Panel>, p: Panel) {
    if p != Panel::Canvas
        && let Some(path) = dock.find_tab(&p)
    {
        dock.remove_tab(path);
    }
}

struct Viewer<'a> {
    shell: &'a mut Shell,
}

impl Viewer<'_> {
    fn ask_menu(&mut self, p: &Panel, r: &egui::Response) {
        if r.secondary_clicked()
            && let Some(at) = r.interact_pointer_pos()
        {
            self.shell.panel_menu = Some((panels::What::Panel(*p), at));
        }
    }
}

impl TabViewer for Viewer<'_> {
    type Tab = Panel;

    fn id(&mut self, tab: &mut Panel) -> egui::Id {
        egui::Id::unique(("panel", *tab))
    }

    fn title(&mut self, tab: &mut Panel) -> egui::WidgetText {
        self.shell.tr(panel_key(*tab)).into()
    }

    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut Panel) {
        let rect = ui.clip_rect();
        self.shell.panel_rects.push((*tab, rect));
        if self.shell.floating.contains(tab) && self.shell.solo.is_none() {
            panels::close_button(ui, self.shell, *tab, rect);
        }
        // A right click where nothing else takes it: the panel's own menu.
        if *tab != Panel::Canvas {
            let id = egui::Id::unique(("panel-back", *tab));
            let back = ui.interact(rect, id, egui::Sense::click());
            self.ask_menu(tab, &back);
        }
        match tab {
            Panel::Canvas => {
                tour::mark(self.shell, tour::CANVAS, ui.max_rect());
                ui.painter().rect_filled(ui.max_rect(), 0.0, theme::CANVAS);
                chrome::documents(ui, self.shell);
            }
            Panel::Timeline => timeline::show(ui, self.shell),
            Panel::Library => library::show(ui, self.shell),
            Panel::Inspector => {
                tour::mark(self.shell, tour::INSPECTOR, ui.max_rect());
                inspector::show(ui, self.shell)
            }
            Panel::Layers => layers::show(ui, self.shell),
            Panel::History => history::show(ui, self.shell),
        }
    }

    /// The tab's right-click menu: hide, pin over the canvas.
    fn on_tab_button(&mut self, tab: &mut Panel, response: &egui::Response) {
        if *tab != Panel::Canvas {
            self.ask_menu(tab, response);
        }
        if response.drag_started_by(egui::PointerButton::Primary)
            && let Some(origin) = response.ctx.input(|i| i.pointer.press_origin())
        {
            self.shell.tab_drag = Some(panels::TabDrag {
                panel: *tab,
                origin,
                window: None,
            });
        }
    }

    /// (The crosses on the tabs only got in the way, so they are off; this is for the one of
    /// a window over the canvas.)
    fn is_closeable(&self, tab: &Panel) -> bool {
        *tab != Panel::Canvas
    }

    fn allowed_in_windows(&self, tab: &mut Panel) -> bool {
        *tab != Panel::Canvas
    }

    fn scroll_bars(&self, tab: &Panel) -> [bool; 2] {
        // Layers and Effects scroll by themselves (so the buttons/search stay in place).
        match tab {
            Panel::Inspector | Panel::History => [false, true],
            Panel::Library | Panel::Layers | Panel::Canvas | Panel::Timeline => [false, false],
        }
    }
}

pub fn show(ui: &mut egui::Ui, shell: &mut Shell, dock: &mut DockState<Panel>) {
    let tip = shell.tr("slider-tip");
    ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::unique(widgets::SLIDER_TIP), tip));
    let wide = shell.tr("slider-wide-tip");
    ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::unique(widgets::WIDE_TIP), wide));
    let bar = egui::Frame::new()
        .fill(theme::PANEL)
        .inner_margin(egui::Margin::symmetric(6, 3));
    if shell.tour.is_some() {
        shell.tour_rects = [None; tour::STEPS];
    }
    let menu = egui::Panel::top("menu")
        .frame(bar)
        .show(ui, |ui| chrome::menu(ui, shell));
    tour::mark(shell, tour::MENU, menu.response.rect);
    let area = ui.available_rect_before_wrap();
    let bars = shell.solo.is_none_or(|x| x.bars);
    if bars {
        panels::bars(ui, shell);
    }
    shell.open_panels = dock.iter_all_tabs().map(|(_, t)| *t).collect();
    shell.floating = dock
        .iter_all_tabs()
        .filter(|(t, _)| !t.surface.is_main())
        .map(|(_, t)| *t)
        .collect();
    shell.panel_rects.clear();
    let middle = egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(theme::PANEL))
        .show(ui, |ui| {
            if let Some(solo) = shell.solo {
                panels::solo(ui, shell, solo.panel);
                return;
            }
            let mut style = Style::from_egui(ui.style());
            // (the empty part of the strip moves a window over the canvas)
            style.tab_bar.fill_tab_bar = false;
            ui.spacing_mut().window_margin = egui::Margin::same(2);
            // The canvas has no tab, and nothing to bring it back with.
            style.buttons.show_tab_bar_size = 0.0;
            style.tab.tab_body.hidden_tab_bar_drag_height = Some(0.0);
            let bounds = ui.max_rect();
            DockArea::new(dock)
                .id(egui::Id::unique("workspace"))
                .style(style)
                .show_leaf_close_all_buttons(false)
                .hidable_tab_bars(true)
                .show_leaf_collapse_buttons(false)
                .show_close_buttons(false)
                .tab_context_menus(false)
                .secondary_button_context_menu(false)
                .secondary_button_on_modifier(false)
                .window_bounds(bounds)
                .show_inside(ui, &mut Viewer { shell });
        });
    if bars {
        panels::floats(ui, shell, middle.response.rect);
    }
    panels::finish(ui.ctx(), shell, area);
    chrome::about(ui.ctx(), shell);
    prefs::window(ui.ctx(), shell);
    chrome::quit_window(ui.ctx(), shell);
    chrome::memory_window(ui.ctx(), shell);
    recovery::window(ui.ctx(), shell);
    export::window(ui.ctx(), shell);
    print::window(ui.ctx(), shell);
    palettes::window(ui.ctx(), shell);
    style::window(ui.ctx(), shell);
    image_menu::windows(ui.ctx(), shell);
    help::window(ui.ctx(), shell);
    command::window(ui.ctx(), shell);
    ai::window(ui.ctx(), shell);
    tour::window(ui.ctx(), shell);
}
