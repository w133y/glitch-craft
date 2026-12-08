//! Інструмент «Перо»: контур із кутових і гладких вузлів (Безьє) → виділення.
//! Клік — кутовий вузол, перетягування — гладкий (тягнемо ручку).
//! Замкнення — клік у перший вузол або Enter; Backspace прибирає останній вузол, Esc скасовує.
//! Без чернетки перетягування вузла готового контуру пересуває його.
use crate::selection::{PenNode, Selection, Shape, pen_polyline};
use crate::{Shell, theme};
use eframe::egui::{self, Color32, Pos2, Rect, Stroke, pos2, vec2};

/// Контур, який зараз малюють (координати документа).
#[derive(Clone, Debug, Default)]
pub struct PenDraft {
    pub nodes: Vec<PenNode>,
}

/// Що тягнуть пером.
#[derive(Clone, Copy, Debug)]
pub enum PenDrag {
    /// Ручку щойно поставленого вузла чернетки.
    Handle(usize),
    /// Вузол готового контуру-виділення.
    Node(usize),
}

/// Радіус захоплення вузла, пікселі екрана.
const GRAB: f32 = 8.0;

fn to_doc(p: Pos2, r: Rect, zoom: f32) -> [f32; 2] {
    [(p.x - r.min.x) / zoom, (p.y - r.min.y) / zoom]
}

fn to_screen(p: [f32; 2], r: Rect, zoom: f32) -> Pos2 {
    pos2(r.min.x + p[0] * zoom, r.min.y + p[1] * zoom)
}

fn near(a: [f32; 2], b: [f32; 2], zoom: f32) -> bool {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt() * zoom <= GRAB
}

/// Вузли контуру поточного виділення, якщо його намальовано пером.
fn sel_nodes(s: &Shell) -> Option<Vec<PenNode>> {
    match &s.tab()?.selection.as_ref()?.shape {
        Shape::Pen { nodes, .. } => Some(nodes.clone()),
        _ => None,
    }
}

/// Чи можна замкнути чернетку кліком у перший вузол.
fn closable(d: &PenDraft) -> bool {
    d.nodes.len() >= 3 || (d.nodes.len() == 2 && d.nodes.iter().any(|n| !n.is_corner()))
}

/// Замкнути чернетку у виділення (Enter або клік у перший вузол).
pub fn finish(s: &mut Shell) {
    s.pen_drag = None;
    let Some(d) = s.pen.take() else {
        return;
    };
    let shape = Shape::Pen {
        nodes: d.nodes,
        round: s.pen_round / 100.0,
    };
    if !shape.is_meaningful() {
        return;
    }
    let feather = s.feather;
    s.with_tab(|t| t.selection = Some(Selection::new(shape, feather)));
    let msg = s.tr("msg-pen-closed");
    s.notify(msg, false);
}

/// Прибрати останній вузол чернетки (Backspace / Delete).
pub fn undo_node(s: &mut Shell) {
    s.pen_drag = None;
    if let Some(d) = &mut s.pen {
        d.nodes.pop();
        if d.nodes.is_empty() {
            s.pen = None;
        }
    }
}

/// Нове заокруглення (0–100 %) — і для контуру, вже виділеного пером.
pub fn set_round(s: &mut Shell, v: f32) {
    if v == s.pen_round {
        return;
    }
    s.pen_round = v;
    s.with_tab(|t| {
        if let Some(Selection {
            shape: Shape::Pen { round, .. },
            ..
        }) = &mut t.selection
        {
            *round = v / 100.0;
        }
    });
}

