#![allow(dead_code)]
use gc_algos::EffectSettings;
use gc_core::Image;
use gc_palette::find_builtin;
use image::Rgba;

/// Детермінована фікстура: горизонтальний градієнт яскравості × вертикальний відтінок,
/// коло, змінна альфа в кутку.
pub fn fixture(w: u32, h: u32) -> Image {
    Image::from_fn(w, h, |x, y| {
        let t = x as f32 / (w - 1) as f32;
        let u = y as f32 / (h - 1) as f32;
        // HSV: відтінок по вертикалі, яскравість по горизонталі, насиченість 0.75.
        let ch = |n: f32| {
            let k = (n + u * 6.0) % 6.0;
            t - t * 0.75 * k.min(4.0 - k).clamp(0.0, 1.0)
        };
        let (dx, dy) = (x as f32 - w as f32 * 0.6, y as f32 - h as f32 * 0.4);
        let inside = dx * dx + dy * dy < (w.min(h) as f32 * 0.2).powi(2);
        let rgb = if inside {
            [0.95, 0.9, 0.3]
        } else {
            [ch(5.0), ch(3.0), ch(1.0)]
        };
        let a = if x < 4 && y < 4 { 128 } else { 255 };
        Rgba([
            (rgb[0] * 255.0) as u8,
            (rgb[1] * 255.0) as u8,
            (rgb[2] * 255.0) as u8,
            a,
        ])
    })
}

pub fn settings() -> EffectSettings {
    EffectSettings {
        palette: find_builtin("8 Primaries").unwrap().clone(),
        ..Default::default()
    }
}
