//! Layer style ("Blending options"): shadows, glows, stroke, overlays, emboss,
//! glitch shift. Each component has its own enable, mode and opacity; distances are in document
//! px (the preview and resizing scale them).
use crate::fx::BlendMode;
use crate::text::Fill;
use gc_palette::Rgb;
use serde::{Deserialize, Serialize};

/// A shadow (outer or inner).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shadow {
    pub enabled: bool,
    pub blend: BlendMode,
    pub opacity: f32,
    pub color: Rgb,
    /// The light direction in degrees (as in Photoshop: 90 — light from above, shadow downwards).
    pub angle: f32,
    pub distance: f32,
    /// Spread 0–1: what fraction of the size is a hard grow, the rest is blur.
    pub spread: f32,
    pub size: f32,
    /// Noise 0–1.
    pub noise: f32,
}

impl Default for Shadow {
    fn default() -> Self {
        Self {
            enabled: false,
            blend: BlendMode::Multiply,
            opacity: 0.75,
            color: Rgb(0, 0, 0),
            angle: 120.0,
            distance: 10.0,
            spread: 0.0,
            size: 12.0,
            noise: 0.0,
        }
    }
}

/// Where the inner glow shines from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GlowSource {
    #[default]
    Edge,
    Center,
}

/// A glow (outer or inner). The fill gradient goes from the shape's edge outwards / inwards.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Glow {
    pub enabled: bool,
    pub blend: BlendMode,
    pub opacity: f32,
    pub fill: Fill,
    pub spread: f32,
    pub size: f32,
    pub source: GlowSource,
}

impl Default for Glow {
    fn default() -> Self {
        Self {
            enabled: false,
            blend: BlendMode::Screen,
            opacity: 0.75,
            fill: Fill::Solid {
                color: Rgb(255, 255, 190),
            },
            spread: 0.0,
            size: 18.0,
            source: GlowSource::Edge,
        }
    }
}

/// Where the stroke lies relative to the edge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StrokePosition {
    #[default]
    Outside,
    Center,
    Inside,
}

