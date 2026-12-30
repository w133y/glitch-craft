//! The parts of picture layers that lie beyond the canvas: they are kept, not cut off, and shown
//! faintly around the canvas so that they can be moved back in.
use crate::Shell;
use eframe::egui::{self, Color32, Rect, TextureOptions, pos2, vec2};
use gc_core::{Image, Layer, LayerId, LayerKind};
use std::sync::{Arc, Weak};

/// How strongly the parts beyond the canvas are shown.
const ALPHA: f32 = 0.35;
/// A larger picture is shown reduced: the faint parts need no detail, and still less of it while
/// the mouse is dragging something (then there may be a new picture every few frames).
const MAX_SIDE: u32 = 2048;
const MAX_SIDE_DRAGGED: u32 = 1024;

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
    let dragged = ui.input(|i| i.pointer.any_down());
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
        // (a weak link: its memory is not given to another picture, and a change of the
        // pixels moves them)
        let now = Arc::downgrade(&im.image.arc());
        let tex = match s.beyond.get(&(uid, l.id)) {
            Some((was, rough, tex)) if was.ptr_eq(&now) && (!rough || dragged) => tex.clone(),
            _ => {
                let max = if dragged { MAX_SIDE_DRAGGED } else { MAX_SIDE };
                let side = im.image.width().max(im.image.height());
                let small;
                let src = if side > max {
                    small = reduced(&im.image, max as f32 / side as f32);
                    &small
                } else {
                    &*im.image
                };
                let rough = dragged && side > max;
                let tex = ui.ctx().load_texture(
                    format!("beyond-{uid}-{}", l.id),
                    crate::color_image(src),
                    TextureOptions::LINEAR,
                );
                s.beyond.insert((uid, l.id), (now, rough, tex.clone()));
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

/// The picture reduced to `k` of its size: four points for each pixel. A real filter reads all
/// the pixels, which takes a third of a second for a photo of 24 megapixels.
fn reduced(img: &Image, k: f32) -> Image {
    let (w, h) = (img.width(), img.height());
    let size = |v: u32| ((v as f32 * k).round() as u32).max(1);
    let (nw, nh) = (size(w), size(h));
    let at = |i: u32, part: f32, n: u32, all: u32| {
        (((i as f32 + part) * all as f32 / n as f32) as u32).min(all - 1)
    };
    Image::from_fn(nw, nh, |x, y| {
        let mut sum = [0u32; 4];
        for py in [0.25, 0.75] {
            for px in [0.25, 0.75] {
                let [r, g, b, a] = img.get_pixel(at(x, px, nw, w), at(y, py, nh, h)).0;
                let a = a as u32;
                for (s, v) in sum.iter_mut().zip([r, g, b]) {
                    *s += v as u32 * a;
                }
                sum[3] += a;
            }
        }
        let a = sum[3].max(1);
        image::Rgba([
            (sum[0] / a) as u8,
            (sum[1] / a) as u8,
            (sum[2] / a) as u8,
            (sum[3] / 4) as u8,
        ])
    })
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

/// Textures of the pictures shown beyond the canvas: (tab, layer) → (their pixels, whether it
/// is the rough one made during a drag, texture).
pub type Cache =
    std::collections::HashMap<(u64, LayerId), (Weak<Image>, bool, egui::TextureHandle)>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reduced_picture_keeps_its_colours_and_transparency() {
        // Left half red, right half fully transparent (with another colour in it).
        let img = Image::from_fn(400, 200, |x, _| {
            image::Rgba(if x < 200 {
                [200, 40, 10, 255]
            } else {
                [0, 255, 0, 0]
            })
        });
        let out = reduced(&img, 0.1);
        assert_eq!(out.dimensions(), (40, 20));
        assert_eq!(out.get_pixel(3, 3).0, [200, 40, 10, 255]);
        assert_eq!(out.get_pixel(36, 3).0[3], 0);
    }
}
