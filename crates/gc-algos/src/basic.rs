use crate::{Category, Effect, EffectCtx, EffectMeta, Features, tune, util};
use gc_core::params::{dropdown, slider};
use gc_core::{Image, ParamMap};
use gc_palette::Rgb;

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
    controls: &[
        dropdown("match", "Match", &["nearest", "tone"], "nearest"),
        tune::SHIFT,
        slider("mix", "Mix", 0.0, 100.0, 1.0, 100.0).tuning(),
    ],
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
    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let b = (p.num(tune::SHIFT.id) / 200.0) as f32;
        let mix = (p.num("mix") / 100.0) as f32;
        let by_tone = p.text("match") == "tone";
        if b == 0.0 && mix == 1.0 && !by_tone {
            return util::map_palette(img, ctx.palette, |_, _, c| c);
        }
        let tones: Vec<(f32, Rgb)> = ctx.palette.colors.iter().map(|c| (c.luma(), *c)).collect();
        util::map_pixels(img, |_, _, c| {
            let s = c.map(|v| v + b);
            let to = if by_tone {
                let l = util::luma(s);
                tones
                    .iter()
                    .min_by(|a, b| (a.0 - l).abs().total_cmp(&(b.0 - l).abs()))
                    .map_or(Rgb(0, 0, 0), |t| t.1)
            } else {
                ctx.palette.nearest(s)
            };
            if mix == 1.0 {
                return to;
            }
            let to = to.to_f32();
            let v = [0, 1, 2]
                .map(|k| ((c[k] + (to[k] - c[k]) * mix).clamp(0.0, 1.0) * 255.0).round() as u8);
            Rgb(v[0], v[1], v[2])
        })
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
