//! Розкладка вікна: меню, options bar, тулбар, вкладки документів + полотно, dock-панелі, статус.
mod ai;
mod chrome;
pub mod command;
pub mod crop;
pub mod curves;
mod export;
pub mod falloff;
pub mod guides;
mod help;
pub mod history;
pub mod image_menu;
mod inspector;
pub mod layers;
pub mod library;
mod motion;
mod palettes;
pub mod pen;
mod postfx;
pub mod style;
pub mod text;
pub mod text_tool;
mod timeline;
mod tools;
pub mod tour;
pub use chrome::TIPS;
pub mod widgets;
pub mod xform;

use crate::{Shell, theme};
use eframe::egui;
use egui_dock::{DockArea, DockState, NodeIndex, Style, TabViewer};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Panel {
    /// Вкладки документів і полотно (не закривається).
    Canvas,
    Timeline,
    /// Усе про вибраний шар (колишні «Властивості» й «Постобробка»).
    Inspector,
    Layers,
    History,
    /// Закріплена «Бібліотека» (зазвичай — шухляда над полотном).
    Library,
}

/// Зробити панель активною вкладкою (якщо вона є в розкладці).
pub fn focus_panel(dock: &mut DockState<Panel>, p: Panel) {
    if let Some(path) = dock.find_tab(&p) {
        let _ = dock.set_active_tab(path);
    }
}

/// Панелі, які можна закрити й знову відкрити з меню «Вікно» (усі, крім полотна).
pub const WINDOW_PANELS: [Panel; 5] = [
    Panel::Inspector,
    Panel::Layers,
    Panel::History,
    Panel::Library,
    Panel::Timeline,
];

/// Ключ перекладу назви панелі.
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

/// Готові розкладки панелей («Вікно ⏵ Робочий простір»).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Workspace {
    /// Полотно ліворуч; праворуч Інспектор, під ним Шари / Історія.
    Standard,
    /// Як стандартний, плюс таймлайн на всю ширину внизу.
    Video,
    /// Полотно й Інспектор.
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
        // Смужка з єдиною вкладкою «Полотно» не потрібна.
        s[canvas].set_tab_bar_hidden(true);
        d
    }
}

pub fn default_dock() -> DockState<Panel> {
    Workspace::Standard.dock()
}

/// Розкладка з JSON; `None`, якщо зіпсована або без полотна.
pub fn layout_from_json(json: &str) -> Option<DockState<Panel>> {
    // Прямокутники ще не показаних вузлів — NaN, у JSON вони стають `null`; egui_dock
    // однаково перераховує їх у першому кадрі, тож підставляємо 0.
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

/// Додати панель, якщо її немає: таймлайн — під полотном, решта — до правих панелей
/// (або новою колонкою праворуч від полотна).
pub fn ensure_panel(dock: &mut DockState<Panel>, p: Panel) {
    if dock.find_tab(&p).is_some() {
        return;
    }
    let s = dock.main_surface_mut();
    let canvas = s.find_tab(&Panel::Canvas).map(|(n, _)| n);
    if p == Panel::Timeline {
        match canvas {
            Some(n) => {
                s.split_below(n, 0.88, vec![p]);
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

/// Прибрати панель (полотно не прибирається).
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

impl TabViewer for Viewer<'_> {
    type Tab = Panel;

    fn id(&mut self, tab: &mut Panel) -> egui::Id {
        egui::Id::unique(("panel", *tab))
    }

    fn title(&mut self, tab: &mut Panel) -> egui::WidgetText {
        self.shell.tr(panel_key(*tab)).into()
    }

    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut Panel) {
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

    /// Панелі закриваються з меню «Вікно» — хрестики на вкладках лише заважали.
    fn is_closeable(&self, _tab: &Panel) -> bool {
        false
    }

    fn allowed_in_windows(&self, tab: &mut Panel) -> bool {
        *tab != Panel::Canvas
    }

    fn scroll_bars(&self, tab: &Panel) -> [bool; 2] {
        // Шари й Ефекти прокручуються самі (щоб кнопки/пошук лишалися на місці).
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
    egui::Panel::top("options")
        .frame(bar.stroke(egui::Stroke::new(1.0, theme::BORDER)))
        .show(ui, |ui| chrome::options(ui, shell));
    egui::Panel::bottom("status")
        .frame(bar)
        .show(ui, |ui| chrome::status(ui, shell));
    let tools = egui::Panel::left("tools")
        .exact_size(40.0)
        .resizable(false)
        .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(4))
        .show(ui, |ui| chrome::toolbar(ui, shell));
    tour::mark(shell, tour::TOOLS, tools.response.rect);
    shell.open_panels = dock.iter_all_tabs().map(|(_, t)| *t).collect();
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(theme::PANEL))
        .show(ui, |ui| {
            let mut style = Style::from_egui(ui.style());
            style.tab_bar.fill_tab_bar = true;
            DockArea::new(dock)
                .id(egui::Id::unique("workspace"))
                .style(style)
                .show_leaf_close_all_buttons(false)
                .hidable_tab_bars(true)
                .show_leaf_collapse_buttons(false)
                .show_inside(ui, &mut Viewer { shell });
        });
    chrome::about(ui.ctx(), shell);
    chrome::settings_window(ui.ctx(), shell);
    chrome::memory_window(ui.ctx(), shell);
    export::window(ui.ctx(), shell);
    palettes::window(ui.ctx(), shell);
    style::window(ui.ctx(), shell);
    image_menu::windows(ui.ctx(), shell);
    help::window(ui.ctx(), shell);
    command::window(ui.ctx(), shell);
    ai::window(ui.ctx(), shell);
    tour::window(ui.ctx(), shell);
}
