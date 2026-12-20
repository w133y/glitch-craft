//! Canvas: zoom/pan, a checkerboard under transparency, the document image.
use crate::theme;
use eframe::egui::{
    self, Color32, Pos2, Rect, Sense, TextureHandle, TextureOptions, Vec2, pos2, vec2,
};

pub const ZOOM_MIN: f32 = 0.01;
pub const ZOOM_MAX: f32 = 64.0;
const PRESETS: [f32; 18] = [
    0.03125, 0.0625, 0.125, 0.25, 0.3333, 0.5, 0.6667, 1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0,
    16.0, 32.0, 64.0,
];

#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub zoom: f32,
    /// The offset of the image centre from the canvas centre, screen pixels.
    pub pan: Vec2,
    /// Fit on the next frame (when the canvas size is known).
    pub fit_pending: bool,
    /// The canvas size the image was fitted to; until the view is changed by hand, a change
    /// of canvas size (a new panel, a different layout) fits the image again.
    pub fitted_to: Option<Vec2>,
}

impl Default for View {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            pan: Vec2::ZERO,
            fit_pending: true,
            fitted_to: None,
        }
    }
}

impl View {
    pub fn fit(&mut self, canvas: Rect, img: Vec2) {
        if img.x <= 0.0 || img.y <= 0.0 {
            return;
        }
        let avail = canvas.size() - vec2(32.0, 32.0);
        self.zoom = (avail.x / img.x)
            .min(avail.y / img.y)
            .clamp(ZOOM_MIN, ZOOM_MAX);
        self.pan = Vec2::ZERO;
        self.fit_pending = false;
        self.fitted_to = Some(canvas.size());
    }

    pub fn actual_pixels(&mut self) {
        self.fitted_to = None;
        self.zoom = 1.0;
        self.pan = Vec2::ZERO;
    }

    pub fn image_rect(&self, canvas: Rect, img: Vec2) -> Rect {
        Rect::from_center_size(canvas.center() + self.pan, img * self.zoom)
    }

    /// Zoom while keeping the (screen) point `at` in place.
    pub fn zoom_at(&mut self, new_zoom: f32, at: Pos2, canvas: Rect) {
        let new_zoom = new_zoom.clamp(ZOOM_MIN, ZOOM_MAX);
        self.fitted_to = None;
        let center = canvas.center() + self.pan;
        let local = (at - center) / self.zoom;
        let new_center = at - local * new_zoom;
        self.pan = new_center - canvas.center();
        self.zoom = new_zoom;
    }

    /// The next/previous "round" zoom.
    pub fn step(&self, up: bool) -> f32 {
        if up {
            PRESETS
                .iter()
                .copied()
                .find(|&z| z > self.zoom * 1.001)
                .unwrap_or(ZOOM_MAX)
        } else {
            PRESETS
                .iter()
                .rev()
                .copied()
                .find(|&z| z < self.zoom * 0.999)
                .unwrap_or(ZOOM_MIN)
        }
    }

    /// Screen point → image coordinates (pixels).
    pub fn to_image(&self, p: Pos2, canvas: Rect, img: Vec2) -> Pos2 {
        let r = self.image_rect(canvas, img);
        pos2((p.x - r.min.x) / self.zoom, (p.y - r.min.y) / self.zoom)
    }
}

/// The checkerboard under transparency (`Plain` — the canvas colour `bg`).
pub fn checker_texture(
    ctx: &egui::Context,
    style: crate::settings::Checker,
    bg: Color32,
) -> TextureHandle {
    let (a, b) = style.grays().map_or((bg, bg), |(a, b)| {
        (Color32::from_gray(a), Color32::from_gray(b))
    });
    let img = egui::ColorImage::new([2, 2], vec![a, b, b, a]);
    ctx.load_texture(
        "checker",
        img,
        TextureOptions {
            magnification: egui::TextureFilter::Nearest,
            minification: egui::TextureFilter::Nearest,
            wrap_mode: egui::TextureWrapMode::Repeat,
            mipmap_mode: None,
        },
    )
}

/// The pyramid level to show: the most detailed one with ≤ 1 texel per screen pixel
/// (otherwise fine regular dithering patterns cause moiré).
pub fn mip_level(screen_per_texel: f32, levels: usize) -> usize {
    if screen_per_texel >= 1.0 || levels == 0 {
        return 0;
    }
    ((1.0 / screen_per_texel).log2() - 1e-4)
        .ceil()
        .max(0.0)
        .min((levels - 1) as f32) as usize
}

