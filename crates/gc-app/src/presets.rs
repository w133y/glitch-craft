//! Вбудовані пресети: готові стеки шарів. Назви й описи — у перекладах (`preset-<key>`,
//! `pdesc-<key>`). Усі палітри — власні з gc-palette.
use crate::state::default_params;
use gc_core::{BlendMode, EffectInstance, Layer, LayerKind, ParamValue};

pub struct BuiltinPreset {
    pub key: &'static str,
    pub layers: fn() -> Vec<Layer>,
}

fn fx(algo: &str, palette: &str, f: impl FnOnce(&mut EffectInstance)) -> Layer {
    let mut e = EffectInstance::new(algo);
    e.params = default_params(algo);
    e.palette = gc_palette::find_builtin(palette)
        .unwrap_or_else(|| panic!("palette {palette}"))
        .clone();
    f(&mut e);
    let name = gc_algos::get(algo).map_or(algo, |x| x.meta().name);
    Layer::new(0, name, LayerKind::Effect(Box::new(e)))
}

fn set(e: &mut EffectInstance, k: &str, v: impl Into<ParamValue>) {
    e.params.0.insert(k.into(), v.into());
}

fn blended(mut l: Layer, blend: BlendMode, opacity: f32) -> Layer {
    l.blend = blend;
    l.opacity = opacity;
    l
}

fn contrast(e: &mut EffectInstance, c: f32, sat: f32) {
    e.pre.enabled = true;
    e.pre.contrast = c;
    e.pre.saturation = sat;
}

pub const BUILTIN: &[BuiltinPreset] = &[
    BuiltinPreset {
        key: "pocket-lcd",
        layers: || {
            vec![fx("atkinson", "Pea LCD", |e| {
                e.dpi_scale = 3;
                contrast(e, 120.0, 100.0);
            })]
        },
    },
    BuiltinPreset {
        key: "classic-1bit",
        layers: || {
            vec![fx("atkinson", "1-Bit", |e| {
                e.dpi_scale = 2;
                contrast(e, 115.0, 100.0);
            })]
        },
    },
    BuiltinPreset {
        key: "newsprint",
        layers: || {
            vec![fx("halftone", "Newsprint", |e| {
                set(e, "mode", "grayscale");
                set(e, "cellSize", 6.0);
                contrast(e, 125.0, 100.0);
                e.pre.brightness = 72.0;
            })]
        },
    },
    BuiltinPreset {
        key: "riso",
        layers: || {
            vec![
                fx("halftone", "Riso Pink Blue", |e| {
                    set(e, "cellSize", 9.0);
                    e.post.jpeg.enabled = false;
                }),
                blended(
                    fx("stippling", "Riso Pink Blue", |e| set(e, "dotDensity", 3.0)),
                    BlendMode::Multiply,
                    0.35,
                ),
            ]
        },
    },
    BuiltinPreset {
        key: "vhs",
        layers: || {
            vec![fx("atkinson-vhs", "16 Classic", |e| {
                set(e, "lineCount", 6.0);
                e.dpi_scale = 2;
                e.post.chromatic.enabled = true;
                e.post.chromatic.max_displace = 4.0;
                e.post.jpeg.enabled = true;
                e.post.jpeg.interlace = 35.0;
                e.post.jpeg.scanline_offset = 20.0;
            })]
        },
    },
    BuiltinPreset {
        key: "synthwave",
        layers: || {
            vec![fx("bayer-matrix", "Synthwave", |e| {
                e.dpi_scale = 2;
                contrast(e, 125.0, 140.0);
                e.post.glow.enabled = true;
                e.post.glow.intensity = 350.0;
                e.post.glow.radius = 18.0;
            })]
        },
    },
    BuiltinPreset {
        key: "terminal",
        layers: || {
            vec![fx("modulated-diffuse-y", "Green Phosphor", |e| {
                e.dpi_scale = 2;
                contrast(e, 130.0, 100.0);
                e.post.glow.enabled = true;
                e.post.glow.intensity = 250.0;
                e.post.glow.radius = 10.0;
            })]
        },
    },
    BuiltinPreset {
        key: "blueprint",
        layers: || {
            vec![fx("crosshatch", "Blueprint", |e| {
                set(e, "lineSpacing", 2.0);
                contrast(e, 120.0, 100.0);
            })]
        },
    },
    BuiltinPreset {
        key: "pop-art",
        layers: || {
            vec![fx("pop-tone", "CMYK", |e| {
                set(e, "density", 70.0);
                contrast(e, 115.0, 160.0);
            })]
        },
    },
    BuiltinPreset {
        key: "data-glitch",
        layers: || {
            vec![fx("glitch", "16 Classic", |e| {
                e.dpi_scale = 2;
                e.post.chromatic.enabled = true;
                e.post.chromatic.max_displace = 3.0;
                e.post.jpeg.enabled = true;
                e.post.jpeg.block_shift = 6.0;
                e.post.jpeg.block_scramble = 2.0;
                e.post.jpeg.channel_swap = 15.0;
            })]
        },
    },
    BuiltinPreset {
        key: "topo-map",
        layers: || vec![fx("topography", "Sepia Print", |_| {})],
    },
    BuiltinPreset {
        key: "low-poly",
        layers: || {
            vec![fx("low-poly", "16 Classic", |e| {
                e.color_depth = 256;
                contrast(e, 110.0, 120.0);
            })]
        },
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use gc_core::{Document, Image};

    #[test]
    fn builtin_presets_are_valid_and_render() {
        assert!(BUILTIN.len() >= 10);
        let t = crate::i18n::I18n::new(crate::i18n::Lang::Uk);
        let src = Image::from_fn(64, 48, |x, y| {
            image::Rgba([(x * 4) as u8, (y * 5) as u8, 128, 255])
        });
        for p in BUILTIN {
            for k in [format!("preset-{}", p.key), format!("pdesc-{}", p.key)] {
                assert_ne!(t.tr(&k), k, "missing {k}");
            }
            let mut layers = (p.layers)();
            let before = layers.clone();
            let w = gc_algos::sanitize_layers(&mut layers);
            assert!(w.is_empty(), "{}: {w:?}", p.key);
            assert_eq!(layers, before, "{}: params out of range", p.key);
            let mut doc = Document::new(src.clone());
            doc.layers = layers;
            let r = gc_algos::Renderer::new(1 << 24).render(&doc);
            assert!(r.errors.is_empty(), "{}: {:?}", p.key, r.errors);
        }
    }
}
