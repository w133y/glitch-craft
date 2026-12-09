//! Built-in presets: ready-made layer stacks. Names and descriptions are in the translations (`preset-<key>`,
//! `pdesc-<key>`). All palettes are our own from gc-palette.
use crate::state::default_params;
use crate::ui::falloff::LensTool;
use gc_core::{
    Adjustments, BlendMode, Curve, CurvePreset, Curves, EffectInstance, Falloff, Layer, LayerKind,
    ParamValue,
};
use gc_palette::Rgb;

/// A preset gallery category.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PresetCat {
    Photo,
    Video,
    Print,
    Abstract,
    Ascii,
}

impl PresetCat {
    pub const ALL: [PresetCat; 5] = [
        PresetCat::Photo,
        PresetCat::Video,
        PresetCat::Print,
        PresetCat::Abstract,
        PresetCat::Ascii,
    ];

    /// The name translation key.
    pub fn key(self) -> &'static str {
        match self {
            PresetCat::Photo => "pcat-photo",
            PresetCat::Video => "pcat-video",
            PresetCat::Print => "pcat-print",
            PresetCat::Abstract => "pcat-abstract",
            PresetCat::Ascii => "pcat-ascii",
        }
    }
}

pub struct BuiltinPreset {
    pub key: &'static str,
    pub cat: PresetCat,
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

/// An adjustment layer.
fn adj(name: &str, f: impl FnOnce(&mut Adjustments)) -> Layer {
    let mut a = Adjustments::default();
    f(&mut a);
    Layer::new(0, name, LayerKind::Adjustment(a))
}

/// A lens layer (an adjustment with a blend); `f` refines the adjustment and blend.
fn lens(tool: LensTool, name: &str, f: impl FnOnce(&mut Adjustments, &mut Falloff)) -> Layer {
    let (mut a, mut fo) = tool.layer();
    f(&mut a, &mut fo);
    let mut l = Layer::new(0, name, LayerKind::Adjustment(a));
    l.falloff = Some(fo);
    l
}

fn curve(pts: &[[f32; 2]]) -> Curve {
    Curve(pts.to_vec())
}

/// A warm (`k > 0`) or cool (`k < 0`) shift with the R and B curves.
fn warm_curves(k: f32) -> Curves {
    Curves {
        r: curve(&[[0.0, 0.0], [0.5, 0.5 + k], [1.0, 1.0]]),
        b: curve(&[[0.0, 0.0], [0.5, 0.5 - k], [1.0, 1.0 - k.max(0.0)]]),
        ..Curves::default()
    }
}

fn contrast(e: &mut EffectInstance, c: f32, sat: f32) {
    e.pre.enabled = true;
    e.pre.contrast = c;
    e.pre.saturation = sat;
}

pub const BUILTIN: &[BuiltinPreset] = &[
    BuiltinPreset {
        key: "pocket-lcd",
        cat: PresetCat::Video,
        layers: || {
            vec![fx("atkinson", "Pea LCD", |e| {
                e.dpi_scale = 3;
                contrast(e, 120.0, 100.0);
            })]
        },
    },
    BuiltinPreset {
        key: "classic-1bit",
        cat: PresetCat::Photo,
        layers: || {
            vec![fx("atkinson", "1-Bit", |e| {
                e.dpi_scale = 2;
                contrast(e, 115.0, 100.0);
            })]
        },
    },
    BuiltinPreset {
        key: "newsprint",
        cat: PresetCat::Print,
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
        cat: PresetCat::Print,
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
        cat: PresetCat::Video,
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
        cat: PresetCat::Abstract,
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
        cat: PresetCat::Video,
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
        cat: PresetCat::Print,
        layers: || {
            vec![fx("crosshatch", "Blueprint", |e| {
                set(e, "lineSpacing", 2.0);
                contrast(e, 120.0, 100.0);
            })]
        },
    },
    BuiltinPreset {
        key: "pop-art",
        cat: PresetCat::Photo,
        layers: || {
            vec![fx("pop-tone", "CMYK", |e| {
                set(e, "density", 70.0);
                contrast(e, 115.0, 160.0);
            })]
        },
    },
    BuiltinPreset {
        key: "data-glitch",
        cat: PresetCat::Video,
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
        cat: PresetCat::Abstract,
        layers: || vec![fx("topography", "Sepia Print", |_| {})],
    },
    BuiltinPreset {
        key: "low-poly",
        cat: PresetCat::Abstract,
        layers: || {
            vec![fx("low-poly", "16 Classic", |e| {
                e.color_depth = 256;
                contrast(e, 110.0, 120.0);
            })]
        },
    },
    // ---------- Photo and social media ----------
    BuiltinPreset {
        key: "film-fade",
        cat: PresetCat::Photo,
        layers: || {
            vec![
                adj("Film tone", |a| {
                    a.curves = Curves::preset(CurvePreset::FadedFilm);
                    a.saturation = 85.0;
                }),
                blended(fx("noise", "Gray 4", |_| {}), BlendMode::Overlay, 0.12),
                lens(LensTool::Vignette, "Vignette", |a, _| a.brightness = 60.0),
            ]
        },
    },
    BuiltinPreset {
        key: "golden-hour",
        cat: PresetCat::Photo,
        layers: || {
            vec![
                adj("Warm tone", |a| {
                    a.curves = warm_curves(0.1);
                    a.contrast = 108.0;
                    a.saturation = 115.0;
                }),
                lens(LensTool::ColorGradient, "Sun gradient", |_, f| {
                    f.color.stops = vec![(0.0, Rgb(255, 160, 60)), (1.0, Rgb(150, 70, 120))];
                    f.color.blend = BlendMode::Overlay;
                    f.color.opacity = 70.0;
                }),
                blended(
                    fx("bayer-matrix", "Sunset Strip", |e| e.dpi_scale = 2),
                    BlendMode::SoftLight,
                    0.25,
                ),
            ]
        },
    },
    BuiltinPreset {
        key: "teal-orange",
        cat: PresetCat::Photo,
        layers: || {
            vec![
                adj("Cinema grade", |a| {
                    a.contrast = 112.0;
                    a.curves = Curves {
                        r: curve(&[[0.0, 0.0], [0.3, 0.25], [0.75, 0.82], [1.0, 1.0]]),
                        b: curve(&[[0.0, 0.1], [0.35, 0.4], [0.75, 0.7], [1.0, 0.9]]),
                        ..Curves::default()
                    };
                }),
                blended(
                    fx("floyd-steinberg", "Teal & Orange", |_| {}),
                    BlendMode::Overlay,
                    0.3,
                ),
                lens(LensTool::Vignette, "Vignette", |_, _| {}),
            ]
        },
    },
    BuiltinPreset {
        key: "dream-glow",
        cat: PresetCat::Photo,
        layers: || {
            vec![
                blended(
                    adj("Soft light", |a| {
                        a.blur = 90.0;
                        a.brightness = 115.0;
                    }),
                    BlendMode::Screen,
                    0.55,
                ),
                adj("Faded", |a| {
                    a.curves = Curves::preset(CurvePreset::FadedFilm)
                }),
                blended(
                    fx("orb-diffuse", "Cotton Candy", |_| {}),
                    BlendMode::SoftLight,
                    0.3,
                ),
            ]
        },
    },
    BuiltinPreset {
        key: "noir",
        cat: PresetCat::Photo,
        layers: || {
            vec![
                adj("Noir tone", |a| {
                    a.grayscale = true;
                    a.contrast = 135.0;
                    a.curves = Curves::preset(CurvePreset::SContrast);
                }),
                blended(fx("stucki", "Gray 4", |_| {}), BlendMode::Normal, 0.45),
                lens(LensTool::SpotLight, "Spotlight", |_, _| {}),
                lens(LensTool::Vignette, "Vignette", |a, _| a.brightness = 35.0),
            ]
        },
    },
    // ---------- Video ----------
    BuiltinPreset {
        key: "crt-monitor",
        cat: PresetCat::Video,
        layers: || {
            vec![
                fx("bayer-void", "Night Drive", |e| {
                    e.dpi_scale = 2;
                    e.post.glow.enabled = true;
                    e.post.glow.intensity = 300.0;
                    e.post.glow.radius = 14.0;
                }),
                blended(
                    fx("wave", "1-Bit", |e| set(e, "frequency", 20.0)),
                    BlendMode::Multiply,
                    0.3,
                ),
                lens(LensTool::Vignette, "Vignette", |_, _| {}),
            ]
        },
    },
    BuiltinPreset {
        key: "tape-rewind",
        cat: PresetCat::Video,
        layers: || {
            vec![
                adj("Washed tape", |a| {
                    a.curves = Curves::preset(CurvePreset::FadedFilm);
                    a.saturation = 120.0;
                }),
                fx("artifact-modulation-glitch", "VHS Bleed", |e| {
                    e.dpi_scale = 2;
                    e.post.chromatic.enabled = true;
                    e.post.chromatic.max_displace = 5.0;
                    e.post.jpeg.enabled = true;
                    e.post.jpeg.interlace = 45.0;
                    e.post.jpeg.scanline_offset = 30.0;
                }),
                lens(LensTool::SoftEdges, "Soft edges", |_, _| {}),
            ]
        },
    },
    BuiltinPreset {
        key: "datamosh-burst",
        cat: PresetCat::Video,
        layers: || {
            vec![
                fx("glitch", "Datamosh", |e| {
                    e.post.jpeg.enabled = true;
                    e.post.jpeg.block_shift = 10.0;
                    e.post.jpeg.block_scramble = 6.0;
                }),
                blended(
                    fx("uniform-modulation-x", "Corrupted", |_| {}),
                    BlendMode::Difference,
                    0.35,
                ),
            ]
        },
    },
    BuiltinPreset {
        key: "night-vision",
        cat: PresetCat::Video,
        layers: || {
            vec![
                adj("Gain", |a| {
                    a.grayscale = true;
                    a.brightness = 125.0;
                    a.gamma = 120.0;
                }),
                fx("random-ordered", "Green Phosphor", |e| {
                    e.dpi_scale = 2;
                    e.post.glow.enabled = true;
                    e.post.glow.intensity = 280.0;
                    e.post.glow.radius = 12.0;
                }),
                lens(LensTool::Vignette, "Scope", |a, f| {
                    a.brightness = 15.0;
                    f.radius = 0.42;
                    f.spread = 25.0;
                }),
            ]
        },
    },
    BuiltinPreset {
        key: "cctv",
        cat: PresetCat::Video,
        layers: || {
            vec![
                adj("Cheap lens", |a| {
                    a.grayscale = true;
                    a.contrast = 115.0;
                    a.blur = 8.0;
                }),
                fx("random-ordered", "Gray 8", |e| {
                    e.dpi_scale = 2;
                    e.post.jpeg.enabled = true;
                    e.post.jpeg.quality = 35.0;
                }),
                blended(
                    fx("wave", "1-Bit", |e| set(e, "frequency", 16.0)),
                    BlendMode::Multiply,
                    0.2,
                ),
                lens(LensTool::Vignette, "Vignette", |_, _| {}),
            ]
        },
    },
    // ---------- Print ----------
    BuiltinPreset {
        key: "zine-copy",
        cat: PresetCat::Print,
        layers: || {
            vec![
                adj("Copier", |a| {
                    a.grayscale = true;
                    a.contrast = 160.0;
                    a.sharpen = 40.0;
                }),
                fx("atkinson", "Paper & Ink", |e| e.dpi_scale = 2),
                blended(
                    fx("noise", "Paper & Ink", |_| {}),
                    BlendMode::Multiply,
                    0.15,
                ),
            ]
        },
    },
    BuiltinPreset {
        key: "two-ink-riso",
        cat: PresetCat::Print,
        layers: || {
            vec![
                fx("halftone", "Riso Fluo", |e| {
                    set(e, "cellSize", 8.0);
                    e.post.chromatic.enabled = true;
                    e.post.chromatic.max_displace = 3.0;
                }),
                blended(
                    fx("bit-tone", "Riso Pink Blue", |_| {}),
                    BlendMode::Multiply,
                    0.45,
                ),
            ]
        },
    },
    BuiltinPreset {
        key: "engraving",
        cat: PresetCat::Print,
        layers: || {
            vec![
                fx("crosshatch", "Sepia Print", |e| contrast(e, 120.0, 100.0)),
                blended(
                    fx("diagonal", "Sepia Print", |_| {}),
                    BlendMode::Multiply,
                    0.4,
                ),
            ]
        },
    },
    BuiltinPreset {
        key: "comic-panel",
        cat: PresetCat::Print,
        layers: || {
            vec![
                adj("Punchy", |a| {
                    a.saturation = 140.0;
                    a.contrast = 115.0;
                }),
                fx("pop-tone", "CMYK", |e| set(e, "density", 85.0)),
                blended(fx("diagonal", "1-Bit", |_| {}), BlendMode::Multiply, 0.25),
            ]
        },
    },
    BuiltinPreset {
        key: "screenprint",
        cat: PresetCat::Print,
        layers: || {
            vec![
                fx("color-separation", "Plum & Peach", |e| {
                    contrast(e, 130.0, 100.0)
                }),
                blended(
                    fx("print-pattern", "Plum & Peach", |_| {}),
                    BlendMode::Multiply,
                    0.4,
                ),
                adj("Ink fade", |a| {
                    a.curves = Curves::preset(CurvePreset::FadedFilm)
                }),
            ]
        },
    },
    // ---------- Wallpapers and abstractions ----------
    BuiltinPreset {
        key: "neon-contours",
        cat: PresetCat::Abstract,
        layers: || {
            vec![
                adj("Contrast", |a| {
                    a.curves = Curves::preset(CurvePreset::SContrast)
                }),
                fx("topography", "Laser Grid", |e| {
                    e.post.glow.enabled = true;
                    e.post.glow.intensity = 400.0;
                    e.post.glow.radius = 16.0;
                }),
            ]
        },
    },
    BuiltinPreset {
        key: "moire-dream",
        cat: PresetCat::Abstract,
        layers: || {
            vec![
                fx("sine-distort", "Ultraviolet", |_| {}),
                blended(
                    fx("radial-burst", "Hot Plasma", |_| {}),
                    BlendMode::Difference,
                    0.5,
                ),
            ]
        },
    },
    BuiltinPreset {
        key: "liquid-chrome",
        cat: PresetCat::Abstract,
        layers: || {
            vec![
                adj("Chrome curve", |a| {
                    a.grayscale = true;
                    a.blur = 20.0;
                    a.curves = Curves {
                        master: curve(&[
                            [0.0, 0.05],
                            [0.25, 0.9],
                            [0.5, 0.15],
                            [0.75, 0.95],
                            [1.0, 0.3],
                        ]),
                        ..Curves::default()
                    };
                }),
                blended(
                    fx("smooth-diffuse", "Steel", |_| {}),
                    BlendMode::Overlay,
                    0.5,
                ),
            ]
        },
    },
    BuiltinPreset {
        key: "honeycomb-glow",
        cat: PresetCat::Abstract,
        layers: || {
            vec![
                fx("beehive", "Honey", |e| contrast(e, 125.0, 100.0)),
                lens(LensTool::SpotLight, "Spotlight", |_, _| {}),
            ]
        },
    },
    BuiltinPreset {
        key: "aurora",
        cat: PresetCat::Abstract,
        layers: || {
            vec![
                fx("dotted-lines", "Arctic Night", |e| {
                    e.post.glow.enabled = true;
                    e.post.glow.intensity = 120.0;
                    e.post.glow.threshold = 50.0;
                }),
                lens(LensTool::ColorGradient, "Aurora", |_, f| {
                    f.color.stops = vec![
                        (0.0, Rgb(60, 255, 170)),
                        (0.5, Rgb(60, 120, 255)),
                        (1.0, Rgb(170, 60, 220)),
                    ];
                    f.color.blend = BlendMode::Color;
                    f.color.opacity = 75.0;
                }),
            ]
        },
    },
    // ---------- ASCII ----------
    BuiltinPreset {
        key: "green-code",
        cat: PresetCat::Ascii,
        layers: || {
            vec![fx("ascii", "Green Phosphor", |e| {
                set(e, "charset", "binary");
                set(e, "cellSize", 9.0);
                set(e, "contrast", 150.0);
                e.pre.enabled = true;
                e.pre.grayscale = true;
                e.pre.brightness = 115.0;
                set(e, "background", "black");
                e.post.glow.enabled = true;
                e.post.glow.intensity = 250.0;
                e.post.glow.radius = 10.0;
            })]
        },
    },
    BuiltinPreset {
        key: "ascii-print",
        cat: PresetCat::Ascii,
        layers: || {
            vec![
                adj("Contrast", |a| {
                    a.curves = Curves::preset(CurvePreset::SContrast)
                }),
                fx("ascii", "1-Bit", |e| {
                    set(e, "charset", "dense");
                    set(e, "cellSize", 9.0);
                    set(e, "color", "mono");
                    set(e, "background", "white");
                }),
            ]
        },
    },
    BuiltinPreset {
        key: "words-from-photo",
        cat: PresetCat::Ascii,
        layers: || {
            vec![fx("ascii", "16 Classic", |e| {
                set(e, "mode", "text");
                set(e, "text", "GLITCH CRAFT ");
                set(e, "cellSize", 14.0);
                set(e, "color", "image");
                set(e, "background", "dimmed");
                set(e, "threshold", 15.0);
            })]
        },
    },
    BuiltinPreset {
        key: "star-grid",
        cat: PresetCat::Ascii,
        layers: || {
            vec![
                adj("Vivid", |a| a.saturation = 130.0),
                fx("shape-grid", "16 Classic", |e| {
                    set(e, "symbol", "★");
                    set(e, "cellSize", 18.0);
                    set(e, "color", "image");
                    set(e, "background", "black");
                }),
            ]
        },
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use gc_core::{Document, Image};

    #[test]
    fn builtin_presets_are_valid_and_render() {
        assert!(BUILTIN.len() >= 36);
        let keys: std::collections::HashSet<_> = BUILTIN.iter().map(|p| p.key).collect();
        assert_eq!(keys.len(), BUILTIN.len(), "duplicate preset keys");
        for c in PresetCat::ALL {
            let n = BUILTIN.iter().filter(|p| p.cat == c).count();
            assert!(n >= 4, "{c:?}: {n}");
        }
        let t = crate::i18n::I18n::new(crate::i18n::Lang::Uk);
        let src = Image::from_fn(64, 48, |x, y| {
            image::Rgba([(x * 4) as u8, (y * 5) as u8, 128, 255])
        });
        for p in BUILTIN {
            for k in [
                format!("preset-{}", p.key),
                format!("pdesc-{}", p.key),
                p.cat.key().to_string(),
            ] {
                assert_ne!(t.tr(&k), k, "missing {k}");
            }
            let mut layers = (p.layers)();
            let before = layers.clone();
            let w = gc_algos::sanitize_layers(&mut layers);
            assert!(w.is_empty(), "{}: {w:?}", p.key);
            for (a, b) in layers.iter().zip(&before) {
                if a != b {
                    let j = |l: &Layer| serde_json::to_value(l).unwrap();
                    let (ja, jb) = (j(a), j(b));
                    let diff: Vec<String> = jb
                        .as_object()
                        .unwrap()
                        .iter()
                        .filter(|(k, v)| ja.get(*k) != Some(*v))
                        .map(|(k, v)| format!("{k}: {v} -> {}", ja[k]))
                        .collect();
                    panic!("{}: out of range in «{}»: {diff:?}", p.key, b.name);
                }
            }
            let mut doc = Document::new(src.clone());
            doc.layers = layers;
            let r = gc_algos::Renderer::new(1 << 24).render(&doc);
            assert!(r.errors.is_empty(), "{}: {:?}", p.key, r.errors);
        }
    }
}
