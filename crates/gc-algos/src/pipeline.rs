use crate::{Effect, EffectCtx, util};
use gc_core::{Image, ParamMap, params, params::sanitize};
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
    /// How many times larger the source is than the image the settings were made for
    /// (high-quality export re-renders at the export size); 1 — as is.
    pub res_scale: f32,
    /// Edits of single particles (see [`gc_core::Objects`]).
    pub objects: gc_core::Objects,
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
            res_scale: 1.0,
            objects: gc_core::Objects::default(),
        }
    }
}

/// The parameters as the effect sees them (sanitized, sized for the work image), how many
/// times the work image is reduced, and the effect's own scale.
fn prepared(effect: &dyn Effect, s: &EffectSettings, params: &ParamMap) -> (ParamMap, u32, f32) {
    let m = effect.meta();
    let mut p = sanitize(m.controls, params);
    let res = if s.res_scale.is_finite() && s.res_scale > 0.0 {
        s.res_scale
    } else {
        1.0
    };
    let dpi = if m.features.dpi {
        s.dpi_scale.clamp(1, gc_core::MAX_PIXEL)
    } else {
        1
    };
    // A "pixel" of several pixels grows with the image, so the effect itself sees
    // about the same picture; a 1-pixel effect works on the larger image.
    let scale = if dpi > 1 {
        ((dpi as f32 * res).round() as u32).max(1)
    } else {
        1
    };
    let k = res * dpi as f32 / scale as f32;
    params::rescale(m.controls, &mut p, k as f64);
    (p, scale, k)
}

/// The cell the effect draws in on the full-size image (its symbols, blocks, or "pixels" of
/// several pixels), on a grid from the top left corner; `None` — single pixels.
pub fn cell_size(effect: &dyn Effect, s: &EffectSettings, params: &ParamMap) -> Option<(u32, u32)> {
    let (p, scale, _) = prepared(effect, s, params);
    let (w, h) = effect.cell(&p).unwrap_or((1, 1));
    let (w, h) = (w.max(1) * scale, h.max(1) * scale);
    (w > 1 || h > 1).then_some((w, h))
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
    run_probed(effect, src, s, params, accel, None)
}

/// Like `run_with`, noting where each particle was drawn into `probe`.
pub fn run_probed(
    effect: &dyn Effect,
    src: &Image,
    s: &EffectSettings,
    params: &ParamMap,
    accel: Option<&dyn crate::Accel>,
    probe: Option<&std::sync::Mutex<Vec<crate::ObjHit>>>,
) -> Image {
    let (p, scale, k) = prepared(effect, s, params);
    let m = effect.meta();
    let pal = if m.features.depth {
        s.palette.reduced(s.color_depth.clamp(2, 256))
    } else {
        s.palette.clone()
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
            scale: k,
            objects: (!s.objects.is_off()).then_some(&s.objects),
            probe,
        },
        &p,
    );
    if scale > 1 {
        // The effect drew on a smaller copy: its objects are noted in that copy's pixels.
        if let Some(pr) = probe
            && let Ok(mut v) = pr.lock()
        {
            let f = scale as f32;
            for o in v.iter_mut() {
                (o.x, o.y, o.r, o.hw, o.hh) = (o.x * f, o.y * f, o.r * f, o.hw * f, o.hh * f);
            }
        }
        util::upscale_nearest(&out, src.width(), src.height(), scale)
    } else {
        out
    }
}
