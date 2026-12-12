//! Layer panel thumbnails: "the image after the layer" (a background thread, by document generation)
//! and the mask. While the user drags something, new ones are not requested — the last ready ones are shown.
use crate::Shell;
use eframe::egui::{self, TextureHandle, TextureOptions};
use gc_core::LayerId;
use std::sync::Arc;

impl Shell {
    /// A thumbnail of the accumulated image after layer `id` of the active document.
    /// `size_px` — size in physical pixels; `interacting` — do not request a new one.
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
            if let Some(layers) = t.doc.upto_layers(id) {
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
