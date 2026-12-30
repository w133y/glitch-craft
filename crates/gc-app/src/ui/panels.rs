//! Where the panels are. The bars (tools, options, status) sit at an edge of the window or over
//! the canvas; the dock's panels sit in the dock or in a window over the canvas. Each is moved
//! by its grip or tab and hidden from its right-click menu; the "Window" menu brings it back.
use super::{Panel, Viewer, chrome, icons, panel_key};
use crate::{Shell, theme};
use eframe::egui::{self, Pos2, Rect, Vec2, pos2, vec2};
use egui_dock::{DockState, SurfaceIndex, TabViewer};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Bar {
    Tools,
    Options,
    Status,
}

impl Bar {
    pub const ALL: [Bar; 3] = [Bar::Tools, Bar::Options, Bar::Status];

    pub fn key(self) -> &'static str {
        match self {
            Bar::Tools => "panel-tools",
            Bar::Options => "panel-options",
            Bar::Status => "panel-status",
        }
    }

    /// Where it may be.
    pub fn places(self) -> &'static [Place] {
        match self {
            Bar::Tools => &[Place::Left, Place::Right, Place::Over],
            Bar::Options => &[Place::Top, Place::Bottom, Place::Over],
            Bar::Status => &[Place::Bottom],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Place {
    Left,
    Right,
    Top,
    Bottom,
    /// Over the canvas, at [`BarAt::pos`].
    Over,
}

impl Place {
    fn key(self) -> &'static str {
        match self {
            Place::Left => "panel-to-left",
            Place::Right => "panel-to-right",
            Place::Top => "panel-to-top",
            Place::Bottom => "panel-to-bottom",
            Place::Over => "panel-pin",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct BarAt {
    pub shown: bool,
    pub place: Place,
    /// The corner of a bar over the canvas, window points.
    pub pos: [f32; 2],
}

/// The bars, kept in the settings.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bars {
    pub tools: BarAt,
    pub options: BarAt,
    pub status: BarAt,
    /// The tools in two columns (they take more by themselves when one does not fit).
    pub two_columns: bool,
}

impl Default for Bars {
    fn default() -> Self {
        let at = |place, pos| BarAt {
            shown: true,
            place,
            pos,
        };
        Self {
            tools: at(Place::Left, [64.0, 110.0]),
            options: at(Place::Top, [120.0, 76.0]),
            status: at(Place::Bottom, [0.0; 2]),
            two_columns: false,
        }
    }
}

impl Bars {
    pub fn at(&self, b: Bar) -> &BarAt {
        match b {
            Bar::Tools => &self.tools,
            Bar::Options => &self.options,
            Bar::Status => &self.status,
        }
    }

    pub fn at_mut(&mut self, b: Bar) -> &mut BarAt {
        match b {
            Bar::Tools => &mut self.tools,
            Bar::Options => &mut self.options,
            Bar::Status => &mut self.status,
        }
    }

    /// Hand-edited settings: only places a bar can be at.
    pub fn sane(mut self) -> Self {
        let d = Self::default();
        for b in Bar::ALL {
            let def = *d.at(b);
            let a = self.at_mut(b);
            if !b.places().contains(&a.place) {
                a.place = def.place;
            }
            if !a.pos.iter().all(|v| v.is_finite()) {
                a.pos = def.pos;
            }
        }
        self
    }
}

/// A bar being dragged by its grip.
#[derive(Clone, Copy, Debug)]
pub struct BarDrag {
    pub bar: Bar,
    /// From the bar's corner to the pointer.
    grab: Vec2,
    /// The pointer left the press point: the bar follows it.
    torn: bool,
}

/// What a right-click menu is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Bar(Bar),
    Panel(Panel),
}

/// One panel in all the room: Tab — the canvas without anything around, ` — the panel under
/// the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Solo {
    pub panel: Panel,
    /// The bars stay.
    pub bars: bool,
}

/// The canvas alone (Tab), with the bars (Shift+Tab); again — everything back.
pub fn toggle_solo(s: &mut Shell, panel: Panel, bars: bool) {
    s.solo = match s.solo {
        Some(_) => None,
        None => Some(Solo { panel, bars }),
    };
}

