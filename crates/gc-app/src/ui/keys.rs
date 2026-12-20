//! Keyframes in the inspector: the key button next to a parameter and the curve editor of
//! a track (time across, value up): drag keys and Bézier handles, double-click to add a key,
//! right-click a key to delete it, click the empty graph to move the playhead.
use crate::i18n::I18n;
use crate::theme;
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, pos2, vec2};
use gc_core::{Ease, Key, Track};

/// The current frame for keyframing and a request to move the playhead.
pub struct KeyCtx {
    /// The phase of the shown frame (0…1).
    pub phase: f32,
    /// Frames in the loop (keys snap to frames).
    pub frames: u32,
    /// Move the playhead to this phase.
    pub seek: Option<f32>,
}

impl KeyCtx {
    /// Half a frame: keys closer than this are "at" the frame.
    pub fn eps(&self) -> f32 {
        0.5 / self.frames.max(1) as f32
    }

    /// `t` on the nearest frame.
    pub fn snap(&self, t: f32) -> f32 {
        let n = self.frames.max(1) as f32;
        ((t * n).round() / n).clamp(0.0, 1.0)
    }
}

/// What the key button shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyState {
    /// No keys: the parameter is not animated by keys.
    None,
    /// Keys exist, none on this frame.
    Track,
    /// A key on this frame.
    OnKey,
}

pub fn diamond(painter: &egui::Painter, c: Pos2, r: f32, fill: Option<Color32>, stroke: Stroke) {
    let pts = vec![
        pos2(c.x, c.y - r),
        pos2(c.x + r, c.y),
        pos2(c.x, c.y + r),
        pos2(c.x - r, c.y),
    ];
    painter.add(egui::Shape::convex_polygon(
        pts,
        fill.unwrap_or(Color32::TRANSPARENT),
        stroke,
    ));
}

/// The key button next to a parameter: adds a key on this frame, or removes the one there.
pub fn key_button(ui: &mut egui::Ui, state: KeyState, tip: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
    let resp = resp.on_hover_text(tip);
    let hot = resp.hovered();
    let (fill, col) = match state {
        KeyState::OnKey => (Some(theme::ACCENT), theme::ACCENT),
        KeyState::Track => (None, theme::ACCENT),
        KeyState::None if hot => (None, theme::TEXT),
        KeyState::None => (None, theme::TEXT_DIM.gamma_multiply(0.6)),
    };
    diamond(
        ui.painter(),
        rect.center(),
        if hot { 5.5 } else { 4.5 },
        fill,
        Stroke::new(1.2, col),
    );
    resp
}

/// The state of the key button for a track at this frame.
pub fn state(tr: Option<&Track>, kc: &KeyCtx) -> KeyState {
    match tr.filter(|t| !t.keys.is_empty()) {
        None => KeyState::None,
        Some(t) if t.key_at(kc.phase, kc.eps()).is_some() => KeyState::OnKey,
        Some(_) => KeyState::Track,
    }
}

/// The key button pressed: no track — one starts with a key holding `v`; a key on this
/// frame — it is removed (with the last key the track goes); otherwise — a key is added.
/// The keyframes of the selected layer (an effect's motion keys and a layer's own), as
/// frames (0…`frames`; a key at the very end is frame `frames`), sorted, without repeats.
pub fn key_frames(t: &crate::state::DocTab) -> Vec<u32> {
    let frames = t.doc.anim.frames();
    let Some(l) = t.selected.and_then(|id| t.doc.find(id)) else {
        return Vec::new();
    };
    layer_key_frames(l, frames)
}

/// The keyframes of layer `l` as frames (see [`key_frames`]).
pub fn layer_key_frames(l: &gc_core::Layer, frames: u32) -> Vec<u32> {
    let fx: &[Track] = match &l.kind {
        gc_core::LayerKind::Effect(e) => &e.motion.tracks,
        _ => &[],
    };
    let mut keys: Vec<u32> = fx
        .iter()
        .chain(&l.tracks)
        .flat_map(|tr| tr.keys.iter())
        .map(|k| ((k.t * frames as f32).round() as u32).min(frames))
        .collect();
    keys.sort_unstable();
    keys.dedup();
    keys
}

