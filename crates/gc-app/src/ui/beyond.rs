//! The parts of picture layers that lie beyond the canvas: they are kept, not cut off, and shown
//! faintly around the canvas so that they can be moved back in.
use crate::Shell;
use eframe::egui::{self, Color32, Rect, TextureOptions, pos2, vec2};
use gc_core::{Layer, LayerId, LayerKind};

/// How strongly the parts beyond the canvas are shown.
const ALPHA: f32 = 0.35;
/// A larger picture is shown reduced: the faint parts need no detail.
const MAX_SIDE: u32 = 2048;

/// Draws, outside the image on the canvas area `area`, what the visible picture layers of
/// the active document have beyond its edges.
pub fn paint(ui: &egui::Ui, s: &mut Shell, area: Rect) {
    let Some(t) = s.tabs.get(s.active) else {
        s.beyond.clear();
        return;
    };
    let (w, h) = (t.doc.width as i64, t.doc.height as i64);
    let mut found = Vec::new();
    collect(&t.doc.layers, 1.0, w, h, &mut found);
    let uid = t.uid;
    let img = t.view.image_rect(area, vec2(w as f32, h as f32));
    let zoom = t.view.zoom;
    s.beyond
        .retain(|(u, id), _| *u == uid && found.iter().any(|(l, _)| l.id == *id));
    if found.is_empty() {
        return;
    }
    // The strips around the image: above, below, left, right.
    let strips = [
        Rect::from_min_max(area.min, pos2(area.max.x, img.min.y)),
        Rect::from_min_max(pos2(area.min.x, img.max.y), area.max),
        Rect::from_min_max(pos2(area.min.x, img.min.y), pos2(img.min.x, img.max.y)),
        Rect::from_min_max(pos2(img.max.x, img.min.y), pos2(area.max.x, img.max.y)),
    ];
    for (l, opacity) in found {
        let LayerKind::Image(im) = &l.kind else {
            continue;
        };
        let ptr = std::sync::Arc::as_ptr(&im.image.arc()) as usize;
        let tex = match s.beyond.get(&(uid, l.id)) {
            Some((p, tex)) if *p == ptr => tex.clone(),
            _ => {
                let side = im.image.width().max(im.image.height());
                let small;
                let src = if side > MAX_SIDE {
                    small = crate::preview::scale_image(&im.image, MAX_SIDE as f64 / side as f64);
                    &small
                } else {
                    &*im.image
                };
                let tex = ui.ctx().load_texture(
                    format!("beyond-{uid}-{}", l.id),
                    crate::color_image(src),
                    TextureOptions::LINEAR,
                );
                s.beyond.insert((uid, l.id), (ptr, tex.clone()));
                tex
            }
        };
        let r = Rect::from_min_size(
            img.min + vec2(im.x as f32, im.y as f32) * zoom,
            vec2(im.image.width() as f32, im.image.height() as f32) * zoom,
        );
        let tint = Color32::from_white_alpha((255.0 * ALPHA * opacity) as u8);
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        for strip in strips {
            let clip = strip.intersect(area);
            if clip.is_positive() && clip.intersects(r) {
                ui.painter_at(clip).image(tex.id(), r, uv, tint);
            }
        }
    }
}

/// Visible picture layers (bottom to top) that reach past a `w`×`h` canvas, with their opacity.
fn collect<'a>(layers: &'a [Layer], opacity: f32, w: i64, h: i64, out: &mut Vec<(&'a Layer, f32)>) {
    for l in layers.iter().filter(|l| l.visible) {
        let o = opacity * l.opacity;
        match &l.kind {
            LayerKind::Image(im) => {
                let (x, y) = (im.x as i64, im.y as i64);
                let (iw, ih) = (im.image.width() as i64, im.image.height() as i64);
                if x < 0 || y < 0 || x + iw > w || y + ih > h {
                    out.push((l, o));
                }
            }
            LayerKind::Group { children, .. } => collect(children, o, w, h, out),
            _ => {}
        }
    }
}

/// Textures of the pictures shown beyond the canvas: (tab, layer) → (their pixels, texture).
pub type Cache = std::collections::HashMap<(u64, LayerId), (usize, egui::TextureHandle)>;