impl StrokePosition {
    pub const ALL: [StrokePosition; 3] = [Self::Outside, Self::Center, Self::Inside];
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StrokeStyle {
    pub enabled: bool,
    pub blend: BlendMode,
    pub opacity: f32,
    pub size: f32,
    pub position: StrokePosition,
    pub fill: Fill,
}

impl Default for StrokeStyle {
    fn default() -> Self {
        Self {
            enabled: false,
            blend: BlendMode::Normal,
            opacity: 1.0,
            size: 4.0,
            position: StrokePosition::Outside,
            fill: Fill::Solid {
                color: Rgb(0, 0, 0),
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColorOverlay {
    pub enabled: bool,
    pub blend: BlendMode,
    pub opacity: f32,
    pub color: Rgb,
}

impl Default for ColorOverlay {
    fn default() -> Self {
        Self {
            enabled: false,
            blend: BlendMode::Normal,
            opacity: 1.0,
            color: Rgb(255, 64, 160),
        }
    }
}

/// A gradient overlay within the shape; the gradient box is the shape bounds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GradientOverlay {
    pub enabled: bool,
    pub blend: BlendMode,
    pub opacity: f32,
    pub stops: Vec<(f32, Rgb)>,
    pub angle: f32,
    pub radial: bool,
    /// Scale 0.1–4 (1 — the whole shape).
    pub scale: f32,
}

impl Default for GradientOverlay {
    fn default() -> Self {
        Self {
            enabled: false,
            blend: BlendMode::Normal,
            opacity: 1.0,
            stops: vec![(0.0, Rgb(255, 64, 160)), (1.0, Rgb(64, 200, 255))],
            angle: 90.0,
            radial: false,
            scale: 1.0,
        }
    }
}

/// Emboss along the inner edge of the shape.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bevel {
    pub enabled: bool,
    /// Depth 0.01–10 (the slope steepness).
    pub depth: f32,
    pub size: f32,
    pub soften: f32,
    /// The light angle (degrees) and the altitude above the plane (0–90).
    pub angle: f32,
    pub altitude: f32,
    /// `false` — "down" (pressed in).
    pub up: bool,
    pub highlight: Rgb,
    pub highlight_blend: BlendMode,
    pub highlight_opacity: f32,
    pub shadow: Rgb,
    pub shadow_blend: BlendMode,
    pub shadow_opacity: f32,
}

impl Default for Bevel {
    fn default() -> Self {
        Self {
            enabled: false,
            depth: 1.0,
            size: 6.0,
            soften: 0.0,
            angle: 120.0,
            altitude: 30.0,
            up: true,
            highlight: Rgb(255, 255, 255),
            highlight_blend: BlendMode::Screen,
            highlight_opacity: 0.75,
            shadow: Rgb(0, 0, 0),
            shadow_blend: BlendMode::Multiply,
            shadow_opacity: 0.75,
        }
    }
}

/// Glitch shift: coloured copies of the shape pushed to the sides, and shifted horizontal bands.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GlitchShift {
    pub enabled: bool,
    pub blend: BlendMode,
    pub opacity: f32,
    pub distance: f32,
    /// The number of shifted bands (0 — no bands).
    pub slices: u32,
    pub seed: u64,
}

impl Default for GlitchShift {
    fn default() -> Self {
        Self {
            enabled: false,
            blend: BlendMode::Screen,
            opacity: 0.9,
            distance: 6.0,
            slices: 6,
            seed: 1,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LayerStyle {
    /// The content opacity without styles (0–1); the overall one is `Layer.opacity`.
    pub fill_opacity: f32,
    pub shadow: Shadow,
    pub inner_shadow: Shadow,
    pub outer_glow: Glow,
    pub inner_glow: Glow,
    pub stroke: StrokeStyle,
    pub color_overlay: ColorOverlay,
    pub gradient_overlay: GradientOverlay,
    pub bevel: Bevel,
    pub glitch: GlitchShift,
}

impl Default for LayerStyle {
    fn default() -> Self {
        Self {
            fill_opacity: 1.0,
            shadow: Shadow::default(),
            inner_shadow: Shadow {
                distance: 5.0,
                size: 5.0,
                ..Shadow::default()
            },
            outer_glow: Glow::default(),
            inner_glow: Glow::default(),
            stroke: StrokeStyle::default(),
            color_overlay: ColorOverlay::default(),
            gradient_overlay: GradientOverlay::default(),
            bevel: Bevel::default(),
            glitch: GlitchShift::default(),
        }
    }
}

/// Component names in the "Layer style" window order (translation keys `style-<name>`).
pub const PARTS: [&str; 9] = [
    "bevel",
    "stroke",
    "inner-shadow",
    "inner-glow",
    "color-overlay",
    "gradient-overlay",
    "outer-glow",
    "shadow",
    "glitch",
];

impl LayerStyle {
    /// Whether component `PARTS[i]` is on.
    pub fn part_enabled(&self, part: &str) -> bool {
        match part {
            "bevel" => self.bevel.enabled,
            "stroke" => self.stroke.enabled,
            "inner-shadow" => self.inner_shadow.enabled,
            "inner-glow" => self.inner_glow.enabled,
            "color-overlay" => self.color_overlay.enabled,
            "gradient-overlay" => self.gradient_overlay.enabled,
            "outer-glow" => self.outer_glow.enabled,
            "shadow" => self.shadow.enabled,
            "glitch" => self.glitch.enabled,
            _ => false,
        }
    }

    pub fn set_part_enabled(&mut self, part: &str, on: bool) {
        let slot = match part {
            "bevel" => &mut self.bevel.enabled,
            "stroke" => &mut self.stroke.enabled,
            "inner-shadow" => &mut self.inner_shadow.enabled,
            "inner-glow" => &mut self.inner_glow.enabled,
            "color-overlay" => &mut self.color_overlay.enabled,
            "gradient-overlay" => &mut self.gradient_overlay.enabled,
            "outer-glow" => &mut self.outer_glow.enabled,
            "shadow" => &mut self.shadow.enabled,
            "glitch" => &mut self.glitch.enabled,
            _ => return,
        };
        *slot = on;
    }

    /// Something changes the picture (an enabled component or fill opacity < 1).
    pub fn is_active(&self) -> bool {
        self.fill_opacity < 1.0 || PARTS.iter().any(|p| self.part_enabled(p))
    }

    /// The enabled components.
    pub fn enabled_parts(&self) -> Vec<&'static str> {
        PARTS
            .iter()
            .copied()
            .filter(|p| self.part_enabled(p))
            .collect()
    }

    /// A copy with distances and sizes × `k` (preview, document resize).
    pub fn scaled(&self, k: f32) -> Self {
        let mut s = self.clone();
        for sh in [&mut s.shadow, &mut s.inner_shadow] {
            sh.distance *= k;
            sh.size *= k;
        }
        for g in [&mut s.outer_glow, &mut s.inner_glow] {
            g.size *= k;
        }
        s.stroke.size *= k;
        s.bevel.size *= k;
        s.bevel.soften *= k;
        s.glitch.distance *= k;
        s
    }

    /// Clamp values to the allowed bounds (from files and MCP).
    pub fn sanitize(&mut self) {
        let unit = |v: &mut f32| {
            *v = if v.is_finite() {
                v.clamp(0.0, 1.0)
            } else {
                1.0
            }
        };
        let px = |v: &mut f32| {
            *v = if v.is_finite() {
                v.clamp(0.0, 1000.0)
            } else {
                0.0
            }
        };
        let deg = |v: &mut f32| {
            *v = if v.is_finite() {
                v.clamp(-360.0, 360.0)
            } else {
                0.0
            }
        };
        unit(&mut self.fill_opacity);
        for sh in [&mut self.shadow, &mut self.inner_shadow] {
            unit(&mut sh.opacity);
            unit(&mut sh.spread);
            unit(&mut sh.noise);
            px(&mut sh.distance);
            px(&mut sh.size);
            deg(&mut sh.angle);
        }
        for g in [&mut self.outer_glow, &mut self.inner_glow] {
            unit(&mut g.opacity);
            unit(&mut g.spread);
            px(&mut g.size);
            sanitize_fill(&mut g.fill);
        }
        unit(&mut self.stroke.opacity);
        px(&mut self.stroke.size);
        sanitize_fill(&mut self.stroke.fill);
        unit(&mut self.color_overlay.opacity);
        let go = &mut self.gradient_overlay;
        unit(&mut go.opacity);
        deg(&mut go.angle);
        go.scale = if go.scale.is_finite() {
            go.scale.clamp(0.1, 4.0)
        } else {
            1.0
        };
        sanitize_stops(&mut go.stops);
        let b = &mut self.bevel;
        b.depth = if b.depth.is_finite() {
            b.depth.clamp(0.01, 10.0)
        } else {
            1.0
        };
        px(&mut b.size);
        px(&mut b.soften);
        deg(&mut b.angle);
        b.altitude = if b.altitude.is_finite() {
            b.altitude.clamp(0.0, 90.0)
        } else {
            30.0
        };
        unit(&mut b.highlight_opacity);
        unit(&mut b.shadow_opacity);
        unit(&mut self.glitch.opacity);
        px(&mut self.glitch.distance);
        self.glitch.slices = self.glitch.slices.min(64);
    }
}

fn sanitize_stops(stops: &mut Vec<(f32, Rgb)>) {
    stops.truncate(16);
    for s in stops.iter_mut() {
        s.0 = if s.0.is_finite() {
            s.0.clamp(0.0, 1.0)
        } else {
            0.0
        };
    }
    if stops.is_empty() {
        stops.push((0.0, Rgb(255, 255, 255)));
    }
}

pub(crate) fn sanitize_fill(f: &mut Fill) {
    if let Fill::Gradient { stops, angle, .. } = f {
        sanitize_stops(stops);
        if !angle.is_finite() {
            *angle = 0.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_scale_and_sanitize() {
        let mut s = LayerStyle::default();
        s.shadow.enabled = true;
        s.stroke.size = 3.0;
        let j = serde_json::to_string(&s).unwrap();
        let back: LayerStyle = serde_json::from_str(&j).unwrap();
        assert_eq!(back, s);
        assert!(s.is_active());
        assert!(!LayerStyle::default().is_active());
        let k = s.scaled(0.5);
        assert_eq!((k.stroke.size, k.shadow.distance), (1.5, 5.0));
        // Empty JSON — the default style; corrupt values are clamped.
        let mut bad: LayerStyle = serde_json::from_str(r#"{"fill_opacity": 7.0}"#).unwrap();
        bad.shadow.size = f32::NAN;
        bad.sanitize();
        assert_eq!((bad.fill_opacity, bad.shadow.size), (1.0, 0.0));
        assert_eq!(s.enabled_parts(), ["shadow"]);
        // A layer without a style: the field is not written and is read as `None`.
        let l = crate::Layer::new(1, "a", crate::LayerKind::Adjustment(Default::default()));
        let j = serde_json::to_string(&l).unwrap();
        assert!(!j.contains("style"));
        let back: crate::Layer = serde_json::from_str(&j).unwrap();
        assert!(back.style.is_none());
    }
}