/// A layer's opacity keys: in an effect's motion, otherwise the layer's own.
pub fn opacity_track(l: &gc_core::Layer) -> Option<&Track> {
    let tracks = match &l.kind {
        gc_core::LayerKind::Effect(e) => &e.motion.tracks,
        _ => &l.tracks,
    };
    tracks
        .iter()
        .find(|tr| tr.target == "opacity" && !tr.keys.is_empty())
}

/// Set the opacity key on the frame of `kc` (when the opacity is keyed).
pub fn set_opacity_key(l: &mut gc_core::Layer, v: f64, kc: &KeyCtx) -> bool {
    let tracks = match &mut l.kind {
        gc_core::LayerKind::Effect(e) => &mut e.motion.tracks,
        _ => &mut l.tracks,
    };
    match tracks
        .iter_mut()
        .find(|tr| tr.target == "opacity" && !tr.keys.is_empty())
    {
        Some(tr) => {
            tr.set_value(kc.snap(kc.phase), v.clamp(0.0, 1.0), kc.eps());
            true
        }
        None => false,
    }
}

/// The next (or the previous) key frame from `frame`, around the loop.
pub fn jump(keys: &[u32], frame: u32, frames: u32, forward: bool) -> Option<u32> {
    let mut ks: Vec<u32> = keys.iter().map(|k| k % frames.max(1)).collect();
    ks.sort_unstable();
    ks.dedup();
    if forward {
        ks.iter().find(|&&k| k > frame).or(ks.first()).copied()
    } else {
        ks.iter().rev().find(|&&k| k < frame).or(ks.last()).copied()
    }
}

