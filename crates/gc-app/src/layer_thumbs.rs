//! Мініатюри панелі шарів: «зображення після шару» (фоновий потік, за поколінням документа)
//! і маска. Поки користувач щось тягне, нові не запитуються — показуються останні готові.
use crate::Shell;
use eframe::egui::{self, TextureHandle, TextureOptions};
use gc_core::LayerId;
use std::sync::Arc;

impl Shell {
    /// Мініатюра накопиченого зображення після шару `id` активного документа.
    /// `size_px` — розмір у фізичних пікселях; `interacting` — не запитувати нову.
    pub fn layer_thumb(
        &mut self,
        id: LayerId,
        size_px: [u32; 2],
        interacting: bool,
    ) -> Option<TextureHandle> {
        let t = self.tabs.get(self.active)?;
        // Кадри відтворення анімації не змінюють шарів — ключ за правками (і кадром відео).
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

    /// Мініатюра маски шару `id` (біле — ефект діє), або `None`, якщо маски немає.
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
