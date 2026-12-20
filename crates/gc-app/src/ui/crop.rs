//! The "Crop" tool (C): a frame with handles over the image, aspect ratios, a rule-of-thirds grid,
//! straighten (levelling the horizon — the image rotates under a fixed frame).
//! The frame lives in the coordinates of the rotated canvas (of size `rotated_size`), like the result of
//! `Transform::Rotate { fit: Expand }`, so applying it is a rotation, then a crop.
//! Enter or a double click — apply, Esc — reset.
use super::icons;
use crate::Shell;
use eframe::egui::{self, Color32, Pos2, Rect, Stroke, pos2, vec2};
use gc_core::transform::{RotateFit, Transform, rotated_size};

/// Frame aspect ratio.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Ratio {
    #[default]
    Free,
    Original,
    Fixed(u16, u16),
}

pub const RATIOS: [Ratio; 9] = [
    Ratio::Free,
    Ratio::Original,
    Ratio::Fixed(1, 1),
    Ratio::Fixed(4, 5),
    Ratio::Fixed(5, 4),
    Ratio::Fixed(2, 3),
    Ratio::Fixed(3, 2),
    Ratio::Fixed(9, 16),
    Ratio::Fixed(16, 9),
];

/// Tool settings that survive the session (the frame guide is in `Shell::guides`).
#[derive(Clone, Copy, Debug, Default)]
pub struct CropPrefs {
    pub ratio: Ratio,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Grab {
    Move,
    Handle(i8, i8),
    Rotate,
}

#[derive(Clone, Copy, Debug)]
struct Drag {
    grab: Grab,
    rect: [f32; 4],
    angle: f32,
    /// The press point: in the rotated space and on screen.
    origin: [f32; 2],
    origin_screen: Pos2,
}

/// A crop session for a tab.
#[derive(Clone, Debug)]
pub struct Crop {
    pub uid: u64,
    /// The document size the frame was computed for (a different one — start over).
    pub size: (u32, u32),
    /// Clockwise straighten angle, ° (step 0.01°).
    pub angle: f32,
    /// x0, y0, x1, y1 in the rotated space.
    pub rect: [f32; 4],
    drag: Option<Drag>,
}

impl Crop {
    pub fn new(uid: u64, w: u32, h: u32) -> Self {
        Self {
            uid,
            size: (w, h),
            angle: 0.0,
            rect: [0.0, 0.0, w as f32, h as f32],
            drag: None,
        }
    }

    /// The size of the rotated space.
    fn space(&self) -> (f32, f32) {
        let (w, h) = rotated_size(self.size.0, self.size.1, self.angle);
        (w as f32, h as f32)
    }

    /// A rotated space point → document.
    fn to_doc(&self, q: [f32; 2]) -> [f32; 2] {
        let (sw, sh) = self.space();
        let (s, c) = self.angle.to_radians().sin_cos();
        let (dx, dy) = (q[0] - sw / 2.0, q[1] - sh / 2.0);
        [
            self.size.0 as f32 / 2.0 + dx * c + dy * s,
            self.size.1 as f32 / 2.0 - dx * s + dy * c,
        ]
    }

    /// Document → rotated space.
    fn doc_to_space(&self, p: [f32; 2]) -> [f32; 2] {
        let (sw, sh) = self.space();
        let (s, c) = self.angle.to_radians().sin_cos();
        let (dx, dy) = (
            p[0] - self.size.0 as f32 / 2.0,
            p[1] - self.size.1 as f32 / 2.0,
        );
        [sw / 2.0 + dx * c - dy * s, sh / 2.0 + dx * s + dy * c]
    }