pub struct CanvasInput<'a> {
    pub pan_mode: bool,
    /// "Compare": the fraction of the width on the left showing the original (0–1; dragged by the handle),
    /// and the original texture. `force_full` — show the original fully (holding `\`).
    pub compare: Option<(&'a mut f32, &'a TextureHandle)>,
    pub force_full: Option<&'a TextureHandle>,
    /// Show the image rotated by this many degrees around the centre (crop straighten).
    pub rotation: f32,
    /// A copy exactly the on-screen size (physical pixels) at zoom < 100 %.
    pub display: Option<&'a TextureHandle>,
    /// Around the picture.
    pub bg: Color32,
    /// A checkerboard cell, points.
    pub checker_cell: f32,
    /// The wheel zooms (otherwise it scrolls, and Ctrl + wheel zooms); how fast.
    pub wheel_zooms: bool,
    pub zoom_speed: f32,
}

/// A texture in rectangle `rect`, rotated by `deg`° around its centre.
fn rotated_image(painter: &egui::Painter, tex: egui::TextureId, rect: Rect, uv: Rect, deg: f32) {
    let mut mesh = egui::Mesh::with_texture(tex);
    mesh.add_rect_with_uv(rect, uv, Color32::WHITE);
    mesh.rotate(
        egui::emath::Rot2::from_angle(deg.to_radians()),
        rect.center(),
    );
    painter.add(mesh);
}

