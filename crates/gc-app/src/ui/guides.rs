//! Composition guides (thirds, golden ratio, golden spiral with squares, grid,
//! diagonals) over the image or the crop frame, and rulers along the canvas edges.
use super::icons;
use crate::Shell;
use eframe::egui::{self, Color32, Pos2, Rect, Stroke, pos2, vec2};

/// 1 / φ.
const INV_PHI: f32 = 0.618_034;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Overlay {
    #[default]
    None,
    Thirds,
    Golden,
    Spiral,
    Grid,
    Diagonal,
}

impl Overlay {
    pub const ALL: [Overlay; 6] = [
        Overlay::None,
        Overlay::Thirds,
        Overlay::Golden,
        Overlay::Spiral,
        Overlay::Grid,
        Overlay::Diagonal,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Overlay::None => "guide-none",
            Overlay::Thirds => "guide-thirds",
            Overlay::Golden => "guide-golden",
            Overlay::Spiral => "guide-spiral",
            Overlay::Grid => "guide-grid",
            Overlay::Diagonal => "guide-diagonal",
        }
    }
}

/// Guide settings.
#[derive(Clone, Copy, Debug)]
pub struct Guides {
    /// Over the whole image (with any tool).
    pub overlay: Overlay,
    /// What Ctrl+' shows (the last one turned on).
    pub last: Overlay,
    /// In the crop frame.
    pub crop: Overlay,
    /// Spiral orientation: 0–3 (flip horizontally / vertically).
    pub turn: u8,
    /// Grid cells along each axis.
    pub grid: u32,
    pub rulers: bool,
    /// Snapping of dragged layers and particles (smart guides).
    pub snap: bool,
}

impl Default for Guides {
    fn default() -> Self {
        Self {
            overlay: Overlay::None,
            last: Overlay::Grid,
            crop: Overlay::Thirds,
            turn: 0,
            grid: 4,
            rulers: false,
            snap: true,
        }
    }
}

impl Guides {
    /// Ctrl+' — show / hide the guides over the image.
    pub fn toggle(&mut self) {
        if self.overlay == Overlay::None {
            self.overlay = self.last;
        } else {
            self.last = self.overlay;
            self.overlay = Overlay::None;
        }
    }

    pub fn set(&mut self, o: Overlay) {
        self.overlay = o;
        if o != Overlay::None {
            self.last = o;
        }
    }
}

/// Guide lines and arcs in the unit square (0–1 along both axes of the rectangle):
/// each element is a polyline.
pub fn lines(o: Overlay, grid: u32, turn: u8, landscape: bool) -> Vec<Vec<[f32; 2]>> {
    let cross = |ks: &[f32]| {
        let mut v = Vec::new();
        for &k in ks {
            v.push(vec![[k, 0.0], [k, 1.0]]);
            v.push(vec![[0.0, k], [1.0, k]]);
        }
        v
    };
    match o {
        Overlay::None => Vec::new(),
        Overlay::Thirds => cross(&[1.0 / 3.0, 2.0 / 3.0]),
        Overlay::Golden => cross(&[1.0 - INV_PHI, INV_PHI]),
        Overlay::Grid => {
            let n = grid.clamp(2, 64);
            let ks: Vec<f32> = (1..n).map(|i| i as f32 / n as f32).collect();
            cross(&ks)
        }
        Overlay::Diagonal => vec![vec![[0.0, 0.0], [1.0, 1.0]], vec![[1.0, 0.0], [0.0, 1.0]]],
        Overlay::Spiral => spiral(turn, landscape),
    }
}

/// Golden spiral: squares cut off a golden rectangle, and quarter circles in them.
/// Built in a φ×1 rectangle and stretched to the frame (transposed for portrait).
fn spiral(turn: u8, landscape: bool) -> Vec<Vec<[f32; 2]>> {
    let phi = 1.0 / INV_PHI;
    let map = |p: [f32; 2]| {
        let (u, v) = (p[0] / phi, p[1]);
        let (u, v) = if landscape { (u, v) } else { (v, u) };
        let u = if turn & 1 != 0 { 1.0 - u } else { u };
        let v = if turn & 2 != 0 { 1.0 - v } else { v };
        [u, v]
    };
    let (mut x, mut y, mut w, mut h) = (0.0f32, 0.0f32, phi, 1.0f32);
    let mut out = Vec::new();
    for i in 0..10 {
        // A square: left, top, right, bottom; the arc centre and its angles (clockwise).
        let (sq, c, a0, rest) = match i % 4 {
            0 => {
                let s = h;
                ((x, y, s), (x + s, y + s), 180.0f32, (x + s, y, w - s, h))
            }
            1 => {
                let s = w;
                ((x, y, s), (x, y + s), 270.0, (x, y + s, w, h - s))
            }
            2 => {
                let s = h;
                ((x + w - s, y, s), (x + w - s, y), 0.0, (x, y, w - s, h))
            }
            _ => {
                let s = w;
                (
                    (x, y + h - s, s),
                    (x + s, y + h - s),
                    90.0,
                    (x, y, w, h - s),
                )
            }
        };
        let (sx, sy, s) = sq;
        out.push(
            [
                [sx, sy],
                [sx + s, sy],
                [sx + s, sy + s],
                [sx, sy + s],
                [sx, sy],
            ]
            .map(map)
            .to_vec(),
        );
        let arc: Vec<[f32; 2]> = (0..=16)
            .map(|k| {
                let a = (a0 + 90.0 * k as f32 / 16.0).to_radians();
                map([c.0 + s * a.cos(), c.1 + s * a.sin()])
            })
            .collect();
        out.push(arc);
        (x, y, w, h) = rest;
    }
    out
}