/// The panel under the pointer (the topmost).
pub fn under_pointer(s: &Shell, ctx: &egui::Context) -> Option<Panel> {
    let p = ctx.input(|i| i.pointer.latest_pos())?;
    let hit = s.panel_rects.iter().rev().find(|(_, r)| r.contains(p));
    hit.map(|x| x.0)
}

/// Show or hide a bar.
pub fn toggle_bar(s: &mut Shell, b: Bar) {
    s.solo = None;
    let a = s.prefs.bars.at_mut(b);
    a.shown = !a.shown;
    s.save_prefs();
}

fn hide(s: &mut Shell, what: What) {
    let key = match what {
        What::Bar(b) => {
            s.prefs.bars.at_mut(b).shown = false;
            s.save_prefs();
            b.key()
        }
        What::Panel(p) => {
            s.toggle_panel = Some(p);
            panel_key(p)
        }
    };
    let name = s.tr(key);
    let text = s.tr1("panel-hidden", "name", name);
    s.notify(text, false);
}

/// Checkboxes of everything that can be shown (the "Window" menu and "Panels" in the
/// right-click menus).
pub fn list(ui: &mut egui::Ui, s: &mut Shell) {
    for b in Bar::ALL {
        let mut on = s.prefs.bars.at(b).shown;
        if ui.checkbox(&mut on, s.tr(b.key())).clicked() {
            toggle_bar(s, b);
        }
    }
    ui.separator();
    for p in super::WINDOW_PANELS {
        let mut on = s.open_panels.contains(&p);
        if ui.checkbox(&mut on, s.tr(panel_key(p))).clicked() {
            s.solo = None;
            s.toggle_panel = Some(p);
        }
    }
}

fn entry(ui: &mut egui::Ui, icon: &str, text: String) -> bool {
    ui.button(format!("{icon}  {text}")).clicked()
}

/// The right-click menu of a bar or a panel.
fn menu(ui: &mut egui::Ui, s: &mut Shell, what: What) {
    items(ui, s, what);
    ui.separator();
    ui.menu_button(s.tr("panel-list"), |ui| list(ui, s));
}

/// What can be done with a bar or a panel.
pub fn items(ui: &mut egui::Ui, s: &mut Shell, what: What) {
    let name = s.tr(match what {
        What::Bar(b) => b.key(),
        What::Panel(p) => panel_key(p),
    });
    if entry(ui, icons::HIDE, s.tr1("panel-hide", "name", name)) {
        hide(s, what);
        ui.close();
    }
    match what {
        What::Bar(b) => {
            let at = *s.prefs.bars.at(b);
            if b.places().len() > 1 {
                ui.separator();
            }
            for &place in b.places().iter().filter(|_| b.places().len() > 1) {
                let icon = match place {
                    Place::Over => icons::PIN,
                    _ => icons::DOCK,
                };
                let text = format!("{icon}  {}", s.tr(place.key()));
                if ui.selectable_label(at.place == place, text).clicked() {
                    s.prefs.bars.at_mut(b).place = place;
                    s.save_prefs();
                    ui.close();
                }
            }
            if b == Bar::Tools {
                let label = s.tr("panel-two-columns");
                if ui.checkbox(&mut s.prefs.bars.two_columns, label).clicked() {
                    s.save_prefs();
                }
            }
        }
        What::Panel(p) => {
            let over = s.floating.contains(&p);
            let (icon, key) = if over {
                (icons::DOCK, "panel-to-dock")
            } else {
                (icons::PIN, "panel-pin")
            };
            if entry(ui, icon, s.tr(key)) {
                s.pin_panel = Some(p);
                ui.close();
            }
        }
    }
}

