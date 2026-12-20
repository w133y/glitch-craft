//! Layer panel thumbnails (a background thread, by document generation) and the mask. A layer
//! with content of its own — a picture, text, a shape, a group, an effect on a picture — shows
//! that alone, on transparency; an effect or adjustment layer (nothing of its own) — "the image
//! after the layer". While the user drags something, new ones are not requested — the last
//! ready ones are shown.
use crate::Shell;
use eframe::egui::{self, TextureHandle, TextureOptions};
use gc_core::{Document, Image, Layer, LayerId, LayerKind};
use std::sync::Arc;

/// The layer `id` alone as its thumbnail shows it — with its mask and the effects on it up to
/// `id` (when `id` is one of them), at full opacity, normal, unclipped; `None` for an effect or
/// adjustment layer, which has no content of its own.
pub fn own_content(doc: &Document, id: LayerId) -> Option<Layer> {
    if !shows_own(&doc.layers, id) {
        return None;
    }
    let mut l = doc.upto_layers(id)?.pop()?;
    l.visible = true;
    l.opacity = 1.0;
    l.blend = gc_core::BlendMode::Normal;
    l.clip = false;
    Some(l)
}

/// The thumbnail of layer `id` shows its own content (see [`own_content`]): checked without
/// copying anything — the panel asks it for every row on every frame.
pub fn shows_own(ls: &[Layer], id: LayerId) -> bool {
    ls.iter().any(|l| {
        if l.id == id {
            !matches!(l.kind, LayerKind::Effect(_) | LayerKind::Adjustment(_))
        } else {
            l.filters.iter().any(|f| f.id == id) || l.children().is_some_and(|c| shows_own(c, id))
        }
    })
}

impl Shell {
    /// A thumbnail of layer `id` of the active document: its own content on transparency
    /// (see [`own_content`]) or the accumulated image after it. `size_px` — size in physical
    /// pixels; `interacting` — do not request a new one.
    pub fn layer_thumb(
        &mut self,
        id: LayerId,
        size_px: [u32; 2],
        interacting: bool,
    ) -> Option<TextureHandle> {
        let t = self.tabs.get(self.active)?;
        // Animation playback frames do not change layers — the key is by edits (and the video frame).
        let (uid, edits, src) = (t.uid, t.edits(), t.source_gen);
        let key = format!("layer/{uid}/{id}/{edits}/{src}");
        if let Some(tex) = self.thumb_tex.get(&key) {
            self.layer_thumbs.insert((uid, id), tex.clone());
        } else if !interacting && !self.thumbs.is_pending(&key) {
            let s = (size_px[0] as f64 / t.doc.width as f64)
                .min(size_px[1] as f64 / t.doc.height as f64)
                .min(1.0);
            let src = match &self.layer_src {
                Some((u, g, bits, img))
                    if *u == uid && *g == t.source_gen && *bits == s.to_bits() =>
                {
                    img.clone()
                }
                _ => {
                    let img = Arc::new(crate::preview::scale_image(&t.doc.source, s));
                    self.layer_src = Some((uid, t.source_gen, s.to_bits(), img.clone()));
                    img
                }
            };
            if let Some(own) = own_content(&t.doc, id) {
                let clear = Arc::new(Image::new(src.width(), src.height()));
                self.thumbs.request_scaled(&key, clear, vec![own], s);
            } else if let Some(layers) = t.doc.upto_layers(id) {
                self.thumbs.request_scaled(&key, src, layers, s);
            }
        }
        self.layer_thumbs.get(&(uid, id)).cloned()
    }

