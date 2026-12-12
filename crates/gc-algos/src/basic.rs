use crate::{Category, Effect, EffectCtx, EffectMeta, Features, util};
use gc_core::{Image, ParamMap};

pub struct PaletteSnap;
pub struct Original;

static PALETTE_SNAP_META: EffectMeta = EffectMeta {
    id: "palette-snap",
    name: "Palette Snap",
    category: Category::Basic,
    description: "Every pixel simply takes the nearest palette colour, with no dithering.",
    features: Features {
        palette: true,
        depth: true,
        dpi: false,
        lum: false,
    },
    controls: &[],
};
static ORIGINAL_META: EffectMeta = EffectMeta {
    id: "none",
    name: "Original",
    category: Category::Basic,
    description: "No dithering; only pixel scale applies.",
    features: Features {
        palette: false,
        depth: false,
        dpi: true,
        lum: false,
    },
    controls: &[],
};

impl Effect for PaletteSnap {
    fn meta(&self) -> &EffectMeta {
        &PALETTE_SNAP_META
    }
    fn apply(&self, img: &Image, ctx: &EffectCtx, _p: &ParamMap) -> Image {
        util::map_palette(img, ctx.palette, |_, _, c| c)
    }
}

impl Effect for Original {
    fn meta(&self) -> &EffectMeta {
        &ORIGINAL_META
    }
    fn apply(&self, img: &Image, _ctx: &EffectCtx, _p: &ParamMap) -> Image {
        img.clone()
    }
}