/// The menu asked for with the right button, where it was pressed.
fn popup(ctx: &egui::Context, s: &mut Shell) {
    let Some((what, at)) = s.panel_menu else {
        return;
    };
    let id = egui::Id::unique("panel-menu");
    let layer = egui::LayerId::new(egui::Order::Middle, id);
    let mut open = true;
    // (a little away: the pointer does not cover the first item)
    egui::Popup::new(id, ctx.clone(), at + vec2(3.0, 2.0), layer)
        .kind(egui::PopupKind::Menu)
        .layout(egui::Layout::top_down_justified(egui::Align::Min))
        .style(egui::containers::menu::menu_style)
        .gap(0.0)
        .open_bool(&mut open)
        .show(|ui| menu(ui, s, what));
    if !open {
        s.panel_menu = None;
    }
}

/// A right click anywhere on a bar (what opens its own menu there took the click already).
fn right_click(ui: &egui::Ui, s: &mut Shell, b: Bar, rect: Rect) {
    let hit = ui.input(|i| {
        i.pointer
            .secondary_clicked()
            .then(|| i.pointer.interact_pos())
            .flatten()
    });
    if let Some(p) = hit.filter(|p| rect.contains(*p))
        && ui.ctx().layer_id_at(p) == Some(ui.layer_id())
        && s.tool_flyout.is_none()
    {
        s.panel_menu = Some((What::Bar(b), p));
    }
}

/// The dots a bar is dragged by.
pub fn grip(ui: &mut egui::Ui, s: &mut Shell, b: Bar) {
    let (icon, size) = match b {
        Bar::Tools => (icons::GRIP_H, vec2(30.0, 9.0)),
        _ => (icons::GRIP_V, vec2(10.0, 22.0)),
    };
    let (r, resp) = ui.allocate_exact_size(size, egui::Sense::drag());
    let color = if resp.hovered() || resp.dragged() {
        theme::TEXT
    } else {
        theme::TEXT_DIM
    };
    ui.painter().text(
        r.center(),
        egui::Align2::CENTER_CENTER,
        icon,
        egui::FontId::proportional(14.0),
        color,
    );
    let tip = s.tr("panel-grip");
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{tip}: {}", b.key()))
    });
    let resp = resp.on_hover_text(s.tr("panel-grip-tip"));
    if resp.drag_started_by(egui::PointerButton::Primary)
        && let Some(p) = ui.input(|i| i.pointer.press_origin())
    {
        s.bar_drag = Some(BarDrag {
            bar: b,
            grab: p - r.min + vec2(6.0, 6.0),
            torn: false,
        });
    }
    resp.on_hover_cursor(egui::CursorIcon::Grab);
}

/// The edge a bar dropped at `p` goes to.
fn edge(b: Bar, area: Rect, p: Pos2) -> Option<Place> {
    const NEAR: f32 = 26.0;
    let place = match b {
        Bar::Tools if p.x < area.left() + NEAR => Place::Left,
        Bar::Tools if p.x > area.right() - NEAR => Place::Right,
        Bar::Options if p.y < area.top() + NEAR => Place::Top,
        Bar::Options if p.y > area.bottom() - NEAR => Place::Bottom,
        _ => return None,
    };
    Some(place)
}

/// A dragged bar follows the pointer; at an edge it is put there on release.
fn drag(ctx: &egui::Context, s: &mut Shell, area: Rect) {
    let Some(mut d) = s.bar_drag else { return };
    let (p, origin, down) = ctx.input(|i| {
        let p = &i.pointer;
        (p.latest_pos(), p.press_origin(), p.primary_down())
    });
    let Some(p) = p else { return };
    if down {
        d.torn |= origin.is_some_and(|o| o.distance(p) > 6.0);
        s.bar_drag = Some(d);
        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
    } else {
        s.bar_drag = None;
    }
    if !d.torn {
        return;
    }
    let to = edge(d.bar, area, p);
    let a = s.prefs.bars.at_mut(d.bar);
    let corner = p - d.grab;
    a.pos = [corner.x, corner.y];
    a.place = Place::Over;
    if !down {
        if let Some(place) = to {
            a.place = place;
        }
        s.save_prefs();
    } else if let Some(place) = to {
        const W: f32 = 4.0;
        let strip = match place {
            Place::Left => Rect::from_min_max(area.min, pos2(area.left() + W, area.bottom())),
            Place::Right => Rect::from_min_max(pos2(area.right() - W, area.top()), area.max),
            Place::Bottom => Rect::from_min_max(pos2(area.left(), area.bottom() - W), area.max),
            _ => Rect::from_min_max(area.min, pos2(area.right(), area.top() + W)),
        };
        ctx.layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            egui::Id::unique("bar-edge"),
        ))
        .rect_filled(strip, 2.0, theme::ACCENT);
    }
    ctx.request_repaint();
}

