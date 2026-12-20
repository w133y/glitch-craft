//! Effects taken apart into objects: with the Move tool a particle (or a cell of a layout) of
//! the selected layer is picked on the canvas and dragged (Delete hides it); a cell is also
//! resized by its handles. The Inspector edits its size, speed or fill and visibility. The
//! effect keeps animating every object, edited ones included.
use super::icons;
use crate::i18n::I18n;
use crate::state::DocTab;
use crate::{Shell, theme};
use eframe::egui::{self, Color32, Pos2, Rect, Stroke, pos2};
use gc_algos::ObjHit;
use gc_core::{EffectInstance, LayerId, LayerKind, ObjEdit};
use std::sync::Arc;

/// Particles are looked up on a copy at most this large (positions scale with the picture).
const PICK_SIDE: u32 = 1024;

/// What the picked-particle list was made for: tab, layer, edit generation, frame.
pub type HitsKey = (u64, LayerId, u64, u32);

/// An object being dragged or resized.
#[derive(Clone, Copy, Debug)]
pub struct ObjDrag {
    pub layer: LayerId,
    pub i: u32,
    /// The press point and the object's centre and half size then, in document px.
    from: [f32; 2],
    centre: [f32; 2],
    half: [f32; 2],
    /// Its edit at the press.
    start: ObjEdit,
    /// The sides a resize handle moves (−1, 0 or 1 on each axis); (0, 0) — the whole object.
    grip: (i8, i8),
}

impl ObjDrag {
    /// The object's centre and half size with the pointer at `q`.
    fn at(&self, q: [f32; 2]) -> ([f32; 2], [f32; 2]) {
        let m = [q[0] - self.from[0], q[1] - self.from[1]];
        if self.grip == (0, 0) {
            return ([self.centre[0] + m[0], self.centre[1] + m[1]], self.half);
        }
        let a = [self.grip.0 as f32, self.grip.1 as f32];
        let mut c = self.centre;
        let mut h = self.half;
        for k in 0..2 {
            if a[k] != 0.0 {
                // The opposite side stays where it was.
                h[k] = (self.half[k] + a[k] * m[k] * 0.5).max(1.0);
                c[k] += a[k] * (h[k] - self.half[k]);
            }
        }
        (c, h)
    }
}

/// The selected layer, if it is a particle layer taken apart into objects (and not locked).
pub fn active(t: &DocTab) -> Option<LayerId> {
    let id = t.selected?;
    let l = t.doc.find(id)?;
    match &l.kind {
        LayerKind::Effect(e) if e.objects.on && gc_algos::has_objects(&e.algo_id) => {
            (!t.is_locked(id)).then_some(id)
        }
        _ => None,
    }
}

/// The layer's effect as shown in the current frame (its phase).
fn frame_effect(t: &DocTab, id: LayerId) -> Option<EffectInstance> {
    let mut layers = vec![t.doc.find(id)?.clone()];
    if t.is_animated() {
        gc_algos::anim::apply_frame(&mut layers, t.doc.anim, t.anim.frame);
    }
    match layers.pop()?.kind {
        LayerKind::Effect(e) => Some(*e),
        _ => None,
    }
}

/// Where the layer's particles are drawn in the frame shown now, in document px.
pub fn layer_hits(t: &DocTab, id: LayerId) -> Vec<ObjHit> {
    let Some(e) = frame_effect(t, id) else {
        return Vec::new();
    };
    let src = &t.doc.source;
    // A layout is cut by the picture's detail: it is looked up at full size, where it is drawn.
    let full = gc_algos::object_caps(&e.algo_id).is_some_and(|c| c.full_size);
    let f = if full {
        1.0
    } else {
        (PICK_SIDE as f32 / src.width().max(src.height()) as f32).min(1.0)
    };
    let small;
    let photo = if f < 1.0 {
        let (w, h) = (
            ((src.width() as f32 * f).round() as u32).max(1),
            ((src.height() as f32 * f).round() as u32).max(1),
        );
        small = image::imageops::thumbnail(&**src, w, h);
        &small
    } else {
        &**src
    };
    // The particles are placed over the layer's input — what the layers below make of the
    // photo (glints sit on its highlights), not over the photo itself.
    let below: Vec<gc_core::Layer> = t
        .doc
        .upto_layers(id)
        .map(|mut ls| {
            ls.pop();
            ls
        })
        .unwrap_or_default();
    let input;
    let img = if below.iter().any(|l| l.visible) {
        let mut doc = t.doc.clone();
        doc.layers = below;
        if t.is_animated() {
            gc_algos::anim::apply_frame(&mut doc.layers, doc.anim, t.anim.frame);
        }
        let doc = crate::preview::scale_document_by(&doc, f as f64, Some(photo));
        // A renderer kept between lookups: layers below that did not change come from its cache.
        thread_local! {
            static PICK: std::cell::RefCell<gc_algos::Renderer> =
                std::cell::RefCell::new(gc_algos::Renderer::new(256 << 20));
        }
        input = PICK.with(|r| r.borrow_mut().render(&doc).image);
        &*input
    } else {
        photo
    };
    let k = src.width() as f32 / img.width() as f32;
    // Pixel sizes of the effect follow the reduced copy.
    gc_algos::particle_objects_at(&e, img, 1.0 / k)
        .into_iter()
        .map(|h| ObjHit {
            x: h.x * k,
            y: h.y * k,
            r: h.r * k,
            hw: h.hw * k,
            hh: h.hh * k,
            ..h
        })
        .collect()
}