pub fn toggle_key(tracks: &mut Vec<Track>, target: &str, v: f64, kc: &KeyCtx) {
    let eps = kc.eps();
    let at = kc.snap(kc.phase);
    match tracks.iter().position(|t| t.target == target) {
        None => tracks.push(Track::new(target, vec![Key::new(at, v)])),
        Some(i) => match tracks[i].key_at(kc.phase, eps) {
            Some(k) => {
                tracks[i].keys.remove(k);
                if tracks[i].keys.is_empty() {
                    tracks.remove(i);
                }
            }
            None => {
                tracks[i].set_key(at, v, eps);
            }
        },
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Grab {
    Key(usize),
    Out(usize),
    In(usize),
    Scrub,
}

#[derive(Clone, Copy, Debug, Default)]
struct GraphState {
    selected: Option<usize>,
    grab: Option<Grab>,
    /// The value range frozen while dragging (the view does not jump).
    range: Option<(f64, f64)>,
}

/// The value range shown: the keys, the curve and the handles, with a margin.
fn value_range(tr: &Track) -> (f64, f64) {
    let mut lo = f64::MAX;
    let mut hi = f64::MIN;
    let mut add = |v: f64| {
        lo = lo.min(v);
        hi = hi.max(v);
    };
    for k in &tr.keys {
        add(k.v);
    }
    for i in 0..=100 {
        if let Some(v) = tr.value(i as f32 / 100.0) {
            add(v);
        }
    }
    for i in 0..tr.keys.len().saturating_sub(1) {
        let (a, b) = tr.handles(i);
        add(a[1]);
        add(b[1]);
    }
    if lo > hi {
        return (0.0, 1.0);
    }
    if (hi - lo).abs() < 1e-9 {
        return (lo - 1.0, hi + 1.0);
    }
    let pad = (hi - lo) * 0.12;
    (lo - pad, hi + pad)
}

/// Labels of the curve editor buttons.
struct Labels {
    add: String,
    linear: String,
    ease_in: String,
    ease_out: String,
    smooth: String,
    hold: String,
    delete: String,
    frame: String,
    value: String,
}

impl Labels {
    fn new(t: &I18n) -> Self {
        Self {
            add: t.tr("kf-add"),
            linear: t.tr("kf-linear"),
            ease_in: t.tr("kf-ease-in"),
            ease_out: t.tr("kf-ease-out"),
            smooth: t.tr("kf-smooth"),
            hold: t.tr("kf-hold"),
            delete: t.tr("kf-delete"),
            frame: t.tr("kf-frame"),
            value: t.tr("kf-value"),
        }
    }
}

/// The curve editor of a track. Returns whether the track changed.
pub fn graph(ui: &mut egui::Ui, t: &I18n, id: egui::Id, tr: &mut Track, kc: &mut KeyCtx) -> bool {
    let before = tr.clone();
    let mut st: GraphState = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    if st.selected.is_some_and(|i| i >= tr.keys.len()) {
        st.selected = None;
    }
    // The keys may have changed under a drag (undo): let go of a key that is gone.
    let n = tr.keys.len();
    let gone = match st.grab {
        Some(Grab::Key(i)) => i >= n,
        Some(Grab::Out(i)) => i + 1 >= n,
        Some(Grab::In(i)) => i == 0 || i >= n,
        _ => false,
    };
    if gone {
        st.grab = None;
    }
    let width = ui.available_width().max(120.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 120.0), Sense::click_and_drag());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, t.tr("kf-graph")));
    let resp = resp.on_hover_text(t.tr("kf-graph-tip"));
    let plot = rect.shrink2(vec2(8.0, 10.0));
    let (lo, hi) = st.range.unwrap_or_else(|| value_range(tr));
    let sx = |tt: f64| plot.left() + tt as f32 * plot.width();
    let sy = |v: f64| plot.bottom() - ((v - lo) / (hi - lo)) as f32 * plot.height();
    let tx = |x: f32| ((x - plot.left()) / plot.width()).clamp(0.0, 1.0);
    let vy = |y: f32| lo + (plot.bottom() - y) as f64 / plot.height() as f64 * (hi - lo);
    let key_pos = |k: &Key| pos2(sx(k.t as f64), sy(k.v));
    // Handles of the selected key: (outgoing, incoming) in screen space.
    let handles = |tr: &Track, i: usize| -> (Option<Pos2>, Option<Pos2>) {
        let out = (i + 1 < tr.keys.len() && !tr.keys[i].hold).then(|| {
            let (p1, _) = tr.handles(i);
            pos2(sx(p1[0]), sy(p1[1]))
        });
        let inn = (i > 0 && !tr.keys[i - 1].hold).then(|| {
            let (_, p2) = tr.handles(i - 1);
            pos2(sx(p2[0]), sy(p2[1]))
        });
        (out, inn)
    };
    let hit = |p: Pos2, st: &GraphState, tr: &Track| -> Option<Grab> {
        if let Some(i) = st.selected {
            let (out, inn) = handles(tr, i);
            if out.is_some_and(|h| h.distance(p) < 7.0) {
                return Some(Grab::Out(i));
            }
            if inn.is_some_and(|h| h.distance(p) < 7.0) {
                return Some(Grab::In(i));
            }
        }
        tr.keys
            .iter()
            .enumerate()
            .map(|(i, k)| (key_pos(k).distance(p), i))
            .filter(|(d, _)| *d < 8.0)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, i)| Grab::Key(i))
    };
    let press = ui.input(|i| i.pointer.press_origin());
    if resp.drag_started_by(egui::PointerButton::Primary)
        && let Some(p) = press
    {
        st.grab = Some(hit(p, &st, tr).unwrap_or(Grab::Scrub));
        st.range = Some((lo, hi));
        if let Some(Grab::Key(i)) = st.grab {
            st.selected = Some(i);
        }
    }
    if let (Some(g), Some(p)) = (st.grab, resp.interact_pointer_pos())
        && resp.dragged()
    {
        match g {
            Grab::Key(i) => {
                // Between the neighbours, on frames.
                let min = if i > 0 {
                    tr.keys[i - 1].t + kc.eps()
                } else {
                    0.0
                };
                let max = if i + 1 < tr.keys.len() {
                    tr.keys[i + 1].t - kc.eps()
                } else {
                    1.0
                };
                let t_new = kc.snap(tx(p.x)).clamp(min, max.max(min));
                tr.keys[i].t = t_new;
                tr.keys[i].v = vy(p.y);
                kc.seek = Some(t_new);
            }
            Grab::Out(i) => {
                let k = &tr.keys[i];
                let dt = (tr.keys[i + 1].t - k.t).max(1e-6) as f64;
                let dx = (tx(p.x) as f64 - k.t as f64).max(dt * 0.01);
                tr.keys[i].ease_out = Ease::Curve {
                    influence: (dx / dt).clamp(0.01, 1.0) as f32,
                    slope: (vy(p.y) - k.v) / dx,
                };
            }
            Grab::In(i) => {
                let k = &tr.keys[i];
                let dt = (k.t - tr.keys[i - 1].t).max(1e-6) as f64;
                let dx = (k.t as f64 - tx(p.x) as f64).max(dt * 0.01);
                tr.keys[i].ease_in = Ease::Curve {
                    influence: (dx / dt).clamp(0.01, 1.0) as f32,
                    slope: (k.v - vy(p.y)) / dx,
                };
            }
            Grab::Scrub => kc.seek = Some(kc.snap(tx(p.x))),
        }
    }
    if resp.drag_stopped() {
        st.grab = None;
        st.range = None;
    }
    if let Some(p) = resp.interact_pointer_pos() {
        if resp.double_clicked() && hit(p, &st, tr).is_none() {
            let at = kc.snap(tx(p.x));
            let v = tr.value(at).unwrap_or_else(|| vy(p.y));
            st.selected = Some(tr.set_key(at, v, kc.eps()));
        } else if resp.clicked() {
            match hit(p, &st, tr) {
                Some(Grab::Key(i)) => st.selected = Some(i),
                Some(_) => {}
                None => {
                    st.selected = None;
                    kc.seek = Some(kc.snap(tx(p.x)));
                }
            }
        } else if resp.secondary_clicked()
            && let Some(Grab::Key(i)) = hit(p, &st, tr)
        {
            tr.keys.remove(i);
            st.selected = None;
        }
    }

    // Drawing.
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 3.0, Color32::from_gray(26));
    painter.rect_stroke(
        rect,
        3.0,
        Stroke::new(1.0, theme::BORDER),
        egui::StrokeKind::Inside,
    );
    let grid = Stroke::new(1.0, Color32::from_gray(44));
    for q in 1..4 {
        let x = sx(q as f64 / 4.0);
        painter.line_segment([pos2(x, plot.top()), pos2(x, plot.bottom())], grid);
    }
    if lo < 0.0 && hi > 0.0 {
        let y = sy(0.0);
        painter.line_segment([pos2(plot.left(), y), pos2(plot.right(), y)], grid);
    }
    let small = egui::FontId::proportional(10.0);
    painter.text(
        pos2(rect.left() + 3.0, rect.top() + 1.0),
        egui::Align2::LEFT_TOP,
        fmt(hi),
        small.clone(),
        theme::TEXT_DIM,
    );
    painter.text(
        pos2(rect.left() + 3.0, rect.bottom() - 1.0),
        egui::Align2::LEFT_BOTTOM,
        fmt(lo),
        small,
        theme::TEXT_DIM,
    );
    // The playhead.
    let ph = sx(kc.phase as f64);
    painter.line_segment(
        [pos2(ph, rect.top()), pos2(ph, rect.bottom())],
        Stroke::new(1.0, theme::WARN),
    );
    // The curve.
    if !tr.keys.is_empty() {
        let n = (plot.width() as usize).clamp(60, 400);
        let pts: Vec<Pos2> = (0..=n)
            .filter_map(|i| {
                let tt = i as f32 / n as f32;
                tr.value(tt).map(|v| pos2(sx(tt as f64), sy(v)))
            })
            .collect();
        painter.add(egui::Shape::line(pts, Stroke::new(1.6, theme::ACCENT)));
    }
    if let Some(i) = st.selected {
        let k = key_pos(&tr.keys[i]);
        let (out, inn) = handles(tr, i);
        for h in [out, inn].into_iter().flatten() {
            painter.line_segment([k, h], Stroke::new(1.0, Color32::from_gray(160)));
            painter.circle_filled(h, 3.5, Color32::WHITE);
        }
    }
    for (i, k) in tr.keys.iter().enumerate() {
        let c = key_pos(k);
        let sel = st.selected == Some(i);
        let fill = if sel { Color32::WHITE } else { theme::ACCENT };
        if k.hold {
            painter.rect_filled(Rect::from_center_size(c, vec2(8.0, 8.0)), 1.0, fill);
        } else {
            diamond(
                &painter,
                c,
                5.0,
                Some(fill),
                Stroke::new(1.0, Color32::BLACK),
            );
        }
    }

    // Buttons under the graph.
    let l = Labels::new(t);
    ui.horizontal_wrapped(|ui| {
        if ui
            .button(format!("+ {}", l.add))
            .on_hover_text(t.tr("kf-add-tip"))
            .clicked()
        {
            let at = kc.snap(kc.phase);
            let v = tr.value(at).unwrap_or(0.0);
            st.selected = Some(tr.set_key(at, v, kc.eps()));
        }
        let Some(i) = st.selected else {
            ui.label(
                egui::RichText::new(t.tr("kf-pick-hint"))
                    .small()
                    .color(theme::TEXT_DIM),
            );
            return;
        };
        let presets = [
            (&l.linear, Ease::Linear, Ease::Linear, false),
            (&l.ease_in, Ease::SMOOTH, Ease::Linear, false),
            (&l.ease_out, Ease::Linear, Ease::SMOOTH, false),
            (&l.smooth, Ease::SMOOTH, Ease::SMOOTH, false),
        ];
        for (name, ein, eout, hold) in presets {
            let k = &tr.keys[i];
            let on = k.ease_in == ein && k.ease_out == eout && k.hold == hold;
            if ui
                .add(egui::Button::selectable(on, name.as_str()))
                .clicked()
            {
                let k = &mut tr.keys[i];
                k.ease_in = ein;
                k.ease_out = eout;
                k.hold = hold;
            }
        }
        let hold = tr.keys[i].hold;
        if ui
            .add(egui::Button::selectable(hold, l.hold.as_str()))
            .on_hover_text(t.tr("kf-hold-tip"))
            .clicked()
        {
            tr.keys[i].hold = !hold;
        }
        if ui.button(&l.delete).clicked() {
            tr.keys.remove(i);
            st.selected = None;
        }
    });
    if let Some(i) = st.selected.filter(|&i| i < tr.keys.len()) {
        ui.horizontal(|ui| {
            let n = kc.frames.max(1);
            let mut f = (tr.keys[i].t * n as f32).round() as u32;
            ui.label(&l.frame);
            if ui.add(egui::DragValue::new(&mut f).range(0..=n)).changed() {
                let min = if i > 0 {
                    tr.keys[i - 1].t + kc.eps()
                } else {
                    0.0
                };
                let max = if i + 1 < tr.keys.len() {
                    tr.keys[i + 1].t - kc.eps()
                } else {
                    1.0
                };
                tr.keys[i].t = (f as f32 / n as f32).clamp(min, max.max(min));
            }
            ui.label(&l.value);
            let speed = ((hi - lo) / 300.0).max(1e-4);
            ui.add(egui::DragValue::new(&mut tr.keys[i].v).speed(speed));
        });
    }
    ui.data_mut(|d| d.insert_temp(id, st));
    *tr != before
}