/// The width of the tools panel's contents.
fn tools_width(cols: usize) -> f32 {
    32.0 + 34.0 * (cols - 1) as f32
}

/// How many columns the tools take in `height`.
fn tool_columns(s: &Shell, height: f32) -> usize {
    let tall = |cols: usize| {
        let blocks = &s.toolbar.blocks;
        let rows: usize = blocks.iter().map(|b| b.len().div_ceil(cols)).sum();
        // Rows and the lines between blocks, the grip and the two colours.
        rows as f32 * 34.0 + blocks.len() as f32 * 10.0 + 13.0 + 36.0
    };
    let first = if s.prefs.bars.two_columns { 2 } else { 1 };
    (first..5).find(|&c| tall(c) <= height).unwrap_or(5)
}

fn frame(b: Bar) -> egui::Frame {
    let f = egui::Frame::new().fill(theme::PANEL);
    match b {
        Bar::Tools => f.inner_margin(4),
        Bar::Options => f
            .inner_margin(egui::Margin::symmetric(6, 3))
            .stroke(egui::Stroke::new(1.0, theme::BORDER)),
        Bar::Status => f.inner_margin(egui::Margin::symmetric(6, 3)),
    }
}

fn contents(ui: &mut egui::Ui, s: &mut Shell, b: Bar, cols: usize) {
    match b {
        Bar::Tools => chrome::toolbar(ui, s, cols),
        Bar::Options => {
            ui.horizontal(|ui| {
                grip(ui, s, b);
                chrome::options(ui, s);
            });
        }
        Bar::Status => chrome::status(ui, s),
    }
}

/// The bars at the edges of the window (over the canvas — [`floats`]).
pub(super) fn bars(ui: &mut egui::Ui, s: &mut Shell) {
    // The status bar first: the options go above it.
    for b in [Bar::Status, Bar::Options, Bar::Tools] {
        let at = *s.prefs.bars.at(b);
        if !at.shown || at.place == Place::Over {
            continue;
        }
        let cols = tool_columns(s, ui.available_height() - 8.0);
        let panel = match at.place {
            Place::Top => egui::Panel::top(b.key()),
            Place::Bottom => egui::Panel::bottom(b.key()),
            Place::Right => egui::Panel::right(b.key()),
            _ => egui::Panel::left(b.key()),
        };
        let panel = match b {
            Bar::Tools => panel.exact_size(tools_width(cols) + 8.0).resizable(false),
            _ => panel,
        };
        let r = panel
            .frame(frame(b))
            .show(ui, |ui| contents(ui, s, b, cols))
            .response
            .rect;
        right_click(ui, s, b, r);
        if b == Bar::Tools {
            super::tour::mark(s, super::tour::TOOLS, r);
        }
    }
}

/// The bars pinned over the canvas.
pub(super) fn floats(ui: &mut egui::Ui, s: &mut Shell, area: Rect) {
    for b in [Bar::Options, Bar::Tools] {
        let at = *s.prefs.bars.at(b);
        if !at.shown || at.place != Place::Over {
            continue;
        }
        let cols = tool_columns(s, area.height() - 12.0);
        let shadow = ui.visuals().popup_shadow;
        egui::Area::new(egui::Id::unique(("bar", b)))
            .order(egui::Order::Middle)
            .constrain_to(area.shrink(2.0))
            .fixed_pos(pos2(at.pos[0], at.pos[1]))
            .show(ui.ctx(), |ui| {
                let r = frame(b)
                    .stroke(egui::Stroke::new(1.0, theme::BORDER))
                    .corner_radius(5.0)
                    .shadow(shadow)
                    .show(ui, |ui| {
                        ui.set_width(match b {
                            Bar::Tools => tools_width(cols),
                            _ => super::chrome::options_width(ui.ctx())
                                .min(area.width() - 24.0)
                                .max(300.0),
                        });
                        contents(ui, s, b, cols);
                    })
                    .response
                    .rect;
                right_click(ui, s, b, r);
                if b == Bar::Tools {
                    super::tour::mark(s, super::tour::TOOLS, r);
                }
            });
    }
}

