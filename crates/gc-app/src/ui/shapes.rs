//! The shape tool: a rectangle (rounded too), an ellipse, a polygon, a star or a line is dragged
//! out on the canvas and becomes a path layer filled and / or outlined with the current colour.
use crate::Shell;
use eframe::egui::{self, Color32, Pos2, Rect, Stroke, pos2};
use gc_core::{PathLayer, PenNode};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShapeKind {
    #[default]
    Rect,
    Ellipse,
    Polygon,
    Star,
    Line,
}

impl ShapeKind {
    pub const ALL: [ShapeKind; 5] = [
        ShapeKind::Rect,
        ShapeKind::Ellipse,
        ShapeKind::Polygon,
        ShapeKind::Star,
        ShapeKind::Line,
    ];

    /// The translation key of the name (also the new layer's name).
    pub fn key(self) -> &'static str {
        match self {
            ShapeKind::Rect => "shape-rect",
            ShapeKind::Ellipse => "shape-ellipse",
            ShapeKind::Polygon => "shape-polygon",
            ShapeKind::Star => "shape-star",
            ShapeKind::Line => "shape-line",
        }
    }
}

/// The shape tool's options.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapeOpts {
    pub kind: ShapeKind,
    /// Corners of a polygon, rays of a star.
    pub sides: u32,
    /// Corner rounding, %.
    pub round: f32,
    pub fill: bool,
    pub stroke: bool,
    /// Outline width, document pixels.
    pub width: f32,
}

impl Default for ShapeOpts {
    fn default() -> Self {
        Self {
            kind: ShapeKind::Rect,
            sides: 5,
            round: 0.0,
            fill: true,
            stroke: false,
            width: 4.0,
        }
    }
}

/// The path of a shape in the frame from `a` to `b` (document pixels).
pub fn path(o: &ShapeOpts, a: [f32; 2], b: [f32; 2], color: gc_palette::Rgb) -> PathLayer {
    let (lo, hi) = (
        [a[0].min(b[0]), a[1].min(b[1])],
        [a[0].max(b[0]), a[1].max(b[1])],
    );
    let c = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
    let (rx, ry) = ((hi[0] - lo[0]) / 2.0, (hi[1] - lo[1]) / 2.0);
    // Points around the centre, starting from the top, clockwise.
    let around = |n: u32, r: &dyn Fn(u32) -> f32| -> Vec<PenNode> {
        (0..n)
            .map(|i| {
                let t = i as f32 / n as f32 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
                PenNode::corner([c[0] + rx * r(i) * t.cos(), c[1] + ry * r(i) * t.sin()])
            })
            .collect()
    };
    let sides = o.sides.clamp(3, 64);
    let nodes = match o.kind {
        ShapeKind::Rect => vec![
            PenNode::corner(lo),
            PenNode::corner([hi[0], lo[1]]),
            PenNode::corner(hi),
            PenNode::corner([lo[0], hi[1]]),
        ],
        ShapeKind::Ellipse => {
            // Four Bézier arcs: the handle is 0.5523 of the radius.
            let (kx, ky) = (rx * 0.552_285, ry * 0.552_285);
            vec![
                PenNode::smooth([c[0], lo[1]], [kx, 0.0]),
                PenNode::smooth([hi[0], c[1]], [0.0, ky]),
                PenNode::smooth([c[0], hi[1]], [-kx, 0.0]),
                PenNode::smooth([lo[0], c[1]], [0.0, -ky]),
            ]
        }
        ShapeKind::Polygon => around(sides, &|_| 1.0),
        ShapeKind::Star => around(sides * 2, &|i| if i % 2 == 0 { 1.0 } else { 0.45 }),
        ShapeKind::Line => vec![PenNode::corner(a), PenNode::corner(b)],
    };
    let line = o.kind == ShapeKind::Line;
    let round = if matches!(o.kind, ShapeKind::Ellipse | ShapeKind::Line) {
        0.0
    } else {
        o.round / 100.0
    };
    PathLayer {
        nodes,
        closed: !line,
        round,
        fill: (!line && (o.fill || !o.stroke)).then_some(color),
        stroke: (line || o.stroke).then_some(color),
        width: o.width.max(0.5),
        ..PathLayer::default()
    }
}

/// The ends of a shape dragged from `a` to `b` with the keys of Photoshop: `even` (Shift) — a
/// square frame, a line at 45°; `centre` (Alt) — from the middle out.
pub fn ends(
    kind: ShapeKind,
    a: [f32; 2],
    b: [f32; 2],
    even: bool,
    centre: bool,
) -> ([f32; 2], [f32; 2]) {
    let (mut dx, mut dy) = (b[0] - a[0], b[1] - a[1]);
    if even && kind == ShapeKind::Line {
        let len = dx.hypot(dy);
        let ang =
            (dy.atan2(dx) / std::f32::consts::FRAC_PI_4).round() * std::f32::consts::FRAC_PI_4;
        (dx, dy) = (len * ang.cos(), len * ang.sin());
    } else if even {
        let m = dx.abs().max(dy.abs());
        (dx, dy) = (m.copysign(dx), m.copysign(dy));
    }
    let from = if centre { [a[0] - dx, a[1] - dy] } else { a };
    (from, [a[0] + dx, a[1] + dy])
}

