//! Data for adjustments, post effects and blend modes (the computation is in `gc-algos`).
//! Values are stored in UI units (as on the sliders); `Default` is the identity transform.
use gc_palette::Rgb;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BlendMode {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    ColorDodge,
    ColorBurn,
    HardLight,
    SoftLight,
    Difference,
    Exclusion,
    Hue,
    Saturation,
    Color,
    Luminosity,
}

impl BlendMode {
    pub const ALL: [BlendMode; 16] = [
        Self::Normal,
        Self::Multiply,
        Self::Screen,
        Self::Overlay,
        Self::Darken,
        Self::Lighten,
        Self::ColorDodge,
        Self::ColorBurn,
        Self::HardLight,
        Self::SoftLight,
        Self::Difference,
        Self::Exclusion,
        Self::Hue,
        Self::Saturation,
        Self::Color,
        Self::Luminosity,
    ];
}

/// Image adjustments (before the effect — `pre`, after — `post.adjust`, or a separate layer).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Adjustments {
    pub enabled: bool,
    /// 0–200, 100 = unchanged.
    pub brightness: f32,
    /// 0–200, 100 = unchanged.
    pub contrast: f32,
    /// 0–200, 100 = unchanged.
    pub saturation: f32,
    /// 0–360°.
    pub hue: f32,
    /// 10–300, 100 = unchanged.
    pub gamma: f32,
    /// 0–100, 50 = unchanged.
    pub shadows: f32,
    pub midtones: f32,
    pub highlights: f32,
    /// 0–200 (σ = blur/10 px).
    pub blur: f32,
    /// 0–100.
    pub sharpen: f32,
    /// 0–100.
    pub denoise: f32,
    pub invert: bool,
    pub grayscale: bool,
    pub threshold: bool,
    /// 0–100.
    pub threshold_level: f32,
    /// 0–100.
    pub threshold_smoothing: f32,
    /// Curves (after the tone adjustments, before saturation). Identity ones are not written to the project.
    #[serde(skip_serializing_if = "crate::curves::Curves::is_identity")]
    pub curves: crate::curves::Curves,
}

impl Default for Adjustments {
    fn default() -> Self {
        Self {
            enabled: true,
            brightness: 100.0,
            contrast: 100.0,
            saturation: 100.0,
            hue: 0.0,
            gamma: 100.0,
            shadows: 50.0,
            midtones: 50.0,
            highlights: 50.0,
            blur: 0.0,
            sharpen: 0.0,
            denoise: 0.0,
            invert: false,
            grayscale: false,
            threshold: false,
            threshold_level: 50.0,
            threshold_smoothing: 0.0,
            curves: Default::default(),
        }
    }
}