fn fmt(v: f64) -> String {
    if v.abs() >= 100.0 {
        format!("{v:.0}")
    } else if v.abs() >= 1.0 {
        format!("{v:.1}")
    } else {
        format!("{v:.2}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kc(phase: f32) -> KeyCtx {
        KeyCtx {
            phase,
            frames: 10,
            seek: None,
        }
    }

    #[test]
    fn a_keyed_opacity_takes_a_key_and_a_plain_one_does_not() {
        use gc_core::{Layer, LayerKind};
        let mut l = Layer::new(1, "t", LayerKind::Text(Box::default()));
        assert!(!set_opacity_key(&mut l, 0.4, &kc(0.5)));
        l.tracks = vec![Track::new("opacity", vec![Key::new(0.0, 1.0)])];
        assert!(set_opacity_key(&mut l, 1.7, &kc(0.5)));
        let tr = opacity_track(&l).unwrap();
        assert_eq!(tr.keys.len(), 2);
        assert_eq!(tr.keys[1].v, 1.0, "clamped");
        // An effect keeps its opacity keys in its motion.
        let mut e = gc_core::EffectInstance::new("atkinson");
        e.motion.tracks = vec![Track::new("opacity", vec![Key::new(0.0, 0.2)])];
        let mut fx = Layer::new(2, "fx", LayerKind::Effect(Box::new(e)));
        assert!(set_opacity_key(&mut fx, 0.6, &kc(0.0)));
        assert_eq!(opacity_track(&fx).unwrap().keys[0].v, 0.6);
        // Between two keys the curve bends: no key is added.
        l.tracks = vec![Track::new(
            "opacity",
            vec![Key::new(0.0, 1.0), Key::new(1.0, 0.0)],
        )];
        assert!(set_opacity_key(&mut l, 0.8, &kc(0.3)));
        let tr = opacity_track(&l).unwrap();
        assert_eq!(tr.keys.len(), 2);
        assert!((tr.value(0.3).unwrap() - 0.8).abs() < 1e-3);
    }

    #[test]
    fn j_and_k_jump_between_keys_around_the_loop() {
        // 96 frames; a key at the very end (96) is frame 0 of the loop.
        let keys = [0, 24, 96];
        assert_eq!(jump(&keys, 0, 96, true), Some(24));
        assert_eq!(jump(&keys, 30, 96, true), Some(0));
        assert_eq!(jump(&keys, 30, 96, false), Some(24));
        assert_eq!(jump(&keys, 0, 96, false), Some(24));
        assert_eq!(jump(&[], 5, 96, true), None);
    }

    #[test]
    fn key_button_adds_then_removes_and_drops_empty_tracks() {
        let mut tracks = Vec::new();
        toggle_key(&mut tracks, "size", 5.0, &kc(0.0));
        assert_eq!(tracks.len(), 1);
        assert_eq!(state(tracks.first(), &kc(0.0)), KeyState::OnKey);
        assert_eq!(state(tracks.first(), &kc(0.5)), KeyState::Track);
        // A key on another frame (snapped to the frame).
        toggle_key(&mut tracks, "size", 9.0, &kc(0.52));
        assert_eq!(tracks[0].keys.len(), 2);
        assert_eq!(tracks[0].keys[1].t, 0.5);
        toggle_key(&mut tracks, "size", 0.0, &kc(0.5));
        toggle_key(&mut tracks, "size", 0.0, &kc(0.0));
        assert!(tracks.is_empty());
        assert_eq!(state(None, &kc(0.0)), KeyState::None);
    }

    #[test]
    fn the_view_covers_keys_and_overshoot() {
        let mut tr = Track::new("x", vec![Key::new(0.0, 0.0), Key::new(1.0, 10.0)]);
        let (lo, hi) = value_range(&tr);
        assert!(lo < 0.0 && hi > 10.0);
        tr.keys[0].ease_out = Ease::Curve {
            influence: 0.5,
            slope: 60.0,
        };
        assert!(value_range(&tr).1 > 20.0);
        assert_eq!(value_range(&Track::default()), (0.0, 1.0));
    }
}
