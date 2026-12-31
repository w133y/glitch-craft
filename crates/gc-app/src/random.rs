//! "🎲 Random": random effect parameters within sensible bounds and random styles of several layers.
use crate::state::default_params;
use gc_core::{
    BlendMode, ControlDef, EffectInstance, Layer, LayerKind, ParamValue, params::Control,
};

/// A simple deterministic generator (splitmix64).
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// 0 ≤ x < 1.
    pub fn f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }

    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n.max(1) as u64) as usize
    }

    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }

    pub fn chance(&mut self, p: f64) -> bool {
        self.f64() < p
    }
}

/// A new seed from the time.
pub fn fresh_seed() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1, |d| d.as_nanos() as u64)
}

/// A random control value: numbers — within the middle 80 % of the range (extreme values are rarely
/// good), with the control's step. Text and files (phrase, font) are left alone — `None`.
///
/// Fine settings stay as they are more often than not, and never go far.
fn value(c: &ControlDef, rng: &mut Rng) -> Option<ParamValue> {
    if c.tuning && rng.chance(0.6) {
        return Some(c.default_value());
    }
    Some(match c.control {
        Control::Slider {
            min,
            max,
            step,
            default,
        } if c.tuning => {
            let v = default + (rng.f64() - 0.5) * 0.3 * (max - min);
            let v = if step > 0.0 {
                (v / step).round() * step
            } else {
                v
            };
            ParamValue::Num(v.clamp(min, max))
        }
        Control::Slider { min, max, step, .. } => {
            let v = min + (0.1 + 0.8 * rng.f64()) * (max - min);
            let v = if step > 0.0 {
                (min + ((v - min) / step).round() * step).clamp(min, max)
            } else {
                v
            };
            ParamValue::Num(v)
        }
        Control::Toggle { .. } => ParamValue::Bool(rng.chance(0.5)),
        Control::Dropdown { options, .. } => ParamValue::Text((*rng.pick(options)).into()),
        Control::Dial { .. } => ParamValue::Num((rng.f64() * 360.0).round()),
        Control::Text { .. } | Control::File { .. } | Control::Bands { .. } => return None,
    })
}

/// Random parameters, palette, pixel size and seed of an effect (adjustments and post-processing unchanged).
pub fn randomize_effect(e: &mut EffectInstance, rng: &mut Rng) {
    if let Some(fx) = gc_algos::get(&e.algo_id) {
        for c in fx.meta().controls {
            if let Some(v) = value(c, rng) {
                e.params.0.insert(c.id.into(), v);
            }
        }
        e.params = gc_core::params::sanitize(fx.meta().controls, &e.params);
    }
    e.palette = rng.pick(gc_palette::builtin()).clone();
    e.dpi_scale = *rng.pick(&[1, 1, 2, 2, 3]);
    e.seed = rng.next_u64() % 1_000_000;
}

/// Effects random styles are made of (they look good with any palette).
const BASES: &[&str] = &[
    "atkinson",
    "floyd-steinberg",
    "bayer-matrix",
    "halftone",
    "stippling",
    "crosshatch",
    "ben-day",
    "data-corruption",
    "tape-tracking",
    "line-diffusion",
    "low-poly",
    "topography",
];

const OVERLAYS: &[&str] = &[
    "bayer-matrix",
    "halftone",
    "stippling",
    "crosshatch",
    "data-corruption",
];

fn effect(algo: &str, rng: &mut Rng) -> Layer {
    let mut e = EffectInstance::new(algo);
    e.params = default_params(algo);
    randomize_effect(&mut e, rng);
    // Base parameters — closer to the defaults so the style does not fall apart.
    if rng.chance(0.5) {
        e.params = default_params(algo);
    }
    let name = gc_algos::get(algo).map_or(algo, |x| x.meta().name);
    Layer::new(0, name, LayerKind::Effect(Box::new(e)))
}

/// A random style of 2–4 layers: the main effect with colour preparation, sometimes a second
/// effect on top with a blend mode, and post-processing.
pub fn random_style(seed: u64) -> Vec<Layer> {
    let mut rng = Rng::new(seed);
    let mut base = effect(rng.pick(BASES), &mut rng);
    if let LayerKind::Effect(e) = &mut base.kind {
        e.pre.enabled = true;
        e.pre.contrast = 100.0 + (rng.f64() * 40.0) as f32;
        e.pre.saturation = 80.0 + (rng.f64() * 80.0) as f32;
        if rng.chance(0.35) {
            e.post.chromatic.enabled = true;
            e.post.chromatic.max_displace = 2.0 + (rng.f64() * 4.0) as f32;
        }
        if rng.chance(0.3) {
            e.post.glow.enabled = true;
            e.post.glow.intensity = 150.0 + (rng.f64() * 250.0) as f32;
            e.post.glow.radius = 6.0 + (rng.f64() * 14.0) as f32;
        }
    }
    let mut layers = vec![base];
    if rng.chance(0.6) {
        let mut top = effect(rng.pick(OVERLAYS), &mut rng);
        top.blend = *rng.pick(&[
            BlendMode::Multiply,
            BlendMode::Screen,
            BlendMode::Overlay,
            BlendMode::SoftLight,
        ]);
        top.opacity = 0.25 + (rng.f64() * 0.4) as f32;
        layers.push(top);
    }
    if rng.chance(0.4) {
        // Fields are evaluated in written order — the rng sequence is the same.
        let adj = gc_core::Adjustments {
            enabled: true,
            contrast: 105.0 + (rng.f64() * 30.0) as f32,
            hue: if rng.chance(0.3) {
                (rng.f64() * 360.0) as f32
            } else {
                0.0
            },
            ..Default::default()
        };
        layers.push(Layer::new(0, "Adjustment", LayerKind::Adjustment(adj)));
    }
    layers
}

/// Variation: new random parameters for all effects in the layers (recursively).
pub fn vary_layers(layers: &mut [Layer], rng: &mut Rng) {
    for l in layers {
        vary_layers(&mut l.filters, rng);
        match &mut l.kind {
            LayerKind::Effect(e) => randomize_effect(e, rng),
            LayerKind::Group { children, .. } => vary_layers(children, rng),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gc_core::{Document, Image};

    #[test]
    fn styles_are_deterministic_valid_and_render() {
        for name in BASES.iter().chain(OVERLAYS) {
            assert!(gc_algos::get(name).is_some(), "{name}");
        }
        let src = Image::from_fn(48, 32, |x, y| {
            image::Rgba([(x * 5) as u8, (y * 7) as u8, 90, 255])
        });
        for seed in 0..40 {
            let layers = random_style(seed);
            assert_eq!(layers, random_style(seed));
            assert!((1..=4).contains(&layers.len()));
            let mut checked = layers.clone();
            let w = gc_algos::sanitize_layers(&mut checked);
            assert!(w.is_empty(), "seed {seed}: {w:?}");
            assert_eq!(checked, layers, "seed {seed}: out of range");
            let mut doc = Document::new(src.clone());
            doc.layers = layers;
            let r = gc_algos::Renderer::new(1 << 24).render(&doc);
            assert!(r.errors.is_empty(), "seed {seed}: {:?}", r.errors);
        }
        assert_ne!(random_style(1), random_style(2));
    }

    #[test]
    fn randomized_params_stay_in_range() {
        let mut rng = Rng::new(7);
        for fx in gc_algos::all() {
            let mut e = EffectInstance::new(fx.meta().id);
            randomize_effect(&mut e, &mut rng);
            let clean = gc_core::params::sanitize(fx.meta().controls, &e.params);
            assert_eq!(clean, e.params, "{}", fx.meta().id);
        }
    }
}