    /// Whether the whole frame lies on the image (with a tolerance for rounding errors).
    fn fits(&self, rect: [f32; 4]) -> bool {
        const EPS: f32 = 0.01;
        let (w, h) = (self.size.0 as f32 + EPS, self.size.1 as f32 + EPS);
        [
            [rect[0], rect[1]],
            [rect[2], rect[1]],
            [rect[2], rect[3]],
            [rect[0], rect[3]],
        ]
        .iter()
        .all(|&q| {
            let p = self.to_doc(q);
            p[0] >= -EPS && p[1] >= -EPS && p[0] <= w && p[1] <= h
        })
    }

    /// The largest frame with aspect `aspect` and centre `c` that fits in the image,
    /// no larger than `cap` (half the diagonal at the `aspect` scale).
    fn fit_around(&self, c: [f32; 2], aspect: f32, cap: f32) -> [f32; 4] {
        let rect = |k: f32| {
            let (hw, hh) = (k * aspect / 2.0, k / 2.0);
            [c[0] - hw, c[1] - hh, c[0] + hw, c[1] + hh]
        };
        let (mut lo, mut hi) = (0.0f32, cap);
        if self.fits(rect(hi)) {
            return rect(hi);
        }
        for _ in 0..30 {
            let mid = (lo + hi) / 2.0;
            if self.fits(rect(mid)) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        rect(lo)
    }

    fn aspect_of(rect: [f32; 4]) -> f32 {
        (rect[2] - rect[0]).max(1.0) / (rect[3] - rect[1]).max(1.0)
    }

    /// Aspect ratios to choose from (`None` — free).
    fn aspect(&self, ratio: Ratio) -> Option<f32> {
        match ratio {
            Ratio::Free => None,
            Ratio::Original => Some(self.size.0 as f32 / self.size.1 as f32),
            Ratio::Fixed(a, b) => Some(a as f32 / b as f32),
        }
    }

    /// An aspect was chosen: the largest frame of that aspect around the current centre.
    pub fn set_ratio(&mut self, ratio: Ratio) {
        if let Some(a) = self.aspect(ratio) {
            let c = self.center();
            let big = self.space().0 + self.space().1;
            self.rect = self.fit_around(c, a, big);
        }
    }

    fn center(&self) -> [f32; 2] {
        [
            (self.rect[0] + self.rect[2]) / 2.0,
            (self.rect[1] + self.rect[3]) / 2.0,
        ]
    }

    /// A new straighten angle: the frame centre stays at the same place on the photo, the frame shrinks so it
    /// does not catch empty corners.
    pub fn set_angle(&mut self, deg: f32) {
        let deg = (deg.clamp(-45.0, 45.0) * 100.0).round() / 100.0;
        if deg == self.angle {
            return;
        }
        let c_doc = self.to_doc(self.center());
        let a = Self::aspect_of(self.rect);
        let k = self.rect[3] - self.rect[1];
        self.angle = deg;
        let c = self.doc_to_space(c_doc);
        self.rect = self.fit_around(c, a, k);
    }

    /// Swap the frame width and height.
    pub fn swap(&mut self) {
        let c = self.center();
        let a = 1.0 / Self::aspect_of(self.rect);
        let cap = (self.rect[2] - self.rect[0]).max(self.rect[3] - self.rect[1]);
        self.rect = self.fit_around(c, a, cap);
    }

    /// The whole-pixel frame (x, y, width, height) in the rotated space.
    pub fn pixels(&self) -> (u32, u32, u32, u32) {
        let (sw, sh) = self.space();
        let x0 = self.rect[0].round().clamp(0.0, sw - 1.0);
        let y0 = self.rect[1].round().clamp(0.0, sh - 1.0);
        let x1 = self.rect[2].round().clamp(x0 + 1.0, sw);
        let y1 = self.rect[3].round().clamp(y0 + 1.0, sh);
        (x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32)
    }

    /// The transforms to apply (`None` — nothing changes).
    pub fn transforms(&self) -> Option<Vec<Transform>> {
        let (x, y, w, h) = self.pixels();
        let crop = Transform::Crop { x, y, w, h };
        let centi = (self.angle * 100.0).round() as i32;
        if centi == 0 {
            ((x, y, w, h) != (0, 0, self.size.0, self.size.1)).then(|| vec![crop])
        } else {
            Some(vec![
                Transform::Rotate {
                    centi,
                    fit: RotateFit::Expand,
                },
                crop,
            ])
        }
    }

    /// The frame after dragging a handle.
    fn resized(&self, d: &Drag, hx: i8, hy: i8, q: [f32; 2], aspect: Option<f32>) -> [f32; 4] {
        let r0 = d.rect;
        let (hx, hy) = (hx as f32, hy as f32);
        let (dx, dy) = (q[0] - d.origin[0], q[1] - d.origin[1]);
        let mut r = r0;
        if hx < 0.0 {
            r[0] = (r0[0] + dx).min(r0[2] - 1.0);
        } else if hx > 0.0 {
            r[2] = (r0[2] + dx).max(r0[0] + 1.0);
        }
        if hy < 0.0 {
            r[1] = (r0[1] + dy).min(r0[3] - 1.0);
        } else if hy > 0.0 {
            r[3] = (r0[3] + dy).max(r0[1] + 1.0);
        }
        if let Some(a) = aspect {
            let (w, h) = (r[2] - r[0], r[3] - r[1]);
            // A corner — by the larger change; a side — the other axis symmetrically from the centre.
            let (w, h) = if hx != 0.0 && hy != 0.0 {
                if w / a > h { (w, w / a) } else { (h * a, h) }
            } else if hx != 0.0 {
                (w, w / a)
            } else {
                (h * a, h)
            };
            let cx = (r0[0] + r0[2]) / 2.0;
            let cy = (r0[1] + r0[3]) / 2.0;
            r = [
                if hx > 0.0 {
                    r0[0]
                } else if hx < 0.0 {
                    r0[2] - w
                } else {
                    cx - w / 2.0
                },
                if hy > 0.0 {
                    r0[1]
                } else if hy < 0.0 {
                    r0[3] - h
                } else {
                    cy - h / 2.0
                },
                0.0,
                0.0,
            ];
            r[2] = r[0] + w;
            r[3] = r[1] + h;
            if !self.fits(r) {
                // Shrink from the fixed point until it fits.
                let fx = if hx > 0.0 {
                    r[0]
                } else if hx < 0.0 {
                    r[2]
                } else {
                    cx
                };
                let fy = if hy > 0.0 {
                    r[1]
                } else if hy < 0.0 {
                    r[3]
                } else {
                    cy
                };
                let scale = |k: f32| {
                    [
                        fx + (r[0] - fx) * k,
                        fy + (r[1] - fy) * k,
                        fx + (r[2] - fx) * k,
                        fy + (r[3] - fy) * k,
                    ]
                };
                let (mut lo, mut hi) = (0.0f32, 1.0f32);
                for _ in 0..24 {
                    let mid = (lo + hi) / 2.0;
                    if self.fits(scale(mid)) {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                r = scale(lo);
            }
            return r;
        }
        // Free: each moving edge goes no further than the image.
        let mut out = r0;
        for (i, moving) in [hx < 0.0, hy < 0.0, hx > 0.0, hy > 0.0]
            .into_iter()
            .enumerate()
        {
            if !moving {
                continue;
            }
            let (mut lo, mut hi) = (0.0f32, 1.0f32);
            let at = |k: f32| {
                let mut t = out;
                t[i] = r0[i] + (r[i] - r0[i]) * k;
                t
            };
            if self.fits(at(1.0)) {
                out = at(1.0);
                continue;
            }
            for _ in 0..24 {
                let mid = (lo + hi) / 2.0;
                if self.fits(at(mid)) {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            out = at(lo);
        }
        out
    }
}

/// The canvas straighten angle for display (crop is active on this tab).
pub fn view_angle(s: &Shell) -> f32 {
    match (&s.crop, s.tab()) {
        (Some(c), Some(t)) if s.tool == crate::Tool::Crop && c.uid == t.uid => c.angle,
        _ => 0.0,
    }
}

/// The session for the current tab (create it, or start over after the document changed).
fn ensure(s: &mut Shell) -> bool {
    let Some(t) = s.tab() else {
        s.crop = None;
        return false;
    };
    let (uid, w, h) = (t.uid, t.doc.width, t.doc.height);
    if !s
        .crop
        .as_ref()
        .is_some_and(|c| c.uid == uid && c.size == (w, h))
    {
        let mut c = Crop::new(uid, w, h);
        c.set_ratio(s.crop_prefs.ratio);
        s.crop = Some(c);
    }
    true
}

/// Apply the crop (one history step).
pub fn apply(s: &mut Shell) {
    if !ensure(s) {
        return;
    }
    let Some(ts) = s.crop.as_ref().and_then(Crop::transforms) else {
        return;
    };
    s.with_tab(|t| {
        t.transform_chain(&ts, "Crop");
    });
    s.crop = None;
}

/// Reset the frame and the straighten angle.
pub fn reset(s: &mut Shell) {
    s.crop = None;
    ensure(s);
}

/// Screen coordinates of the rotated space: its centre is at the centre of the image on the canvas.
struct Map {
    center: Pos2,
    half: [f32; 2],
    zoom: f32,
}

impl Map {
    fn screen(&self, q: [f32; 2]) -> Pos2 {
        pos2(
            self.center.x + (q[0] - self.half[0]) * self.zoom,
            self.center.y + (q[1] - self.half[1]) * self.zoom,
        )
    }
    fn space(&self, p: Pos2) -> [f32; 2] {
        [
            (p.x - self.center.x) / self.zoom + self.half[0],
            (p.y - self.center.y) / self.zoom + self.half[1],
        ]
    }
}

const HANDLES: [(i8, i8); 8] = [
    (-1, -1),
    (0, -1),
    (1, -1),
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
];

fn handle_pos(m: &Map, rect: [f32; 4], h: (i8, i8)) -> Pos2 {
    let x = [rect[0], (rect[0] + rect[2]) / 2.0, rect[2]][(h.0 + 1) as usize];
    let y = [rect[1], (rect[1] + rect[3]) / 2.0, rect[3]][(h.1 + 1) as usize];
    m.screen([x, y])
}

/// Mouse handling and drawing the frame. `r` — the rectangle of the unrotated image on screen.
pub fn canvas(ui: &egui::Ui, s: &mut Shell, resp: &egui::Response, r: Rect, zoom: f32) {
    if !ensure(s) {
        return;
    }
    let aspect_pref = s.crop_prefs.ratio;
    let guides = s.guides;
    let c = s.crop.as_mut().expect("crop");
    let (sw, sh) = c.space();
    let m = Map {
        center: r.center(),
        half: [sw / 2.0, sh / 2.0],
        zoom,
    };
    let screen_rect =
        |rc: [f32; 4]| Rect::from_min_max(m.screen([rc[0], rc[1]]), m.screen([rc[2], rc[3]]));
    let grab_at = |rect: [f32; 4], p: Pos2| -> Grab {
        if let Some(&h) = HANDLES
            .iter()
            .find(|&&h| handle_pos(&m, rect, h).distance(p) < 10.0)
        {
            Grab::Handle(h.0, h.1)
        } else if screen_rect(rect).contains(p) {
            Grab::Move
        } else {
            Grab::Rotate
        }
    };
    let pointer = ui.input(|i| i.pointer.hover_pos());
    if resp.drag_started_by(egui::PointerButton::Primary)
        && let Some(p) = ui
            .input(|i| i.pointer.press_origin())
            .or(resp.interact_pointer_pos())
    {
        c.drag = Some(Drag {
            grab: grab_at(c.rect, p),
            rect: c.rect,
            angle: c.angle,
            origin: m.space(p),
            origin_screen: p,
        });
    }
    let shift = ui.input(|i| i.modifiers.shift);
    if let (Some(d), Some(p)) = (c.drag, pointer)
        && resp.dragged()
    {
        let q = m.space(p);
        match d.grab {
            Grab::Move => {
                let (w, h) = (d.rect[2] - d.rect[0], d.rect[3] - d.rect[1]);
                let (dx, dy) = (q[0] - d.origin[0], q[1] - d.origin[1]);
                // Move as far as possible without leaving the image.
                let at = |k: f32| {
                    let (x0, y0) = (d.rect[0] + dx * k, d.rect[1] + dy * k);
                    [x0, y0, x0 + w, y0 + h]
                };
                let mut best = d.rect;
                if c.fits(at(1.0)) {
                    best = at(1.0);
                } else {
                    // Separately per axis — the frame slides along the edge.
                    for axis in [0, 1] {
                        let (mut lo, mut hi) = (0.0f32, 1.0f32);
                        let along = |k: f32| {
                            let mut t = best;
                            if axis == 0 {
                                t[0] = d.rect[0] + dx * k;
                                t[2] = t[0] + w;
                            } else {
                                t[1] = d.rect[1] + dy * k;
                                t[3] = t[1] + h;
                            }
                            t
                        };
                        for _ in 0..24 {
                            let mid = (lo + hi) / 2.0;
                            if c.fits(along(mid)) {
                                lo = mid;
                            } else {
                                hi = mid;
                            }
                        }
                        best = along(lo);
                    }
                }
                c.rect = best;
            }
            Grab::Handle(hx, hy) => {
                let aspect = c
                    .aspect(aspect_pref)
                    .or_else(|| shift.then(|| Crop::aspect_of(d.rect)));
                c.rect = c.resized(&d, hx, hy, q, aspect);
            }
            Grab::Rotate => {
                let ang = |p: Pos2| (p.y - m.center.y).atan2(p.x - m.center.x).to_degrees();
                let a = d.angle + ang(p) - ang(d.origin_screen);
                c.set_angle(a);
            }
        }
    }
    if resp.drag_stopped() {
        c.drag = None;
    }
    let hover = pointer
        .filter(|p| resp.rect.contains(*p))
        .map(|p| grab_at(c.rect, p));
    let double = resp.double_clicked() && hover == Some(Grab::Move);
    // Dimming outside the frame, the frame, thirds, handles, size.
    let painter = ui.painter_at(resp.rect);
    let sr = screen_rect(c.rect);
    let shade = Color32::from_black_alpha(150);
    let full = resp.rect;
    for part in [
        Rect::from_min_max(full.min, pos2(full.max.x, sr.min.y)),
        Rect::from_min_max(pos2(full.min.x, sr.max.y), full.max),
        Rect::from_min_max(pos2(full.min.x, sr.min.y), pos2(sr.min.x, sr.max.y)),
        Rect::from_min_max(pos2(sr.max.x, sr.min.y), pos2(full.max.x, sr.max.y)),
    ] {
        if part.is_positive() {
            painter.rect_filled(part, 0.0, shade);
        }
    }
    let dragging = c.drag.is_some();
    // The guide in the frame; without one, thirds while dragging.
    let overlay = match guides.crop {
        super::guides::Overlay::None if dragging => super::guides::Overlay::Thirds,
        o => o,
    };
    super::guides::draw(&painter, sr, overlay, &guides, dragging);
    painter.rect_stroke(
        sr,
        0.0,
        Stroke::new(1.0, Color32::WHITE),
        egui::StrokeKind::Middle,
    );
    for h in HANDLES {
        let p = handle_pos(&m, c.rect, h);
        let size = if h.0 != 0 && h.1 != 0 {
            vec2(10.0, 10.0)
        } else {
            vec2(8.0, 8.0)
        };
        let hr = Rect::from_center_size(p, size);
        painter.rect_filled(hr, 1.0, Color32::WHITE);
        painter.rect_stroke(
            hr,
            1.0,
            Stroke::new(1.0, Color32::BLACK),
            egui::StrokeKind::Middle,
        );
    }
    let (_, _, pw, ph) = c.pixels();
    let mut label = format!("{pw} × {ph} px");
    if c.angle != 0.0 {
        label += &format!("   {:+.2}°", c.angle);
    }
    let galley = painter.layout_no_wrap(label, egui::FontId::proportional(12.0), Color32::WHITE);
    let pos = pos2(sr.center().x - galley.size().x / 2.0, sr.max.y + 8.0);
    let bg = Rect::from_min_size(pos, galley.size()).expand2(vec2(6.0, 3.0));
    painter.rect_filled(bg, 4.0, Color32::from_black_alpha(170));
    painter.galley(pos, galley, Color32::WHITE);
    let icon = match c.drag.map(|d| d.grab).or(hover) {
        Some(Grab::Move) => Some(egui::CursorIcon::Move),
        Some(Grab::Handle(0, _)) => Some(egui::CursorIcon::ResizeVertical),
        Some(Grab::Handle(_, 0)) => Some(egui::CursorIcon::ResizeHorizontal),
        Some(Grab::Handle(a, b)) if a == b => Some(egui::CursorIcon::ResizeNwSe),
        Some(Grab::Handle(..)) => Some(egui::CursorIcon::ResizeNeSw),
        Some(Grab::Rotate) => {
            if let Some(p) = pointer {
                painter.text(
                    p + vec2(12.0, 12.0),
                    egui::Align2::LEFT_TOP,
                    icons::RESET,
                    egui::FontId::proportional(16.0),
                    Color32::WHITE,
                );
            }
            Some(egui::CursorIcon::Crosshair)
        }
        None => None,
    };
    if let Some(i) = icon {
        ui.ctx().set_cursor_icon(i);
    }
    if double {
        apply(s);
    }
}

pub fn ratio_label(s: &Shell, r: Ratio) -> String {
    match r {
        Ratio::Free => s.tr("crop-free"),
        Ratio::Original => s.tr("crop-original"),
        Ratio::Fixed(a, b) => format!("{a}:{b}"),
    }
}

/// The crop options bar.
pub fn options(ui: &mut egui::Ui, s: &mut Shell) {
    if !ensure(s) {
        return;
    }
    let labels: Vec<String> = RATIOS.iter().map(|&r| ratio_label(s, r)).collect();
    let (tratio, tswap, tangle, tguide, tok, treset, hint) = (
        s.tr("crop-ratio"),
        s.tr("crop-swap"),
        s.tr("crop-angle"),
        s.tr("crop-overlay"),
        s.tr("crop-apply"),
        s.tr("crop-reset"),
        s.tr("crop-hint"),
    );
    ui.label(tratio);
    let cur = RATIOS
        .iter()
        .position(|&r| r == s.crop_prefs.ratio)
        .unwrap_or(0);
    let mut pick = None;
    egui::ComboBox::from_id_salt("crop-ratio")
        .width(90.0)
        .selected_text(&labels[cur])
        .show_ui(ui, |ui| {
            for (i, l) in labels.iter().enumerate() {
                if ui.selectable_label(i == cur, l).clicked() {
                    pick = Some(RATIOS[i]);
                }
            }
        });
    if let Some(r) = pick {
        s.crop_prefs.ratio = r;
        if let Some(c) = s.crop.as_mut() {
            c.set_ratio(r);
        }
    }
    if ui.button(icons::SWAP).on_hover_text(tswap).clicked() {
        // Fixed aspect ratios are swapped for flipped ones.
        if let Ratio::Fixed(a, b) = s.crop_prefs.ratio {
            s.crop_prefs.ratio = Ratio::Fixed(b, a);
        }
        if let Some(c) = s.crop.as_mut() {
            c.swap();
        }
    }
    ui.label(tangle);
    if let Some(c) = s.crop.as_mut() {
        let mut a = c.angle;
        ui.spacing_mut().slider_width = 90.0;
        let resp = ui.add(
            egui::Slider::new(&mut a, -45.0..=45.0)
                .fixed_decimals(1)
                .suffix("°"),
        );
        if resp.changed() {
            c.set_angle(a);
        }
    }
    ui.label(tguide);
    let names: Vec<String> = super::guides::Overlay::ALL
        .iter()
        .map(|o| s.tr(o.key()))
        .collect();
    let cur = super::guides::Overlay::ALL
        .iter()
        .position(|&o| o == s.guides.crop)
        .unwrap_or(0);
    egui::ComboBox::from_id_salt("crop-overlay")
        .width(110.0)
        .selected_text(&names[cur])
        .show_ui(ui, |ui| {
            for (o, n) in super::guides::Overlay::ALL.iter().zip(&names) {
                ui.selectable_value(&mut s.guides.crop, *o, n);
            }
        });
    if s.guides.crop == super::guides::Overlay::Spiral
        && ui
            .button(icons::ROTATE_CW)
            .on_hover_text(format!("{} (O)", s.tr("guide-turn")))
            .clicked()
    {
        s.guides.turn = (s.guides.turn + 1) % 4;
    }
    if s.guides.crop == super::guides::Overlay::Grid {
        let mut n = s.guides.grid;
        if ui
            .add(egui::DragValue::new(&mut n).range(2..=32).suffix("×"))
            .on_hover_text(s.tr("guide-grid-n"))
            .changed()
        {
            s.guides.grid = n;
        }
    }
    super::widgets::info(ui, &hint);
    if ui
        .button(icons::CHECK)
        .on_hover_text(format!("{tok} (Enter)"))
        .clicked()
    {
        apply(s);
    }
    if ui
        .button(icons::RESET)
        .on_hover_text(format!("{treset} (Esc)"))
        .clicked()
    {
        reset(s);
    }
    ui.separator();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ratio_fits_inside_and_angle_shrinks() {
        let mut c = Crop::new(1, 300, 200);
        c.set_ratio(Ratio::Fixed(1, 1));
        let (_, _, w, h) = c.pixels();
        assert_eq!((w, h), (200, 200));
        c.set_angle(10.0);
        assert!(c.fits(c.rect));
        let (_, _, w2, h2) = c.pixels();
        assert!(w2 < 200 && w2.abs_diff(h2) <= 1);
        // Applying: a rotation with expansion, then a crop.
        let ts = c.transforms().expect("changes");
        assert!(matches!(ts[0], Transform::Rotate { centi: 1000, .. }));
    }

    #[test]
    fn untouched_frame_changes_nothing() {
        let c = Crop::new(1, 64, 48);
        assert_eq!(c.transforms(), None);
        assert_eq!(c.pixels(), (0, 0, 64, 48));
    }

    #[test]
    fn handle_drag_stays_inside_image() {
        let c = Crop::new(1, 100, 100);
        let d = Drag {
            grab: Grab::Handle(1, 1),
            rect: c.rect,
            angle: 0.0,
            origin: [100.0, 100.0],
            origin_screen: Pos2::ZERO,
        };
        // Dragged past the bounds — the frame stays in the image.
        let r = c.resized(&d, 1, 1, [150.0, 130.0], None);
        let near = |a: [f32; 4], b: [f32; 4]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.05);
        assert!(near(r, [0.0, 0.0, 100.0, 100.0]), "{r:?}");
        let r = c.resized(&d, 1, 1, [60.0, 50.0], None);
        assert_eq!(r, [0.0, 0.0, 60.0, 50.0]);
        let r = c.resized(&d, 1, 1, [60.0, 50.0], Some(2.0));
        assert_eq!(r, [0.0, 0.0, 100.0, 50.0]);
    }
}