/// Обробка пера на полотні.
pub fn tool(ui: &egui::Ui, s: &mut Shell, resp: &egui::Response, r: Rect, zoom: f32) {
    let started = resp.drag_started_by(egui::PointerButton::Primary);
    if (started || resp.clicked())
        && let Some(p) = ui
            .input(|i| i.pointer.press_origin())
            .or(resp.interact_pointer_pos())
    {
        let q = to_doc(p, r, zoom);
        let close = s
            .pen
            .as_ref()
            .is_some_and(|d| closable(d) && near(q, d.nodes[0].p, zoom));
        let edit = if s.pen.is_none() && started {
            sel_nodes(s).and_then(|n| n.iter().position(|v| near(q, v.p, zoom)))
        } else {
            None
        };
        if close {
            finish(s);
        } else if let Some(i) = edit {
            s.pen_drag = Some(PenDrag::Node(i));
        } else {
            let d = s.pen.get_or_insert_with(PenDraft::default);
            d.nodes.push(PenNode::corner(q));
            let last = d.nodes.len() - 1;
            if started {
                s.pen_drag = Some(PenDrag::Handle(last));
            }
        }
    }
    if resp.dragged()
        && let (Some(drag), Some(p)) = (s.pen_drag, ui.input(|i| i.pointer.hover_pos()))
    {
        let q = to_doc(p, r, zoom);
        match drag {
            PenDrag::Handle(i) => {
                if let Some(n) = s.pen.as_mut().and_then(|d| d.nodes.get_mut(i)) {
                    let h = [q[0] - n.p[0], q[1] - n.p[1]];
                    // Короткий ривок мишею — усе ще кутовий вузол.
                    *n = if (h[0] * h[0] + h[1] * h[1]).sqrt() * zoom < 3.0 {
                        PenNode::corner(n.p)
                    } else {
                        PenNode::smooth(n.p, h)
                    };
                }
            }
            PenDrag::Node(i) => s.with_tab(|t| {
                if let Some(Selection {
                    shape: Shape::Pen { nodes, .. },
                    ..
                }) = &mut t.selection
                    && let Some(n) = nodes.get_mut(i)
                {
                    n.p = q;
                }
            }),
        }
    }
    if resp.drag_stopped() {
        s.pen_drag = None;
    }
}

fn node_box(painter: &egui::Painter, c: Pos2, filled: bool, hot: bool) {
    let rect = Rect::from_center_size(c, vec2(7.0, 7.0));
    let fill = if filled {
        theme::ACCENT
    } else {
        Color32::WHITE
    };
    painter.rect_filled(rect, 0.0, fill);
    let w = if hot { 2.0 } else { 1.0 };
    painter.rect_stroke(
        rect,
        0.0,
        Stroke::new(w, Color32::BLACK),
        egui::StrokeKind::Middle,
    );
}

/// Чернетка, ручки й вузли поверх полотна (лише з активним пером).
pub fn overlay(s: &Shell, painter: &egui::Painter, r: Rect, zoom: f32, pointer: Option<Pos2>) {
    let scr = |p: [f32; 2]| to_screen(p, r, zoom);
    let cur = pointer.map(|p| to_doc(p, r, zoom));
    if let Some(d) = &s.pen {
        let line: Vec<Pos2> = pen_polyline(&d.nodes, s.pen_round / 100.0, false)
            .into_iter()
            .map(scr)
            .collect();
        painter.add(egui::Shape::line(
            line.clone(),
            Stroke::new(3.0, Color32::BLACK),
        ));
        painter.add(egui::Shape::line(line, Stroke::new(1.5, theme::ACCENT)));
        // Гумова лінія до курсора.
        if let (Some(last), Some(c), None) = (d.nodes.last(), cur, s.pen_drag) {
            painter.line_segment([scr(last.p), scr(c)], Stroke::new(1.0, theme::TEXT_DIM));
        }
        // Ручки останнього вузла.
        if let Some(n) = d.nodes.last().filter(|n| !n.is_corner()) {
            for h in [n.h_in, n.h_out] {
                let e = scr([n.p[0] + h[0], n.p[1] + h[1]]);
                painter.line_segment([scr(n.p), e], Stroke::new(1.0, Color32::WHITE));
                painter.circle_filled(e, 3.5, theme::ACCENT);
                painter.circle_stroke(e, 3.5, Stroke::new(1.0, Color32::BLACK));
            }
        }
        let hot_first = closable(d) && cur.is_some_and(|c| near(c, d.nodes[0].p, zoom));
        for (i, n) in d.nodes.iter().enumerate() {
            node_box(painter, scr(n.p), i == 0, i == 0 && hot_first);
        }
        if hot_first && let Some(p) = pointer {
            // Значок замкнення біля курсора.
            painter.circle_stroke(p + vec2(10.0, 10.0), 4.0, Stroke::new(1.5, theme::ACCENT));
        }
    } else if let Some(nodes) = sel_nodes(s) {
        for n in &nodes {
            let hot = cur.is_some_and(|c| near(c, n.p, zoom));
            node_box(painter, scr(n.p), false, hot);
        }
    }
}