/// After everything is drawn: dragging, the menu, and how to get back from [`Solo`].
pub(super) fn finish(ctx: &egui::Context, s: &mut Shell, area: Rect) {
    drag(ctx, s, area);
    popup(ctx, s);
    // Without the bars nothing else says how they come back.
    let id = egui::Id::unique("solo-since");
    let now = ctx.input(|i| i.time);
    if s.solo.is_none_or(|x| x.bars) {
        ctx.data_mut(|d| d.remove::<f64>(id));
        return;
    }
    let since = ctx.data_mut(|d| *d.get_temp_mut_or(id, now));
    let left = (3.0 - (now - since)) as f32;
    if left > 0.0 {
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, id));
        let a = left.min(1.0);
        let text = s.tr("panel-solo-hint");
        let color = theme::TEXT.gamma_multiply(a);
        let g = painter.layout_no_wrap(text, egui::FontId::proportional(14.0), color);
        let at = area.center_bottom() - vec2(g.size().x / 2.0, 48.0);
        let bg = Rect::from_min_size(at, g.size()).expand2(vec2(12.0, 7.0));
        painter.rect_filled(bg, 6.0, egui::Color32::from_black_alpha((190.0 * a) as u8));
        painter.galley(at, g, color);
        ctx.request_repaint();
    }
}

/// Only one panel in the whole area.
pub(super) fn solo(ui: &mut egui::Ui, s: &mut Shell, mut p: Panel) {
    let mut v = Viewer { shell: s };
    if v.scroll_bars(&p)[1] {
        egui::ScrollArea::vertical()
            .id_salt("solo")
            .auto_shrink(false)
            .show(ui, |ui| {
                egui::Frame::new()
                    .inner_margin(8)
                    .show(ui, |ui| v.ui(ui, &mut p));
            });
    } else {
        v.ui(ui, &mut p);
    }
}

// ---- The dock's panels in windows over the canvas ----

/// The egui id of a dock window (the library makes it so).
fn window_id(i: SurfaceIndex) -> egui::Id {
    egui::Id::unique(format!("window {i:?}"))
}

/// The panels in windows, with the windows' rectangles.
pub fn windows(dock: &DockState<Panel>, ctx: &egui::Context) -> Vec<(SurfaceIndex, Rect)> {
    let mut v: Vec<(SurfaceIndex, Rect)> = Vec::new();
    for (path, _) in dock.iter_all_tabs() {
        let i = path.surface;
        if !i.is_main()
            && v.iter().all(|x| x.0 != i)
            && let Some(r) = ctx.memory(|m| m.area_rect(window_id(i)))
        {
            v.push((i, r));
        }
    }
    v
}

/// Whether a panel is in a window over the canvas.
pub fn is_floating(dock: &DockState<Panel>, p: Panel) -> bool {
    dock.find_tab(&p).is_some_and(|t| !t.surface.is_main())
}

/// Put a panel in a window over the canvas (`at` — where; `None` — the canvas's right corner).
pub fn pin(dock: &mut DockState<Panel>, p: Panel, canvas: Rect, at: Option<Rect>) {
    if p == Panel::Canvas {
        return;
    }
    super::ensure_panel(dock, p);
    let Some(path) = dock.find_tab(&p) else {
        return;
    };
    let n = dock
        .iter_all_tabs()
        .filter(|(t, _)| !t.surface.is_main() && t.surface != path.surface)
        .count() as f32;
    let was = dock[path.node_path()]
        .rect()
        .filter(|r| r.is_finite() && r.is_positive())
        .map_or(vec2(320.0, 380.0), |r| r.size());
    let r = at.unwrap_or_else(|| {
        let most = (canvas.size() * vec2(0.6, 0.75)).max(vec2(240.0, 180.0));
        let wide = if p == Panel::Timeline { 720.0 } else { 380.0 };
        let size = was.clamp(
            vec2(240.0, 180.0),
            most.min(vec2(wide, 560.0)).max(vec2(240.0, 180.0)),
        );
        // Several do not cover each other's tabs.
        let off = vec2(-14.0 - size.x - 26.0 * n, 14.0 + 30.0 * n);
        Rect::from_min_size(canvas.right_top() + off, size)
    });
    let i = dock.detach_tab(path, r);
    if let Some(w) = dock.get_window_state_mut(i) {
        w.set_position(r.min).set_size(r.size());
    }
}

