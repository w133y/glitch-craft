//! Accelerator (GPU) for the most expensive operations. Each method returns `None` if the operation
//! is not supported or failed — the caller then runs the CPU reference.
use gc_core::{Adjustments, BlendMode, Chromatic, EpsilonGlow, Image, Mask, Tint};
use gc_palette::Palette;

#[allow(unused_variables)]
pub trait Accel: Send + Sync {
    /// Knoll pattern dithering: 16 palette candidates per pixel, picked by `t[y·w+x]`.
    fn pattern_dither(&self, img: &Image, pal: &Palette, t: &[f32]) -> Option<Image> {
        None
    }
    fn mix(
        &self,
        acc: &Image,
        out: &Image,
        mode: BlendMode,
        opacity: f32,
        mask: Option<&Mask>,
    ) -> Option<Image> {
        None
    }
    fn adjust(&self, img: &Image, a: &Adjustments) -> Option<Image> {
        None
    }
    fn tint(&self, img: &Image, t: &Tint) -> Option<Image> {
        None
    }
    fn chromatic(&self, img: &Image, c: &Chromatic) -> Option<Image> {
        None
    }
    fn glow(&self, img: &Image, g: &EpsilonGlow) -> Option<Image> {
        None
    }
}