impl Adjustments {
    /// Whether the transform is the identity (then it can be skipped).
    pub fn is_identity(&self) -> bool {
        !self.enabled
            || Self {
                enabled: true,
                curves: if self.curves.is_identity() {
                    Default::default()
                } else {
                    self.curves.clone()
                },
                ..self.clone()
            } == Self::default()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tint {
    pub enabled: bool,
    pub color: Rgb,
    pub blend: BlendMode,
    /// 0–100.
    pub opacity: f32,
}

impl Default for Tint {
    fn default() -> Self {
        Self {
            enabled: false,
            color: Rgb(255, 0, 255),
            blend: BlendMode::Color,
            opacity: 50.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Chromatic {
    pub enabled: bool,
    /// 0–20 px.
    pub max_displace: f32,
    /// 0–100, 50 = no shift.
    pub red: f32,
    pub green: f32,
    pub blue: f32,
}

impl Default for Chromatic {
    fn default() -> Self {
        Self {
            enabled: false,
            max_displace: 0.0,
            red: 50.0,
            green: 50.0,
            blue: 50.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct JpegGlitch {
    pub enabled: bool,
    /// 0–20 px.
    pub block_shift: f32,
    /// 0–20.
    pub block_scramble: f32,
    /// 0–100 %.
    pub channel_swap: f32,
    /// 0–100 %.
    pub interlace: f32,
    /// 0–100 %.
    pub scanline_offset: f32,
    /// 1–100, 100 = no re-encoding.
    pub quality: f32,
}

impl Default for JpegGlitch {
    fn default() -> Self {
        Self {
            enabled: false,
            block_shift: 0.0,
            block_scramble: 0.0,
            channel_swap: 0.0,
            interlace: 0.0,
            scanline_offset: 0.0,
            quality: 100.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EpsilonGlow {
    pub enabled: bool,
    /// 0–100.
    pub threshold: f32,
    /// 0–100.
    pub threshold_smoothing: f32,
    /// 1–200 px.
    pub radius: f32,
    pub radius_compensation: bool,
    /// 0–1000.
    pub intensity: f32,
    /// 25–400.
    pub aspect: f32,
    /// 0–360°.
    pub direction: f32,
    /// 10–50.
    pub falloff: f32,
    /// 0–100.
    pub epsilon: f32,
    /// 1–500.
    pub distance_scale: f32,
}

impl Default for EpsilonGlow {
    fn default() -> Self {
        Self {
            enabled: false,
            threshold: 25.0,
            threshold_smoothing: 25.0,
            radius: 25.0,
            radius_compensation: true,
            intensity: 500.0,
            aspect: 100.0,
            direction: 0.0,
            falloff: 10.0,
            epsilon: 50.0,
            distance_scale: 150.0,
        }
    }
}

/// Post-processing after the effect, in field order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PostFx {
    pub adjust: Adjustments,
    pub tint: Tint,
    pub chromatic: Chromatic,
    pub jpeg: JpegGlitch,
    pub glow: EpsilonGlow,
}

impl Default for PostFx {
    fn default() -> Self {
        Self {
            adjust: Adjustments {
                enabled: false,
                ..Adjustments::default()
            },
            tint: Tint::default(),
            chromatic: Chromatic::default(),
            jpeg: JpegGlitch::default(),
            glow: EpsilonGlow::default(),
        }
    }
}

fn cl(v: &mut f32, (lo, hi): (f32, f32), def: f32) {
    *v = if v.is_finite() { v.clamp(lo, hi) } else { def };
}

/// How far typed numbers go in the adjustments and post effects: well past the sliders, and
/// below zero where that means something (a negative contrast or saturation turns the picture
/// inside out, a negative glow darkens). The panels and loaded files keep to the same ends.
pub mod reach {
    type R = (f32, f32);
    pub const PERCENT: R = (-1000.0, 1000.0);
    /// Shares of a whole: rows, blocks.
    pub const SHARE: R = (0.0, 100.0);
    pub const ANGLE: R = (-36000.0, 36000.0);
    pub const GAMMA: R = (1.0, 1000.0);
    pub const BLUR: R = (0.0, 2000.0);
    /// A soft border: zero is a hard one already.
    pub const SOFT: R = (0.0, 1000.0);
    /// Shifts in pixels.
    pub const SHIFT: R = (-2000.0, 2000.0);
    pub const QUALITY: R = (1.0, 100.0);
    pub const GLOW_RADIUS: R = (1.0, 2000.0);
    pub const GLOW_INTENSITY: R = (-10000.0, 10000.0);
    pub const GLOW_ASPECT: R = (5.0, 2000.0);
    pub const GLOW_FALLOFF: R = (1.0, 200.0);
    pub const GLOW_EPSILON: R = (0.0, 10000.0);
    pub const GLOW_DISTANCE: R = (1.0, 10000.0);
}

impl Adjustments {
    /// Clamp the values to the UI bounds (NaN → the default value).
    pub fn clamp(&mut self) {
        cl(&mut self.brightness, reach::PERCENT, 100.0);
        cl(&mut self.contrast, reach::PERCENT, 100.0);
        cl(&mut self.saturation, reach::PERCENT, 100.0);
        cl(&mut self.hue, reach::ANGLE, 0.0);
        cl(&mut self.gamma, reach::GAMMA, 100.0);
        cl(&mut self.shadows, reach::PERCENT, 50.0);
        cl(&mut self.midtones, reach::PERCENT, 50.0);
        cl(&mut self.highlights, reach::PERCENT, 50.0);
        cl(&mut self.blur, reach::BLUR, 0.0);
        cl(&mut self.sharpen, reach::PERCENT, 0.0);
        cl(&mut self.denoise, reach::SHARE, 0.0);
        cl(&mut self.threshold_level, reach::PERCENT, 50.0);
        cl(&mut self.threshold_smoothing, reach::SOFT, 0.0);
        self.curves.clamp();
    }
}

impl PostFx {
    pub fn clamp(&mut self) {
        self.adjust.clamp();
        cl(&mut self.tint.opacity, reach::PERCENT, 50.0);
        let c = &mut self.chromatic;
        cl(&mut c.max_displace, reach::SHIFT, 0.0);
        for v in [&mut c.red, &mut c.green, &mut c.blue] {
            cl(v, reach::PERCENT, 50.0);
        }
        let j = &mut self.jpeg;
        cl(&mut j.block_shift, reach::SHIFT, 0.0);
        cl(&mut j.block_scramble, reach::SHARE, 0.0);
        cl(&mut j.channel_swap, reach::SHARE, 0.0);
        cl(&mut j.interlace, reach::SHARE, 0.0);
        cl(&mut j.scanline_offset, reach::SHARE, 0.0);
        cl(&mut j.quality, reach::QUALITY, 100.0);
        let g = &mut self.glow;
        cl(&mut g.threshold, reach::PERCENT, 25.0);
        cl(&mut g.threshold_smoothing, reach::SOFT, 25.0);
        cl(&mut g.radius, reach::GLOW_RADIUS, 25.0);
        cl(&mut g.intensity, reach::GLOW_INTENSITY, 500.0);
        cl(&mut g.aspect, reach::GLOW_ASPECT, 100.0);
        cl(&mut g.direction, reach::ANGLE, 0.0);
        cl(&mut g.falloff, reach::GLOW_FALLOFF, 10.0);
        cl(&mut g.epsilon, reach::GLOW_EPSILON, 50.0);
        cl(&mut g.distance_scale, reach::GLOW_DISTANCE, 150.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_json_gives_defaults() {
        let a: Adjustments = serde_json::from_str("{}").unwrap();
        assert_eq!(a, Adjustments::default());
        assert!(a.is_identity());
        let p: PostFx = serde_json::from_str(r#"{"tint":{"opacity":20}}"#).unwrap();
        assert_eq!(p.tint.opacity, 20.0);
        assert_eq!(p.tint.color, Rgb(255, 0, 255));
    }

    #[test]
    fn curves_roundtrip_and_are_omitted_when_identity() {
        let a = Adjustments::default();
        assert!(!serde_json::to_string(&a).unwrap().contains("curves"));
        let b = Adjustments {
            curves: crate::Curves::preset(crate::CurvePreset::FadedFilm),
            ..Default::default()
        };
        let j = serde_json::to_string(&b).unwrap();
        assert!(j.contains("curves"));
        let back: Adjustments = serde_json::from_str(&j).unwrap();
        assert_eq!(back, b);
    }

    #[test]
    fn clamp_limits_values() {
        let mut p = PostFx::default();
        // Far past the sliders, and still as typed.
        p.adjust.brightness = -900.0;
        p.adjust.gamma = f32::NAN;
        p.glow.aspect = 1.0;
        p.jpeg.quality = 0.0;
        p.glow.radius = 1e9;
        p.clamp();
        assert_eq!(p.glow.radius, 2000.0);
        assert_eq!(
            (
                p.adjust.brightness,
                p.adjust.gamma,
                p.glow.aspect,
                p.jpeg.quality
            ),
            (-900.0, 100.0, 5.0, 1.0)
        );
        let mut d = PostFx::default();
        d.clamp();
        assert_eq!(d, PostFx::default());
    }

    #[test]
    fn identity_detection() {
        let mut a = Adjustments {
            brightness: 120.0,
            ..Adjustments::default()
        };
        assert!(!a.is_identity());
        a.enabled = false;
        assert!(a.is_identity());
    }

    #[test]
    fn blend_mode_serializes_kebab() {
        assert_eq!(
            serde_json::to_string(&BlendMode::ColorDodge).unwrap(),
            "\"color-dodge\""
        );
        let all: Vec<BlendMode> =
            serde_json::from_str(&serde_json::to_string(&BlendMode::ALL).unwrap()).unwrap();
        assert_eq!(all, BlendMode::ALL);
    }
}