/// The path being dragged now, with the keys held.
fn dragged(ui: &egui::Ui, s: &Shell) -> Option<PathLayer> {
    let (a, b) = s.shape_drag?;
    let m = ui.input(|i| i.modifiers);
    let (a, b) = ends(s.shape.kind, a, b, m.shift, m.alt);
    Some(path(&s.shape, a, b, s.color))
}

fn to_doc(p: Pos2, r: Rect, zoom: f32) -> [f32; 2] {
    [(p.x - r.min.x) / zoom, (p.y - r.min.y) / zoom]
}

/// Whether the shape is big enough to become a layer (a click makes nothing).
fn big_enough(a: [f32; 2], b: [f32; 2], zoom: f32) -> bool {
    (b[0] - a[0]).hypot(b[1] - a[1]) * zoom >= 4.0
}

/// The tool on the canvas: a drag makes a shape layer.
pub fn tool(ui: &egui::Ui, s: &mut Shell, resp: &egui::Response, r: Rect, zoom: f32) {
    resp.clone().on_hover_cursor(egui::CursorIcon::Crosshair);
    if resp.drag_started_by(egui::PointerButton::Primary)
        && let Some(p) = ui
            .input(|i| i.pointer.press_origin())
            .or(resp.interact_pointer_pos())
    {
        let q = to_doc(p, r, zoom);
        s.shape_drag = Some((q, q));
    }
    if let (Some((a, b)), Some(p)) = (&mut s.shape_drag, ui.input(|i| i.pointer.hover_pos()))
        && resp.dragged()
    {
        // Space carries the shape along.
        if ui.input(|i| i.key_down(egui::Key::Space)) {
            let d = resp.drag_delta() / zoom;
            *a = [a[0] + d.x, a[1] + d.y];
        }
        *b = to_doc(p, r, zoom);
        let (a, b) = (*a, *b);
        let m = ui.input(|i| i.modifiers);
        let (a, b) = ends(s.shape.kind, a, b, m.shift, m.alt);
        let (w, h) = ((b[0] - a[0]).abs(), (b[1] - a[1]).abs());
        super::tools::hud(&ui.painter_at(resp.rect), p, format!("{w:.0} × {h:.0} px"));
    }
    if resp.drag_stopped() {
        let made = dragged(ui, s);
        let Some((a, b)) = s.shape_drag.take() else {
            return;
        };
        let Some(p) = made.filter(|_| big_enough(a, b, zoom)) else {
            return;
        };
        let name = s.tr(s.shape.kind.key());
        s.with_tab(|t| {
            t.add_path(&name, p);
        });
    }
}

/// The outline of the shape being dragged.
pub fn overlay(ui: &egui::Ui, s: &Shell, painter: &egui::Painter, r: Rect, zoom: f32) {
    let Some(p) = dragged(ui, s) else {
        return;
    };
    let mut pts: Vec<Pos2> = p
        .polyline()
        .iter()
        .map(|q| pos2(r.min.x + q[0] * zoom, r.min.y + q[1] * zoom))
        .collect();
    if p.closed
        && let Some(&first) = pts.first()
    {
        pts.push(first);
    }
    let c = s.color;
    painter.add(egui::Shape::line(
        pts.clone(),
        Stroke::new(3.0, Color32::BLACK),
    ));
    painter.add(egui::Shape::line(
        pts,
        Stroke::new(1.5, Color32::from_rgb(c.0, c.1, c.2)),
    ));
}

/// The tool's options in the options bar.
pub fn options(ui: &mut egui::Ui, s: &mut Shell) {
    let mut o = s.shape;
    egui::ComboBox::from_id_salt("shape-kind")
        .selected_text(s.tr(o.kind.key()))
        .show_ui(ui, |ui| {
            for k in ShapeKind::ALL {
                ui.selectable_value(&mut o.kind, k, s.tr(k.key()));
            }
        });
    if matches!(o.kind, ShapeKind::Polygon | ShapeKind::Star) {
        let label = if o.kind == ShapeKind::Star {
            s.tr("shape-rays")
        } else {
            s.tr("shape-sides")
        };
        let mut n = o.sides as f32;
        super::chrome::small_slider(ui, label, &mut n, 3.0..=24.0, "");
        o.sides = n.round() as u32;
    }
    if matches!(
        o.kind,
        ShapeKind::Rect | ShapeKind::Polygon | ShapeKind::Star
    ) {
        super::chrome::small_slider(ui, s.tr("opt-rounding"), &mut o.round, 0.0..=100.0, "%");
    }
    if o.kind != ShapeKind::Line {
        ui.checkbox(&mut o.fill, s.tr("path-fill"));
        ui.checkbox(&mut o.stroke, s.tr("path-stroke"));
    }
    if o.stroke || o.kind == ShapeKind::Line {
        super::chrome::small_slider(ui, s.tr("path-width"), &mut o.width, 0.5..=200.0, " px");
    }
    s.shape = o;
    super::widgets::info(ui, &s.tr("shape-hint"));
    ui.separator();
}