/// [`layer_hits`], cached; while dragging the list made at the press is kept.
fn hits(s: &mut Shell, id: LayerId) -> Arc<Vec<ObjHit>> {
    let Some(t) = s.tab() else {
        return Arc::default();
    };
    let key = (t.uid, id, t.edits(), t.anim.frame);
    if let Some((k, h)) = &s.obj_hits
        && (*k == key || s.obj_drag.is_some())
    {
        return h.clone();
    }
    let list = Arc::new(layer_hits(t, id));
    s.obj_hits = Some((key, list.clone()));
    list
}

/// The object under a document point: the topmost edited piece whose frame holds it, else
/// the piece whose frame holds it nearest its middle (frames of neighbouring tiles overlap),
/// else the nearest particle whose circle (at least a few screen pixels) holds it.
fn pick(hits: &[ObjHit], q: [f32; 2], zoom: f32) -> Option<ObjHit> {
    let slack = 6.0 / zoom;
    // How far inside the frame: 0 in the middle, 1 on the edge.
    let depth = |h: &ObjHit| {
        ((q[0] - h.x).abs() / (h.hw + slack * 0.25)).max((q[1] - h.y).abs() / (h.hh + slack * 0.25))
    };
    let framed = || hits.iter().filter(|h| h.is_rect() && depth(h) <= 1.0);
    if let Some(h) = framed().rfind(|h| h.top) {
        return Some(*h);
    }
    if let Some(h) = framed().min_by(|a, b| depth(a).total_cmp(&depth(b))) {
        return Some(*h);
    }
    hits.iter()
        .filter(|h| !h.is_rect())
        .filter_map(|h| {
            let d = (h.x - q[0]).hypot(h.y - q[1]);
            (d <= h.r.max(slack) + slack * 0.5).then_some((d, *h))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, h)| h)
}

/// The resize handle of cell `h` under a document point: the sides it moves.
fn grip_at(h: &ObjHit, q: [f32; 2], zoom: f32) -> Option<(i8, i8)> {
    if !h.is_rect() {
        return None;
    }
    let tol = 6.0 / zoom;
    GRIPS.into_iter().find(|&(ax, ay)| {
        let p = [h.x + ax as f32 * h.hw, h.y + ay as f32 * h.hh];
        (q[0] - p[0]).abs() <= tol && (q[1] - p[1]).abs() <= tol
    })
}

/// A cell's eight handles: corners first (they win where they meet the sides).
const GRIPS: [(i8, i8); 8] = [
    (-1, -1),
    (1, -1),
    (-1, 1),
    (1, 1),
    (0, -1),
    (0, 1),
    (-1, 0),
    (1, 0),
];

fn grip_cursor(g: (i8, i8)) -> egui::CursorIcon {
    match g {
        (0, _) => egui::CursorIcon::ResizeVertical,
        (_, 0) => egui::CursorIcon::ResizeHorizontal,
        (ax, ay) if ax == ay => egui::CursorIcon::ResizeNwSe,
        _ => egui::CursorIcon::ResizeNeSw,
    }
}

/// A particle of the selected layer is picked with the Move tool.
pub fn active_pick(s: &Shell) -> bool {
    s.tool == crate::Tool::Move
        && s.obj_pick
            .is_some_and(|(l, _)| s.tab().and_then(active) == Some(l))
}

