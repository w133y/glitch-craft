//! Палітра команд (Ctrl+K): пошук по діях меню, ефектах, пресетах, лінзах, інструментах і
//! панелях. Нечіткий збіг (підпослідовність, бонус за початок слова й поспіль), ↑ / ↓ —
//! вибір, Enter — виконати, Esc — закрити. Ефекти й пресети — примірка, як у Бібліотеці.
use super::falloff::LensTool;
use super::layers::Act;
use super::library::{LibTab, fx_key, preset_key};
use crate::presets::BUILTIN;
use crate::state::Addition;
use crate::{Shell, Tool, theme};
use eframe::egui::{self, Key, Modifiers, RichText, vec2};
use gc_core::transform::Transform;

/// Скільки результатів показувати.
const MAX: usize = 12;

/// Стан відкритої палітри.
#[derive(Default)]
pub struct CommandPalette {
    pub query: String,
    sel: usize,
    focused: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Cmd {
    Open,
    Save,
    SaveAs,
    Export,
    ExportAscii,
    Undo,
    Redo,
    CopyResult,
    Paste,
    Layer(Act),
    Transform(Transform, &'static str),
    Crop,
    Resize,
    Compare,
    Random,
    Shortcuts,
    ConnectAi,
    Palettes,
    Library(LibTab),
    Panel(super::Panel),
    Workspace(super::Workspace),
    Tool(Tool),
    Effect(&'static str),
    Preset(usize),
    Lens(LensTool),
}

struct Entry {
    label: String,
    /// Праворуч: гаряча клавіша або тип (ефект, пресет…).
    hint: String,
    cmd: Cmd,
}

/// Нечіткий збіг `query` у `text`: `None` — не всі символи знайдено по порядку; більше —
/// краще (початок слова, символи поспіль, підрядок цілком).
pub fn fuzzy(query: &str, text: &str) -> Option<i32> {
    let q: Vec<char> = query
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    if q.is_empty() {
        return Some(0);
    }
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let (mut qi, mut score, mut last) = (0, 0i32, None::<usize>);
    for (i, &c) in t.iter().enumerate() {
        if qi < q.len() && c == q[qi] {
            let word_start = i == 0 || !t[i - 1].is_alphanumeric();
            let follows = i > 0 && last == Some(i - 1);
            score += 1 + if word_start { 8 } else { 0 } + if follows { 5 } else { 0 };
            last = Some(i);
            qi += 1;
        }
    }
    if qi < q.len() {
        return None;
    }
    let whole = text
        .to_lowercase()
        .contains(query.trim().to_lowercase().as_str());
    Some(score + if whole { 20 } else { 0 } - t.len() as i32 / 8)
}

fn entries(s: &Shell) -> Vec<Entry> {
    let has_doc = s.tab().is_some();
    let mut v = Vec::new();
    let mut add = |label: String, hint: &str, cmd: Cmd, on: bool| {
        if on {
            v.push(Entry {
                label,
                hint: hint.into(),
                cmd,
            });
        }
    };
    let (can_undo, can_redo) = s.tab().map_or((false, false), |t| {
        (t.history.can_undo(), t.history.can_redo())
    });
    add(s.tr("file-open"), "Ctrl+O", Cmd::Open, true);
    add(s.tr("file-save"), "Ctrl+S", Cmd::Save, has_doc);
    add(s.tr("file-save-as"), "Ctrl+Shift+S", Cmd::SaveAs, has_doc);
    add(s.tr("menu-export"), "Ctrl+Alt+E", Cmd::Export, has_doc);
    add(
        s.tr("file-export-ascii"),
        "",
        Cmd::ExportAscii,
        s.ascii_layer().is_some(),
    );
    add(s.tr("edit-undo"), "Ctrl+Z", Cmd::Undo, can_undo);
    add(s.tr("edit-redo"), "Ctrl+Y", Cmd::Redo, can_redo);
    add(
        s.tr("edit-copy-result"),
        "Ctrl+Shift+C",
        Cmd::CopyResult,
        has_doc,
    );
    add(s.tr("edit-paste"), "Ctrl+V", Cmd::Paste, true);
    for t in LibTab::ALL {
        let label = format!("{}: {}", s.tr("lib-open"), s.tr(t.key()));
        add(label, "A", Cmd::Library(t), has_doc);
    }
    for a in [
        Act::NewText,
        Act::NewAdjust,
        Act::PlaceImage,
        Act::Group,
        Act::Ungroup,
        Act::Duplicate,
        Act::Delete,
        Act::Rename,
        Act::Lock,
        Act::Clip,
        Act::Style,
        Act::ClearStyle,
        Act::MergeDown,
        Act::Flatten,
        Act::Rasterize,
    ] {
        add(
            s.tr(a.key(s)),
            a.shortcut(),
            Cmd::Layer(a),
            super::layers::enabled(s, a),
        );
    }
    let still = s.tab().is_some_and(|t| t.video.is_none());
    for (key, t, label) in [
        ("image-rot-cw", Transform::Rot90, "Rotate"),
        ("image-rot-ccw", Transform::Rot270, "Rotate"),
        ("image-rot-180", Transform::Rot180, "Rotate"),
        ("image-flip-h", Transform::FlipH, "Flip"),
        ("image-flip-v", Transform::FlipV, "Flip"),
    ] {
        add(s.tr(key), "", Cmd::Transform(t, label), still);
    }
    let has_sel = s.tab().is_some_and(|t| t.selection.is_some());
    add(s.tr("image-crop"), "", Cmd::Crop, still && has_sel);
    add(s.tr("image-resize"), "", Cmd::Resize, still);
    add(s.tr("opt-compare"), "\\", Cmd::Compare, has_doc);
    let can_random = s.tab().is_some_and(|t| {
        t.selected.and_then(|id| t.doc.find(id)).is_some_and(|l| {
            matches!(
                l.kind,
                gc_core::LayerKind::Effect(_) | gc_core::LayerKind::Group { .. }
            )
        })
    });
    add(s.tr("opt-random"), "", Cmd::Random, can_random);
    add(s.tr("help-shortcuts"), "F1", Cmd::Shortcuts, true);
    add(s.tr("help-ai"), "", Cmd::ConnectAi, true);
    add(s.tr("menu-palettes"), "", Cmd::Palettes, true);
    for t in [
        Tool::Text,
        Tool::Move,
        Tool::Hand,
        Tool::Zoom,
        Tool::RectSelect,
        Tool::EllipseSelect,
        Tool::Lasso,
        Tool::Pen,
        Tool::Brush,
        Tool::Eraser,
    ] {
        add(
            s.tr(super::chrome::tool_key(t)),
            &s.tr("cmd-tool"),
            Cmd::Tool(t),
            true,
        );
    }
    let window = s.tr("menu-window");
    for p in super::WINDOW_PANELS {
        let label = format!("{window}: {}", s.tr(super::panel_key(p)));
        add(label, "", Cmd::Panel(p), true);
    }
    for w in super::Workspace::ALL {
        let label = format!("{}: {}", s.tr("ws-menu"), s.tr(w.key()));
        add(label, "", Cmd::Workspace(w), true);
    }
    let fx = s.tr("cmd-effect");
    for e in gc_algos::all() {
        let m = e.meta();
        add(m.name.into(), &fx, Cmd::Effect(m.id), has_doc);
    }
    let pr = s.tr("cmd-preset");
    for (i, p) in BUILTIN.iter().enumerate() {
        add(
            s.tr(&format!("preset-{}", p.key)),
            &pr,
            Cmd::Preset(i),
            has_doc,
        );
    }
    let lens = s.tr("cmd-lens");
    for l in LensTool::ALL {
        add(s.tr(l.key()), &lens, Cmd::Lens(l), has_doc);
    }
    v
}

fn run(s: &mut Shell, cmd: Cmd, label: String) {
    match cmd {
        Cmd::Open => s.open_dialog(),
        Cmd::Save => s.save(false),
        Cmd::SaveAs => s.save(true),
        Cmd::Export => s.open_export(),
        Cmd::ExportAscii => s.export_ascii(),
        Cmd::Undo => s.with_tab(crate::state::DocTab::undo),
        Cmd::Redo => s.with_tab(crate::state::DocTab::redo),
        Cmd::CopyResult => s.copy_result(),
        Cmd::Paste => s.paste(),
        Cmd::Layer(a) => super::layers::run(s, a),
        Cmd::Transform(t, name) => s.with_tab(|tab| {
            tab.transform(t, name);
        }),
        Cmd::Crop => {
            if let Some((x, y, w, h)) = s.tab().and_then(|t| t.selection_bounds()) {
                s.with_tab(|tab| {
                    tab.transform(Transform::Crop { x, y, w, h }, "Crop");
                });
            }
        }
        Cmd::Resize => {
            if let Some((w, h)) = s.tab().map(|t| (t.doc.width, t.doc.height)) {
                s.resize_dialog = Some(super::image_menu::ResizeDialog {
                    w,
                    h,
                    keep_ratio: true,
                });
            }
        }
        Cmd::Compare => s.compare = if s.compare.is_some() { None } else { Some(0.5) },
        Cmd::Random => {
            let seed = crate::random::fresh_seed();
            s.with_tab(|t| {
                t.randomize_selected(seed);
            });
        }
        Cmd::Shortcuts => s.show_shortcuts = true,
        Cmd::ConnectAi => s.ai.dialog = true,
        Cmd::Palettes => s.palette_editor.open = true,
        Cmd::Library(t) => s.open_library(t),
        Cmd::Panel(p) => s.toggle_panel = Some(p),
        Cmd::Workspace(w) => s.workspace = Some(w),
        Cmd::Tool(t) => s.tool = t,
        Cmd::Effect(id) => s.set_try_on(&fx_key(id), label, Addition::Effect(id.into())),
        Cmd::Preset(i) => {
            let p = &BUILTIN[i];
            let addition = Addition::Group {
                name: label.clone(),
                layers: (p.layers)(),
            };
            s.set_try_on(&preset_key(p.key), label, addition);
        }
        Cmd::Lens(l) => {
            s.with_tab(|t| {
                t.add_lens_tool(l, &label);
            });
            s.focus_panel = Some(super::Panel::Inspector);
        }
    }
}

/// Вікно палітри (якщо відкрита).
pub fn window(ctx: &egui::Context, s: &mut Shell) {
    let Some(mut st) = s.command.take() else {
        return;
    };
    let all = entries(s);
    let mut ranked: Vec<(i32, usize)> = all
        .iter()
        .enumerate()
        .filter_map(|(i, e)| fuzzy(&st.query, &e.label).map(|sc| (sc, i)))
        .collect();
    // Стабільне сортування: за рівних — порядок списку (дії меню раніше за ефекти).
    ranked.sort_by_key(|a| std::cmp::Reverse(a.0));
    // Розкидані збіги, набагато гірші за найкращий, — лише шум.
    if let Some(&(best, _)) = ranked.first() {
        let floor = (best / 3).max(st.query.chars().count() as i32 * 2);
        ranked.retain(|&(sc, _)| sc >= floor);
    }
    ranked.truncate(MAX);
    // Клавіші — до поля вводу, щоб воно їх не з'їло.
    let (down, up, enter, esc) = ctx.input_mut(|i| {
        (
            i.consume_key(Modifiers::NONE, Key::ArrowDown),
            i.consume_key(Modifiers::NONE, Key::ArrowUp),
            i.consume_key(Modifiers::NONE, Key::Enter),
            i.consume_key(Modifiers::NONE, Key::Escape),
        )
    });
    let n = ranked.len();
    if n > 0 {
        if down {
            st.sel = (st.sel + 1) % n;
        }
        if up {
            st.sel = (st.sel + n - 1) % n;
        }
    }
    st.sel = st.sel.min(n.saturating_sub(1));
    let mut chosen = enter.then_some(st.sel).filter(|_| n > 0);
    let hint = s.tr("cmd-hint");
    let none = s.tr("cmd-none");
    egui::Area::new(egui::Id::unique("command-palette"))
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_TOP, vec2(0.0, 90.0))
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style())
                .inner_margin(10)
                .show(ui, |ui| {
                    ui.set_width(540.0);
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut st.query)
                            .hint_text(format!("🔍 {hint}"))
                            .font(egui::TextStyle::Heading)
                            .desired_width(f32::INFINITY),
                    );
                    if !st.focused {
                        r.request_focus();
                        st.focused = true;
                    }
                    if r.changed() {
                        st.sel = 0;
                    }
                    ui.add_space(4.0);
                    if ranked.is_empty() {
                        ui.label(RichText::new(&none).color(theme::TEXT_DIM));
                    }
                    let w = ui.available_width();
                    for (row, &(_, i)) in ranked.iter().enumerate() {
                        let e = &all[i];
                        let b = egui::Button::selectable(row == st.sel, &e.label)
                            .right_text(RichText::new(&e.hint).color(theme::TEXT_DIM))
                            .min_size(vec2(w, 26.0));
                        let resp = ui.add(b);
                        if resp.clicked() {
                            chosen = Some(row);
                        }
                    }
                });
        });
    if esc {
        return;
    }
    if let Some(row) = chosen {
        let e = &all[ranked[row].1];
        run(s, e.cmd, e.label.clone());
        return;
    }
    s.command = Some(st);
}

#[cfg(test)]
mod tests {
    use super::fuzzy;

    #[test]
    fn fuzzy_ranks_word_starts_and_substrings() {
        assert!(fuzzy("xyz", "Atkinson").is_none());
        assert!(fuzzy("", "Atkinson") == Some(0));
        let fs = fuzzy("fs", "Floyd-Steinberg").unwrap();
        let fs2 = fuzzy("fs", "Fractal Diffuse").unwrap();
        assert!(fs > fs2, "{fs} vs {fs2}");
        let sub = fuzzy("halft", "Halftone").unwrap();
        let scattered = fuzzy("halft", "Hal of the Fame Tool").unwrap_or(0);
        assert!(sub > scattered);
        assert!(fuzzy("зберег", "Зберегти як…").is_some());
    }
}
