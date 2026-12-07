//! Дані корекцій, пост-ефектів і режимів накладання (обчислення — у `gc-algos`).
//! Значення зберігаються в одиницях UI (як на повзунках); `Default` — тотожне перетворення.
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

/// Корекції зображення (до ефекту — `pre`, після — `post.adjust`, або окремий шар).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Adjustments {
    pub enabled: bool,
    /// 0–200, 100 = без змін.
    pub brightness: f32,
    /// 0–200, 100 = без змін.
    pub contrast: f32,
    /// 0–200, 100 = без змін.
    pub saturation: f32,
    /// 0–360°.
    pub hue: f32,
    /// 10–300, 100 = без змін.
    pub gamma: f32,
    /// 0–100, 50 = без змін.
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
        }
    }
}

impl Adjustments {
    /// Чи є перетворення тотожним (тоді його можна пропустити).
    pub fn is_identity(&self) -> bool {
        !self.enabled
            || Self {
                enabled: true,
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
    /// 0–100, 50 = без зсуву.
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
    /// 1–100, 100 = без перекодування.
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

/// Пост-обробка після ефекту, у порядку полів.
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