/// Delete / Backspace with a particle picked: it hides (instead of deleting the layer).
pub fn hide_picked(s: &mut Shell) -> bool {
    let Some((layer, i)) = s.obj_pick else {
        return false;
    };
    if !active_pick(s) {
        return false;
    }
    s.with_tab(|t| {
        edit(t, layer, i, "Hide object", |e| e.hidden = true);
        t.commit_edit();
    });
    s.obj_pick = None;
    true
}

/// Change particle `i` of layer `id` (one history step per series).
pub fn edit(
    t: &mut DocTab,
    id: LayerId,
    i: u32,
    label: &'static str,
    f: impl FnOnce(&mut ObjEdit),
) {
    t.begin_edit_as(id, label);
    if let Some(LayerKind::Effect(e)) = t.doc.find_mut(id).map(|l| &mut l.kind) {
        let ed = e.objects.edits.entry(i).or_default();
        f(ed);
        if ed.is_default() {
            e.objects.edits.remove(&i);
        }
    }
}

fn to_doc(p: Pos2, r: Rect, zoom: f32) -> [f32; 2] {
    [(p.x - r.min.x) / zoom, (p.y - r.min.y) / zoom]
}

fn to_screen(p: [f32; 2], r: Rect, zoom: f32) -> Pos2 {
    pos2(r.min.x + p[0] * zoom, r.min.y + p[1] * zoom)
}