/// A panel dragged by its tab.
#[derive(Clone, Copy, Debug)]
pub struct TabDrag {
    pub panel: Panel,
    /// Where it was pressed.
    pub origin: Pos2,
    /// The window it was alone in.
    pub window: Option<Rect>,
}

/// The only panel in a window, and the window.
fn alone(dock: &DockState<Panel>, p: Panel) -> Option<SurfaceIndex> {
    let i = dock.find_tab(&p)?.surface;
    let n = dock.iter_all_tabs().filter(|(t, _)| t.surface == i).count();
    (!i.is_main() && n == 1).then_some(i)
}

impl TabDrag {
    /// The drag has begun: remember the panel's window.
    pub fn begin(&mut self, dock: &DockState<Panel>, windows: &[(SurfaceIndex, Rect)]) {
        let i = alone(dock, self.panel);
        self.window = windows.iter().find(|x| Some(x.0) == i).map(|x| x.1);
    }

    /// Dropped at `p`: if it is in a window of its own, the window moves as far as the pointer
    /// did; a new one is held by the tab.
    pub fn end(&self, dock: &mut DockState<Panel>, p: Pos2) {
        let by = p - self.origin;
        if by.length() < 6.0 {
            return;
        }
        if let Some(i) = alone(dock, self.panel)
            && let Some(w) = dock.get_window_state_mut(i)
        {
            match self.window {
                Some(r) => w.set_position(r.min + by).set_size(r.size()),
                None => w.set_position(p - vec2(40.0, 14.0)),
            };
        }
    }
}

/// The cross on the tab strip of a window over the canvas; `body` — the panel's own place.
pub(super) fn close_button(ui: &mut egui::Ui, s: &mut Shell, p: Panel, body: Rect) {
    let r = Rect::from_min_max(
        pos2(body.right() - 22.0, body.top() - 23.0),
        pos2(body.right() - 2.0, body.top() - 3.0),
    );
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(r).id_salt("close-window"));
    ui.set_clip_rect(r);
    let b = egui::Button::new(icons::CLOSE)
        .frame(false)
        .min_size(r.size());
    let tip = s.tr1("panel-hide", "name", s.tr(panel_key(p)));
    if ui.put(r, b).on_hover_text(tip).clicked() {
        hide(s, What::Panel(p));
    }
}

/// Put a panel from a window back among the docked ones.
pub fn unpin(dock: &mut DockState<Panel>, p: Panel) {
    if is_floating(dock, p)
        && let Some(path) = dock.find_tab(&p)
    {
        dock.remove_tab(path);
        super::ensure_panel(dock, p);
        super::focus_panel(dock, p);
    }
}

/// The canvas is alone in its place and without a tab: a panel dropped onto it is pinned over
/// it, at the pointer.
pub fn tidy(dock: &mut DockState<Panel>, canvas: Rect, pointer: Option<Pos2>) {
    let Some(at) = dock.find_tab(&Panel::Canvas).map(|t| t.node_path()) else {
        return;
    };
    let guests: Vec<Panel> = dock
        .iter_all_tabs()
        .filter(|(t, p)| t.node_path() == at && **p != Panel::Canvas)
        .map(|(_, p)| *p)
        .collect();
    for p in guests {
        let r = pointer.map(|q| Rect::from_min_size(q - vec2(40.0, 12.0), vec2(320.0, 380.0)));
        pin(dock, p, canvas, r);
    }
    wide_enough(dock);
    let leaves: Vec<_> = dock
        .iter_all_tabs()
        .map(|(t, p)| (t.node_path(), *p))
        .collect();
    for (node, p) in leaves {
        dock[node].set_tab_bar_hidden(p == Panel::Canvas);
    }
}