/// Draw the canvas and handle navigation. Returns the canvas area response.
pub fn show(
    ui: &mut egui::Ui,
    view: &mut View,
    img_size: Vec2,
    textures: &[TextureHandle],
    checker: &TextureHandle,
    input: CanvasInput<'_>,
) -> egui::Response {
    let (canvas, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
    let painter = ui.painter_at(canvas);
    painter.rect_filled(canvas, 0.0, input.bg);
    let resized = view
        .fitted_to
        .is_some_and(|sz| (sz - canvas.size()).length() > 0.5);
    if (view.fit_pending || resized) && canvas.width() > 1.0 {
        view.fit(canvas, img_size);
    }
    // Navigation: the wheel zooms to the cursor (or scrolls, Ctrl + wheel zooming); dragging
    // with the middle button or in hand mode pans.
    if resp.hovered() {
        let (scroll, zoom, pointer) =
            ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.pointer.hover_pos()));
        if let Some(p) = pointer {
            // A touchpad pinch comes as Ctrl + wheel too: it always zooms.
            let factor = if input.wheel_zooms {
                (scroll.y / 200.0 * input.zoom_speed).exp() * zoom.powf(input.zoom_speed)
            } else {
                if scroll != Vec2::ZERO {
                    view.pan += scroll;
                    view.fitted_to = None;
                }
                zoom.powf(input.zoom_speed)
            };
            if factor != 1.0 {
                view.zoom_at(view.zoom * factor, p, canvas);
            }
        }
    }
    let middle = ui.input(|i| i.pointer.middle_down());
    if resp.dragged() && (input.pan_mode || middle) {
        view.pan += resp.drag_delta();
        if resp.drag_delta() != Vec2::ZERO {
            view.fitted_to = None;
        }
    }
    let r = view.image_rect(canvas, img_size);
    // Checkerboard: two cells per texture repeat.
    let uv = Rect::from_min_size(Pos2::ZERO, r.size() / (2.0 * input.checker_cell.max(1.0)));
    if input.rotation != 0.0 {
        rotated_image(&painter, checker.id(), r, uv, input.rotation);
        if let Some(t0) = textures.first() {
            let k = mip_level(r.width() / t0.resolution()[0] as f32, textures.len());
            let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            rotated_image(&painter, textures[k].id(), r, full, input.rotation);
        }
        return resp;
    }
    painter.image(checker.id(), r, uv, Color32::WHITE);
    let ppp = ui.ctx().pixels_per_point();
    let phys = (img_size * (view.zoom * ppp)).round();
    if let Some(d) = input
        .display
        .filter(|d| d.resolution_vec2() == phys && view.zoom * ppp < 1.0)
    {
        // Pixel for pixel: the corner on the physical pixel grid.
        let min = (r.min.to_vec2() * ppp).round() / ppp;
        let rect = Rect::from_min_size(min.to_pos2(), phys / ppp);
        painter.image(
            d.id(),
            rect,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    } else if let Some(t0) = textures.first() {
        // The pyramid level — by physical screen pixels (HiDPI).
        let k = mip_level(r.width() * ppp / t0.resolution()[0] as f32, textures.len());
        let t = &textures[k];
        painter.image(
            t.id(),
            r,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    }
    let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    if let Some(orig) = input.force_full {
        painter.image(orig.id(), r, full, Color32::WHITE);
    } else if let Some((split, orig)) = input.compare {
        // The curtain: the original on the left, the result on the right; the handle is dragged with the mouse.
        let x = r.left() + r.width() * *split;
        let left = Rect::from_min_max(r.min, pos2(x, r.max.y));
        painter.image(
            orig.id(),
            left,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(*split, 1.0)),
            Color32::WHITE,
        );
        let line_y = r.y_range().intersection(canvas.y_range());
        painter.vline(x, line_y, egui::Stroke::new(2.0, Color32::WHITE));
        let knob = pos2(
            x,
            canvas.center().y.clamp(r.top() + 14.0, r.bottom() - 14.0),
        );
        painter.circle(
            knob,
            12.0,
            theme::ACCENT,
            egui::Stroke::new(2.0, Color32::WHITE),
        );
        painter.text(
            knob,
            egui::Align2::CENTER_CENTER,
            crate::ui::icons::COMPARE_HANDLE,
            egui::FontId::proportional(11.0),
            Color32::WHITE,
        );
        let handle = ui.interact(
            Rect::from_center_size(pos2(x, canvas.center().y), vec2(24.0, canvas.height())),
            ui.scope_id().with("compare-handle"),
            Sense::drag(),
        );
        if let Some(p) = handle.interact_pointer_pos()
            && handle.dragged()
        {
            *split = ((p.x - r.left()) / r.width().max(1.0)).clamp(0.0, 1.0);
        }
        handle.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
    }
    painter.rect_stroke(
        r,
        0.0,
        egui::Stroke::new(1.0, theme::BORDER),
        egui::StrokeKind::Outside,
    );
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    fn canvas() -> Rect {
        Rect::from_min_size(pos2(100.0, 50.0), vec2(832.0, 632.0))
    }

    #[test]
    fn fit_and_rect() {
        let mut v = View::default();
        v.fit(canvas(), vec2(1600.0, 600.0));
        assert!((v.zoom - 0.5).abs() < 1e-6);
        let r = v.image_rect(canvas(), vec2(1600.0, 600.0));
        assert_eq!(r.center(), canvas().center());
        assert!(!v.fit_pending);
    }

    #[test]
    fn zoom_keeps_point_under_cursor() {
        let mut v = View::default();
        let img = vec2(400.0, 300.0);
        let at = pos2(300.0, 200.0);
        let before = v.to_image(at, canvas(), img);
        v.zoom_at(3.7, at, canvas());
        let after = v.to_image(at, canvas(), img);
        assert!((before - after).length() < 1e-3);
        v.zoom_at(1e9, at, canvas());
        assert_eq!(v.zoom, ZOOM_MAX);
    }

    #[test]
    fn mip_levels() {
        assert_eq!(mip_level(2.0, 5), 0);
        assert_eq!(mip_level(1.0, 5), 0);
        assert_eq!(mip_level(0.6, 5), 1);
        assert_eq!(mip_level(0.5, 5), 1);
        assert_eq!(mip_level(0.26, 5), 2);
        assert_eq!(mip_level(0.25, 5), 2);
        assert_eq!(mip_level(0.001, 5), 4);
    }

    #[test]
    fn zoom_steps() {
        let mut v = View::default();
        assert_eq!(v.step(true), 1.5);
        assert_eq!(v.step(false), 0.6667);
        v.zoom = 0.7;
        assert_eq!(v.step(true), 1.0);
    }

    #[test]
    fn fitted_view_refits_until_changed_by_hand() {
        let mut v = View::default();
        let img = vec2(400.0, 300.0);
        v.fit(canvas(), img);
        assert_eq!(v.fitted_to, Some(canvas().size()));
        v.zoom_at(2.0, canvas().center(), canvas());
        assert_eq!(v.fitted_to, None);
        v.fit(canvas(), img);
        v.actual_pixels();
        assert_eq!(v.fitted_to, None);
    }
}