/// The Move tool over a particle layer taken apart: pick, drag, hide. `true` — the mouse is ours.
pub fn canvas(
    ui: &egui::Ui,
    s: &mut Shell,
    resp: &egui::Response,
    r: Rect,
    zoom: f32,
    pointer: Option<Pos2>,
) -> bool {
    let Some(id) = s.tab().and_then(active) else {
        return false;
    };
    // While playing, particles are looked up only when pressed (they move every frame).
    let playing = s.tab().is_some_and(|t| t.anim.playing());
    let press_now = resp.drag_started_by(egui::PointerButton::Primary) || resp.clicked();
    if playing && !press_now && s.obj_drag.is_none() {
        return true;
    }
    let list = hits(s, id);
    let (w, h) = s
        .tab()
        .map_or((1.0, 1.0), |t| (t.doc.width as f32, t.doc.height as f32));
    let press = |ui: &egui::Ui| {
        ui.input(|i| i.pointer.press_origin())
            .or(resp.interact_pointer_pos())
            .map(|p| to_doc(p, r, zoom))
    };
    let picked_hit = s
        .obj_pick
        .filter(|p| p.0 == id)
        .and_then(|p| list.iter().find(|h| h.i == p.1).copied());
    if (resp.drag_started_by(egui::PointerButton::Primary) || resp.clicked())
        && let Some(q) = press(ui)
    {
        // The picked cell's handles first: they stick out over its neighbours.
        let grip = picked_hit.and_then(|h| Some((h, grip_at(&h, q, zoom)?)));
        match grip.or_else(|| pick(&list, q, zoom).map(|h| (h, (0, 0)))) {
            Some((hit, grip)) => {
                s.obj_pick = Some((id, hit.i));
                let start = s
                    .tab()
                    .and_then(|t| t.doc.find(id))
                    .and_then(|l| match &l.kind {
                        LayerKind::Effect(e) => e.objects.edits.get(&hit.i).copied(),
                        _ => None,
                    })
                    .unwrap_or_default();
                if resp.drag_started_by(egui::PointerButton::Primary) {
                    s.obj_drag = Some(ObjDrag {
                        layer: id,
                        i: hit.i,
                        from: q,
                        centre: [hit.x, hit.y],
                        half: [hit.hw, hit.hh],
                        start,
                        grip,
                    });
                }
            }
            None => s.obj_pick = None,
        }
    }
    let mut guides = Vec::new();
    let mut drag_q = None;
    if let (Some(d), Some(p)) = (s.obj_drag, pointer)
        && resp.dragged()
    {
        let mut q = to_doc(p, r, zoom);
        // Smart guides: the particle centre (a cell's edges) sticks to the canvas lines and
        // the other objects.
        if d.grip == (0, 0) && super::snap::active(ui, s) {
            let mut tg = super::snap::Targets::canvas(w, h);
            for o in list.iter().filter(|o| o.i != d.i) {
                if o.is_rect() {
                    tg.add_box([o.x - o.hw, o.y - o.hh], [o.x + o.hw, o.y + o.hh]);
                } else {
                    tg.add_point([o.x, o.y]);
                }
            }
            let (c, hs) = d.at(q);
            let sn = super::snap::snap_box(
                [c[0] - hs[0], c[1] - hs[1]],
                [c[0] + hs[0], c[1] + hs[1]],
                &tg,
                super::snap::tolerance(zoom),
            );
            q = [q[0] + sn.dx, q[1] + sn.dy];
            guides = sn.lines;
        }
        drag_q = Some(q);
        // A scaled effect layer draws its particles larger: the same move is smaller inside it.
        let k = s
            .tab()
            .and_then(|t| match &t.doc.find(d.layer)?.kind {
                LayerKind::Effect(e) => Some(e.place.scale.max(0.05)),
                _ => None,
            })
            .unwrap_or(1.0);
        let (c, hs) = d.at(q);
        let ed = ObjEdit {
            dx: d.start.dx + (c[0] - d.centre[0]) / w / k,
            dy: d.start.dy + (c[1] - d.centre[1]) / h / k,
            sx: if d.half[0] > 0.0 {
                d.start.sx * hs[0] / d.half[0]
            } else {
                d.start.sx
            },
            sy: if d.half[1] > 0.0 {
                d.start.sy * hs[1] / d.half[1]
            } else {
                d.start.sy
            },
            ..d.start
        };
        let label = if d.grip == (0, 0) {
            "Move object"
        } else {
            "Resize object"
        };
        s.with_tab(|t| edit(t, d.layer, d.i, label, |e| *e = ed));
    }
    if resp.drag_stopped() && s.obj_drag.take().is_some() {
        s.with_tab(DocTab::commit_edit);
        s.obj_hits = None;
    }
    // The particle under the pointer and the picked one get rings (not while playing: the
    // particles move on).
    if playing {
        return true;
    }
    let painter = ui.painter_at(resp.rect);
    super::snap::draw(&painter, &guides, r, zoom);
    let picked = s.obj_pick.filter(|p| p.0 == id).map(|p| p.1);
    let q_hover = pointer.map(|p| to_doc(p, r, zoom));
    let hover = q_hover.and_then(|q| pick(&list, q, zoom));
    let hover_grip = match (picked_hit, q_hover) {
        (Some(h), Some(q)) => grip_at(&h, q, zoom),
        _ => None,
    };
    for hit in list.iter() {
        let is_picked = Some(hit.i) == picked;
        if !is_picked && hover.is_none_or(|h| h.i != hit.i) {
            continue;
        }
        let (mut c, mut hs) = ([hit.x, hit.y], [hit.hw, hit.hh]);
        if let (Some(d), Some(q)) = (s.obj_drag, drag_q)
            && d.i == hit.i
        {
            (c, hs) = d.at(q);
        }
        let (col, width) = if is_picked {
            (theme::ACCENT, 2.0)
        } else {
            (Color32::from_white_alpha(180), 1.0)
        };
        if hit.is_rect() {
            let rect = Rect::from_min_max(
                to_screen([c[0] - hs[0], c[1] - hs[1]], r, zoom),
                to_screen([c[0] + hs[0], c[1] + hs[1]], r, zoom),
            );
            painter.rect_stroke(
                rect.expand(1.5),
                0.0,
                Stroke::new(1.0, Color32::BLACK),
                egui::StrokeKind::Middle,
            );
            painter.rect_stroke(rect, 0.0, Stroke::new(width, col), egui::StrokeKind::Middle);
            if is_picked {
                for (ax, ay) in GRIPS {
                    let p = to_screen(
                        [c[0] + ax as f32 * hs[0], c[1] + ay as f32 * hs[1]],
                        r,
                        zoom,
                    );
                    let g = Rect::from_center_size(p, egui::vec2(7.0, 7.0));
                    painter.rect_filled(g, 0.0, Color32::WHITE);
                    painter.rect_stroke(
                        g,
                        0.0,
                        Stroke::new(1.0, theme::ACCENT),
                        egui::StrokeKind::Middle,
                    );
                }
            }
        } else {
            let at = to_screen(c, r, zoom);
            let rad = (hit.r * zoom).max(5.0);
            painter.circle_stroke(at, rad + 4.5, Stroke::new(1.0, Color32::BLACK));
            painter.circle_stroke(at, rad + 3.0, Stroke::new(width, col));
        }
    }
    match (
        s.obj_drag.map(|d| d.grip).filter(|g| *g != (0, 0)),
        hover_grip,
    ) {
        (Some(g), _) | (None, Some(g)) => ui.ctx().set_cursor_icon(grip_cursor(g)),
        _ if hover.is_some() => ui.ctx().set_cursor_icon(egui::CursorIcon::Grab),
        _ => {}
    }
    true
}