/// The panels beside the canvas are not narrower than their contents need (a small window).
fn wide_enough(dock: &mut DockState<Panel>) {
    const LEAST: f32 = 280.0;
    let tree = dock.main_surface_mut();
    let Some(mut n) = tree.find_tab(&Panel::Canvas).map(|x| x.0) else {
        return;
    };
    while let Some(up) = n.parent() {
        if let egui_dock::Node::Horizontal(split) = &mut tree[up] {
            let all = split.rect.width();
            let least = LEAST / all;
            // (not when the canvas would get less than the panels)
            if all.is_finite() && all > LEAST * 2.2 {
                split.fraction = if n.is_left() {
                    split.fraction.min(1.0 - least)
                } else {
                    split.fraction.max(least)
                };
            }
        }
        n = up;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_from_edited_settings() {
        let mut b = Bars::default();
        b.tools.place = Place::Top;
        b.options.pos = [f32::NAN, 3.0];
        b.status.place = Place::Over;
        assert_eq!(b.sane(), Bars::default());
        // Settings written before there were bars.
        let s: crate::settings::Settings = serde_json::from_str(r#"{"lang":"uk"}"#).unwrap();
        assert_eq!(s.bars, Bars::default());
    }

    #[test]
    fn bars_go_to_the_edge_they_are_dropped_at() {
        let area = Rect::from_min_size(pos2(0.0, 30.0), vec2(1000.0, 700.0));
        assert_eq!(edge(Bar::Tools, area, pos2(5.0, 300.0)), Some(Place::Left));
        assert_eq!(
            edge(Bar::Tools, area, pos2(990.0, 40.0)),
            Some(Place::Right)
        );
        assert_eq!(edge(Bar::Tools, area, pos2(500.0, 35.0)), None);
        assert_eq!(
            edge(Bar::Options, area, pos2(500.0, 35.0)),
            Some(Place::Top)
        );
        assert_eq!(
            edge(Bar::Options, area, pos2(5.0, 725.0)),
            Some(Place::Bottom)
        );
    }

    #[test]
    fn panels_are_pinned_over_the_canvas_and_put_back() {
        let canvas = Rect::from_min_size(pos2(50.0, 80.0), vec2(900.0, 700.0));
        let mut d = super::super::default_dock();
        let order = |d: &DockState<Panel>| {
            let mut v: Vec<_> = d.iter_all_tabs().map(|(_, p)| *p).collect();
            v.sort_by_key(|p| *p as u8);
            v
        };
        let all = order(&d);
        pin(&mut d, Panel::Layers, canvas, None);
        pin(&mut d, Panel::Canvas, canvas, None);
        assert!(is_floating(&d, Panel::Layers) && !is_floating(&d, Panel::Canvas));
        assert_eq!(order(&d), all);
        // The layout keeps the window and its place.
        let i = d.find_tab(&Panel::Layers).unwrap().surface;
        let r = Rect::from_min_size(pos2(300.0, 200.0), vec2(280.0, 330.0));
        let json = super::super::layout_with_windows(&d, &[(i, r)]);
        let back = super::super::layout_from_json(&json).unwrap();
        assert!(is_floating(&back, Panel::Layers));
        assert!(json.contains("300.0") && json.contains("330.0"), "{json}");
        unpin(&mut d, Panel::Layers);
        assert!(!is_floating(&d, Panel::Layers));
        assert_eq!(order(&d), all);
        // Dropped among the canvas's tabs: over the canvas.
        let c = d.find_tab(&Panel::Canvas).unwrap();
        let h = d.find_tab(&Panel::History).unwrap();
        d.remove_tab(h);
        d.leaf_mut(c.node_path())
            .unwrap()
            .append_tab(Panel::History);
        tidy(&mut d, canvas, Some(pos2(400.0, 300.0)));
        assert!(is_floating(&d, Panel::History));
        assert_eq!(order(&d), all);
    }
}
