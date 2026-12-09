use crate::{Effect, EffectCtx, util};
use gc_core::{Image, ParamMap, params::sanitize};
use gc_palette::{Palette, find_builtin};

#[derive(Clone, Debug)]
pub struct EffectSettings {
    pub palette: Palette,
    /// How many palette colours to use, 2–256.
    pub color_depth: usize,
    /// "Pixel" size, 1–16.
    pub dpi_scale: u32,
    /// Brightness shift before the effect, −1…1.
    pub lum_threshold: f32,
    pub seed: u64,
    /// Animation cycle phase 0…1.
    pub phase: f32,
}

impl Default for EffectSettings {
    fn default() -> Self {
        Self {
            palette: find_builtin("1-Bit").expect("built-in").clone(),
            color_depth: 256,
            dpi_scale: 1,
            lum_threshold: 0.0,
            seed: 0,
            phase: 0.0,
        }
    }
}

pub fn run(effect: &dyn Effect, src: &Image, s: &EffectSettings, params: &ParamMap) -> Image {
    run_with(effect, src, s, params, None)
}

/// Like `run`, but with the accelerator for the effect's expensive parts.
pub fn run_with(
    effect: &dyn Effect,
    src: &Image,
    s: &EffectSettings,
    params: &ParamMap,
    accel: Option<&dyn crate::Accel>,
) -> Image {
    let m = effect.meta();
    let p = sanitize(m.controls, params);
    let pal = if m.features.depth {
        s.palette.reduced(s.color_depth.clamp(2, 256))
    } else {
        s.palette.clone()
    };
    let scale = if m.features.dpi {
        s.dpi_scale.clamp(1, 16)
    } else {
        1
    };
    let mut work = if scale > 1 {
        util::downscale_box(src, scale)
    } else {
        src.clone()
    };
    if m.features.lum && s.lum_threshold != 0.0 {
        util::shift_luma(&mut work, s.lum_threshold.clamp(-1.0, 1.0));
    }
    let out = effect.apply(
        &work,
        &EffectCtx {
            palette: &pal,
            seed: s.seed,
            phase: s.phase,
            accel,
        },
        &p,
    );
    if scale > 1 {
        util::upscale_nearest(&out, src.width(), src.height(), scale)
    } else {
        out
    }
}