/// A cell's own rows: width, height, fill and colour.
fn piece_rows(
    ui: &mut egui::Ui,
    t: &I18n,
    e: &EffectInstance,
    caps: gc_algos::ObjCaps,
    ed: &mut ObjEdit,
) {
    if caps.stretch {
        for (label, v) in [("obj-width", &mut ed.sx), ("obj-height", &mut ed.sy)] {
            let mut pct = (*v * 100.0).round();
            let old = pct;
            super::widgets::slider_d(ui, &t.tr(label), &mut pct, 5.0..=400.0, 1.0, 100.0);
            if pct != old {
                *v = pct / 100.0;
            }
        }
    } else {
        let mut pct = (ed.scale * 100.0).round();
        let old = pct;
        super::widgets::slider_d(ui, &t.tr("obj-size"), &mut pct, 10.0..=400.0, 1.0, 100.0);
        if pct != old {
            ed.scale = pct / 100.0;
        }
    }
    if caps.speed {
        ui.label(t.tr("obj-speed"));
        ui.horizontal(|ui| {
            for (v, key) in [
                (0, "obj-still"),
                (1, "obj-x1"),
                (2, "obj-x2"),
                (3, "obj-x3"),
            ] {
                if ui.selectable_label(ed.speed == v, t.tr(key)).clicked() && ed.speed != v {
                    if v == 0 {
                        // It stops where it is now.
                        ed.hold = ed.phase(e.phase);
                    }
                    ed.speed = v;
                }
            }
        });
        ui.end_row();
    }
    let fills = caps.fills;
    if !fills.is_empty() {
        fill_row(ui, t, fills, ed);
    }
    if caps.color {
        color_row(ui, t, e, ed);
    }
}

fn fill_row(ui: &mut egui::Ui, t: &I18n, fills: &[&str], ed: &mut ObjEdit) {
    ui.label(t.tr("obj-fill"));
    let name = |f: Option<u8>| match f.and_then(|n| fills.get(n as usize)) {
        Some(f) => t.tr(&format!("obj-fill-{f}")),
        None => t.tr("obj-fill-auto"),
    };
    egui::ComboBox::from_id_salt("obj-fill")
        .selected_text(name(ed.fill))
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut ed.fill, None, name(None));
            for n in 0..fills.len() as u8 {
                ui.selectable_value(&mut ed.fill, Some(n), name(Some(n)));
            }
        });
    ui.end_row();
}

fn color_row(ui: &mut egui::Ui, t: &I18n, e: &EffectInstance, ed: &mut ObjEdit) {
    ui.label(t.tr("obj-color"));
    ui.horizontal(|ui| match ed.color {
        Some(mut c) => {
            if super::color_picker::edit_srgb(ui, &mut c).changed() {
                ed.color = Some(c);
            }
            if ui
                .small_button(t.tr("obj-fill-auto"))
                .on_hover_text(t.tr("obj-color-auto-tip"))
                .clicked()
            {
                ed.color = None;
            }
        }
        None => {
            if ui.button(t.tr("obj-color-own")).clicked() {
                // Starts from the palette's most colourful colour.
                let c = e
                    .palette
                    .colors
                    .iter()
                    .map(|c| [c.0, c.1, c.2])
                    .max_by_key(|c| c.iter().max().unwrap() - c.iter().min().unwrap())
                    .filter(|c| c.iter().max().unwrap() - c.iter().min().unwrap() > 40)
                    .unwrap_or([214, 72, 64]);
                ed.color = Some(c);
            }
        }
    });
    ui.end_row();
}

/// What the Objects section asked for besides edits of the layer.
#[derive(Default)]
pub struct Requests {
    pub unpick: bool,
    /// Pick this particle (it was just shown again).
    pub pick: Option<u32>,
}