/// Draw a guide in a screen rectangle.
pub fn draw(painter: &egui::Painter, rect: Rect, o: Overlay, g: &Guides, strong: bool) {
    let landscape = rect.width() >= rect.height();
    let at = |p: [f32; 2]| {
        pos2(
            rect.min.x + p[0] * rect.width(),
            rect.min.y + p[1] * rect.height(),
        )
    };
    let alpha = if strong { 170 } else { 110 };
    for line in lines(o, g.grid, g.turn, landscape) {
        let pts: Vec<Pos2> = line.into_iter().map(at).collect();
        painter.add(egui::Shape::line(
            pts.clone(),
            Stroke::new(2.0, Color32::from_black_alpha(alpha / 2)),
        ));
        painter.add(egui::Shape::line(
            pts,
            Stroke::new(1.0, Color32::from_white_alpha(alpha)),
        ));
    }
}

/// The guide over the image (with any tool; during crop — in the frame).
pub fn canvas_overlay(ui: &egui::Ui, s: &Shell, canvas: Rect) {
    if s.guides.overlay == Overlay::None || s.tool == crate::Tool::Crop {
        return;
    }
    let Some(t) = s.tab() else { return };
    let img = vec2(t.doc.width as f32, t.doc.height as f32);
    let r = t.view.image_rect(canvas, img);
    draw(
        &ui.painter_at(canvas),
        r,
        s.guides.overlay,
        &s.guides,
        false,
    );
}

/// The ruler tick step in document px: a "round" one so there are ≥ 60 screen px between labels.
pub fn ruler_step(zoom: f32) -> f32 {
    let min = 60.0 / zoom.max(1e-6);
    let mut k = 1.0f32;
    loop {
        for m in [1.0, 2.0, 5.0] {
            if k * m >= min {
                return k * m;
            }
        }
        k *= 10.0;
    }
}

/// Ruler thickness, screen px.
pub const RULER: f32 = 18.0;

/// Rulers at the top and left of the canvas (document coordinates), the cursor mark.
pub fn rulers(ui: &egui::Ui, s: &Shell, canvas: Rect) {
    if !s.guides.rulers {
        return;
    }
    let Some(t) = s.tab() else { return };
    let img = vec2(t.doc.width as f32, t.doc.height as f32);
    let r = t.view.image_rect(canvas, img);
    let zoom = t.view.zoom;
    let painter = ui.painter_at(canvas);
    let bg = Color32::from_rgb(0x24, 0x24, 0x24);
    let tick = Color32::from_gray(0x8a);
    let text = Color32::from_gray(0xb0);
    let top = Rect::from_min_size(canvas.min, vec2(canvas.width(), RULER));
    let left = Rect::from_min_size(canvas.min, vec2(RULER, canvas.height()));
    painter.rect_filled(top, 0.0, bg);
    painter.rect_filled(left, 0.0, bg);
    let step = ruler_step(zoom);
    let minor = step / 5.0;
    let font = egui::FontId::proportional(10.0);
    // From the first visible tick to the last.
    let span = |from: f32, to: f32, origin: f32| {
        let a = ((from - origin) / zoom / minor).floor() as i64;
        let b = ((to - origin) / zoom / minor).ceil() as i64;
        (a, b)
    };
    let (a, b) = span(top.min.x + RULER, top.max.x, r.min.x);
    for i in a..=b {
        let v = i as f32 * minor;
        let x = r.min.x + v * zoom;
        if x < top.min.x + RULER {
            continue;
        }
        let major = i.rem_euclid(5) == 0;
        let len = if major { RULER } else { RULER * 0.3 };
        painter.vline(x, (top.max.y - len)..=top.max.y, Stroke::new(1.0, tick));
        if major {
            painter.text(
                pos2(x + 2.0, top.min.y + 1.0),
                egui::Align2::LEFT_TOP,
                format!("{}", v.round() as i64),
                font.clone(),
                text,
            );
        }
    }
    let (a, b) = span(left.min.y + RULER, left.max.y, r.min.y);
    for i in a..=b {
        let v = i as f32 * minor;
        let y = r.min.y + v * zoom;
        if y < left.min.y + RULER {
            continue;
        }
        let major = i.rem_euclid(5) == 0;
        let len = if major { RULER } else { RULER * 0.3 };
        painter.hline((left.max.x - len)..=left.max.x, y, Stroke::new(1.0, tick));
        if major {
            // The label is rotated by 90°, as in photo editors.
            let g = painter.layout_no_wrap(format!("{}", v.round() as i64), font.clone(), text);
            let at = pos2(left.min.x + 1.0, y + 2.0 + g.size().x);
            painter.add(
                egui::epaint::TextShape::new(at, g, text).with_angle(-std::f32::consts::FRAC_PI_2),
            );
        }
    }
    painter.hline(
        top.x_range(),
        top.max.y,
        Stroke::new(1.0, crate::theme::BORDER),
    );
    painter.vline(
        left.max.x,
        left.y_range(),
        Stroke::new(1.0, crate::theme::BORDER),
    );
    painter.rect_filled(Rect::from_min_size(canvas.min, vec2(RULER, RULER)), 0.0, bg);
    // The cursor mark.
    if let Some(p) = ui.input(|i| i.pointer.hover_pos())
        && canvas.contains(p)
    {
        let mark = Stroke::new(1.0, crate::theme::ACCENT);
        if p.x > top.min.x + RULER {
            painter.vline(p.x, top.y_range(), mark);
        }
        if p.y > left.min.y + RULER {
            painter.hline(left.x_range(), p.y, mark);
        }
    }
}