    /// A thumbnail of layer `id`'s mask (white — the effect applies), or `None` if there is no mask.
    pub fn mask_thumb(
        &mut self,
        ctx: &egui::Context,
        id: LayerId,
        size_px: [u32; 2],
    ) -> Option<TextureHandle> {
        let t = self.tabs.get(self.active)?;
        let m = t.doc.find(id)?.mask.as_ref()?;
        let key = (t.uid, id);
        if let Some((g, tex)) = self.mask_thumbs.get(&key)
            && *g == t.edits()
        {
            return Some(tex.clone());
        }
        let s = (size_px[0] as f32 / m.width as f32).min(size_px[1] as f32 / m.height as f32);
        let (w, h) = (
            ((m.width as f32 * s) as usize).max(1),
            ((m.height as f32 * s) as usize).max(1),
        );
        let mut px = Vec::with_capacity(w * h);
        for y in 0..h {
            let sy = ((y as f32 + 0.5) / s) as u32;
            for x in 0..w {
                px.push(egui::Color32::from_gray(
                    m.get(((x as f32 + 0.5) / s) as u32, sy),
                ));
            }
        }
        let img = egui::ColorImage::new([w, h], px);
        let generation = t.edits();
        let tex = match self.mask_thumbs.remove(&key) {
            Some((_, mut tex)) => {
                tex.set(img, TextureOptions::LINEAR);
                tex
            }
            None => ctx.load_texture(format!("mask/{}/{id}", key.0), img, TextureOptions::LINEAR),
        };
        self.mask_thumbs.insert(key, (generation, tex.clone()));
        Some(tex)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gc_core::ImageLayer;

    fn render(doc: &Document, own: Layer) -> Image {
        let d = Document {
            width: doc.width,
            height: doc.height,
            source: Image::new(doc.width, doc.height).into(),
            layers: vec![own],
            next_id: 1,
            anim: Default::default(),
        };
        (*gc_algos::Renderer::new(16 << 20).render(&d).image).clone()
    }

    /// Each layer with content of its own shows only that (not the whole picture after it):
    /// a placed photo — its pixels where it is, transparency around; an effect on it — the
    /// photo with the effects up to that one; an effect layer — nothing of its own.
    #[test]
    fn a_layer_thumbnail_shows_the_layer_itself() {
        let src = Image::from_pixel(40, 30, image::Rgba([250, 150, 0, 255]));
        let mut doc = Document::new(src);
        let photo = Image::from_fn(10, 8, |x, _| image::Rgba([0, (x * 25) as u8, 200, 255]));
        let mut pic = Layer::new(
            doc.alloc_id(),
            "Photo",
            LayerKind::Image(ImageLayer {
                image: photo.into(),
                x: 5,
                y: 4,
                frame: None,
                round: 0.0,
            }),
        );
        pic.opacity = 0.3;
        let mut inv = gc_core::EffectInstance::new("floyd-steinberg");
        inv.dpi_scale = 2;
        let f1 = Layer::new(doc.alloc_id(), "Dither", LayerKind::Effect(Box::new(inv)));
        let f2 = Layer::new(
            doc.alloc_id(),
            "Second",
            LayerKind::Effect(Box::new(gc_core::EffectInstance::new("bayer-matrix"))),
        );
        let (pic_id, f1_id) = (pic.id, f1.id);
        pic.filters = vec![f1, f2];
        let fx = Layer::new(
            doc.alloc_id(),
            "Over all",
            LayerKind::Effect(Box::new(gc_core::EffectInstance::new("atkinson"))),
        );
        let fx_id = fx.id;
        doc.layers = vec![pic, fx];

        assert!(
            own_content(&doc, fx_id).is_none(),
            "an effect layer: the result after it"
        );
        assert!(!shows_own(&doc.layers, fx_id));
        let own = own_content(&doc, pic_id).expect("the photo");
        assert_eq!(own.opacity, 1.0, "at full opacity");
        let img = render(&doc, own);
        assert_eq!(img.get_pixel(1, 1)[3], 0, "transparent around the photo");
        assert_eq!(img.get_pixel(30, 25)[3], 0);
        assert_eq!(img.get_pixel(9, 7)[3], 255, "the photo where it is");
        // An effect on the photo: the photo with the effects up to it, alone.
        assert!(shows_own(&doc.layers, f1_id));
        let own = own_content(&doc, f1_id).expect("the photo with its first effect");
        assert_eq!(own.filters.len(), 1);
        let img = render(&doc, own);
        assert_eq!(img.get_pixel(1, 1)[3], 0);
        assert_eq!(img.get_pixel(9, 7)[3], 255);
    }
}