/// The Inspector's "Objects" section for a particle layer: take apart, the picked particle's
/// settings, and resets.
pub fn section(
    ui: &mut egui::Ui,
    t: &I18n,
    id: LayerId,
    e: &mut EffectInstance,
    picked: Option<u32>,
    req: &mut Requests,
) {
    let Some(caps) = gc_algos::object_caps(&e.algo_id) else {
        return;
    };
    // The texts that differ for pieces and shapes (particles have their own).
    let key = |k: &'static str| -> String {
        if caps.speed {
            k.to_owned()
        } else {
            format!("{k}-cells")
        }
    };
    super::widgets::section(
        ui,
        ("insp-objects", id),
        &t.tr("obj-section"),
        true,
        Some(&t.tr(&key("obj-info"))),
        None,
        |ui| {
            if !e.objects.on {
                ui.label(egui::RichText::new(t.tr(&key("obj-hint-off"))).color(theme::TEXT_DIM));
                if ui.button(t.tr("obj-take-apart")).clicked() {
                    e.objects.on = true;
                }
                return;
            }
            ui.label(egui::RichText::new(t.tr(&key("obj-hint-on"))).color(theme::TEXT_DIM));
            ui.add_space(4.0);
            match picked {
                Some(i) => {
                    ui.label(
                        // Pieces are numbered by where they lie: no number worth showing.
                        egui::RichText::new(if caps.speed {
                            t.tr_args("obj-title", &[("n", (i + 1).into())])
                        } else {
                            t.tr("obj-title-piece")
                        })
                        .strong(),
                    );
                    let mut ed = e.objects.edits.get(&i).copied().unwrap_or_default();
                    let before = ed;
                    super::widgets::grid(ui, ("obj-grid", id), |ui| {
                        ui.label(t.tr("obj-offset"));
                        ui.horizontal(|ui| {
                            let mut x = ed.dx * 100.0;
                            let mut y = ed.dy * 100.0;
                            ui.add(
                                egui::DragValue::new(&mut x)
                                    .speed(0.2)
                                    .prefix("X ")
                                    .suffix(" %"),
                            );
                            ui.add(
                                egui::DragValue::new(&mut y)
                                    .speed(0.2)
                                    .prefix("Y ")
                                    .suffix(" %"),
                            );
                            if x != ed.dx * 100.0 || y != ed.dy * 100.0 {
                                (ed.dx, ed.dy) = (x / 100.0, y / 100.0);
                            }
                        });
                        ui.end_row();
                        piece_rows(ui, t, e, caps, &mut ed);
                    });
                    ui.checkbox(&mut ed.hidden, t.tr("obj-hidden"));
                    if ui.button(t.tr("obj-reset")).clicked() {
                        ed = ObjEdit::default();
                    }
                    if ed != before {
                        if ed.is_default() {
                            e.objects.edits.remove(&i);
                        } else {
                            e.objects.edits.insert(i, ed);
                        }
                        if ed.hidden {
                            req.unpick = true;
                        }
                    }
                }
                None => {
                    ui.label(t.tr("obj-none"));
                }
            }
            ui.add_space(4.0);
            let n = e.objects.edits.len();
            let hidden = e.objects.edits.values().filter(|e| e.hidden).count();
            ui.label(
                egui::RichText::new(
                    t.tr_args("obj-count", &[("n", n.into()), ("hidden", hidden.into())]),
                )
                .color(theme::TEXT_DIM),
            );
            if hidden > 0 {
                // Each hidden particle can come back on its own.
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new(t.tr("obj-hidden-list")).color(theme::TEXT_DIM));
                    let ids: Vec<u32> = e
                        .objects
                        .edits
                        .iter()
                        .filter(|(_, ed)| ed.hidden)
                        .map(|(&i, _)| i)
                        .take(60)
                        .collect();
                    for (k, i) in ids.into_iter().enumerate() {
                        let n = if caps.speed { i } else { k as u32 + 1 };
                        let title = t.tr_args("obj-title", &[("n", n.into())]);
                        if ui
                            .small_button(format!("{} {n}", icons::EYE))
                            .on_hover_text(t.tr_args("obj-unhide", &[("name", title.into())]))
                            .clicked()
                            && let Some(ed) = e.objects.edits.get_mut(&i)
                        {
                            ed.hidden = false;
                            if ed.is_default() {
                                e.objects.edits.remove(&i);
                            }
                            req.pick = Some(i);
                        }
                    }
                });
            }
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(hidden > 0, egui::Button::new(t.tr("obj-show-hidden")))
                    .clicked()
                {
                    for ed in e.objects.edits.values_mut() {
                        ed.hidden = false;
                    }
                    e.objects.edits.retain(|_, ed| !ed.is_default());
                }
                if ui
                    .add_enabled(n > 0, egui::Button::new(t.tr("obj-reset-all")))
                    .clicked()
                {
                    e.objects.edits.clear();
                    req.unpick = true;
                }
                if ui
                    .button(t.tr("obj-assemble"))
                    .on_hover_text(t.tr("obj-assemble-tip"))
                    .clicked()
                {
                    e.objects.on = false;
                    req.unpick = true;
                }
            });
        },
    );
}