/// "View" menu items: guides, grid, rulers.
pub fn view_menu(ui: &mut egui::Ui, s: &mut Shell, has_doc: bool) {
    let mut rulers = s.guides.rulers;
    if ui
        .add_enabled(
            has_doc,
            egui::Checkbox::new(&mut rulers, format!("{}  (Ctrl+R)", s.tr("view-rulers"))),
        )
        .changed()
    {
        s.guides.rulers = rulers;
    }
    let mut snap = s.guides.snap;
    if ui
        .add_enabled(
            has_doc,
            egui::Checkbox::new(&mut snap, format!("{}  (Ctrl+Shift+;)", s.tr("view-snap"))),
        )
        .on_hover_text(s.tr("view-snap-tip"))
        .changed()
    {
        s.guides.snap = snap;
    }
    ui.add_enabled_ui(has_doc, |ui| {
        ui.menu_button(s.tr("view-guides"), |ui| {
            for o in Overlay::ALL {
                let on = s.guides.overlay == o;
                if ui.radio(on, s.tr(o.key())).clicked() {
                    s.guides.set(o);
                }
            }
            ui.separator();
            grid_and_turn(ui, s);
            ui.label(
                egui::RichText::new(s.tr("guide-toggle-hint"))
                    .small()
                    .color(crate::theme::TEXT_DIM),
            );
        });
    });
}

/// The grid cell count and the spiral rotation.
pub fn grid_and_turn(ui: &mut egui::Ui, s: &mut Shell) {
    ui.horizontal(|ui| {
        ui.label(s.tr("guide-grid-n"));
        let mut n = s.guides.grid;
        if ui
            .add(egui::DragValue::new(&mut n).range(2..=32).suffix("×"))
            .changed()
        {
            s.guides.grid = n;
        }
    });
    if ui
        .button(format!("{} {}", icons::ROTATE_CW, s.tr("guide-turn")))
        .on_hover_text("O")
        .clicked()
    {
        s.guides.turn = (s.guides.turn + 1) % 4;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_4x4_has_three_lines_per_axis() {
        let l = lines(Overlay::Grid, 4, 0, true);
        assert_eq!(l.len(), 6);
        assert!(l.iter().any(|v| v[0] == [0.25, 0.0]));
        assert_eq!(lines(Overlay::Thirds, 4, 0, true).len(), 4);
    }

    #[test]
    fn spiral_is_continuous_and_inside() {
        for turn in 0..4 {
            for landscape in [true, false] {
                let l = lines(Overlay::Spiral, 4, turn, landscape);
                let arcs: Vec<_> = l.iter().skip(1).step_by(2).collect();
                for w in arcs.windows(2) {
                    let (end, start) = (w[0].last().unwrap(), w[1].first().unwrap());
                    let d = (end[0] - start[0]).hypot(end[1] - start[1]);
                    assert!(d < 1e-3, "gap {d} turn {turn}");
                }
                for p in l.iter().flatten() {
                    assert!((-1e-4..=1.0001).contains(&p[0]) && (-1e-4..=1.0001).contains(&p[1]));
                }
            }
        }
        // The first square in a landscape frame is on the left at full height.
        let sq = &lines(Overlay::Spiral, 4, 0, true)[0];
        assert!((sq[1][0] - INV_PHI).abs() < 1e-4 && (sq[2][1] - 1.0).abs() < 1e-4);
    }

    #[test]
    fn ruler_steps_are_round() {
        assert_eq!(ruler_step(1.0), 100.0);
        assert_eq!(ruler_step(0.25), 500.0);
        assert_eq!(ruler_step(10.0), 10.0);
        assert_eq!(ruler_step(64.0), 1.0);
    }

    #[test]
    fn toggle_remembers_last() {
        let mut g = Guides::default();
        g.toggle();
        assert_eq!(g.overlay, Overlay::Grid);
        g.set(Overlay::Spiral);
        g.toggle();
        assert_eq!(g.overlay, Overlay::None);
        g.toggle();
        assert_eq!(g.overlay, Overlay::Spiral);
    }
}
