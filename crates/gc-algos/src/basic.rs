use crate::{Category, Effect, EffectCtx, EffectMeta, Features, util};
use gc_core::{Image, ParamMap};

pub struct ColorSeparation;
pub struct Original;

static COLOR_SEPARATION_META: EffectMeta = EffectMeta {
    id: "color-separation",
    name: "Color Separation",
    category: Category::Basic,
    description: "Pure quantization: each pixel becomes the nearest palette color.",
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

impl Effect for ColorSeparation {
    fn meta(&self) -> &EffectMeta {
        &COLOR_SEPARATION_META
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
