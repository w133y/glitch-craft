//! A layer's blend over the picture: centre, size, spread and colour by distance.
//! Distance `r`: 0 — the centre, 1 — the edge of the shape. Layer strength `1 − smoothstep(1 − f, 1, r)`.
use crate::fx::BlendMode;
use gc_palette::Rgb;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shape {
    /// Circle / oval.
    #[default]
    Radial,
    /// A transition along a direction (mirrored — a band).
    Linear,
}

/// A colour that changes with distance, over the layer output.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColorRamp {
    pub enabled: bool,
    /// Position 0–1 and colour; 2–5 stops, by ascending position.
    pub stops: Vec<(f32, Rgb)>,
    pub blend: BlendMode,
    /// 0–100.
    pub opacity: f32,
}

impl Default for ColorRamp {
    fn default() -> Self {
        Self {
            enabled: false,
            stops: vec![(0.0, Rgb(255, 170, 80)), (1.0, Rgb(40, 70, 190))],
            blend: BlendMode::SoftLight,
            opacity: 60.0,
        }
    }
}

pub const MAX_STOPS: usize = 5;

impl ColorRamp {
    /// The colour at point `t` (0–1), linear between stops.
    pub fn at(&self, t: f32) -> [f32; 3] {
        let c = |r: Rgb| [r.0 as f32 / 255.0, r.1 as f32 / 255.0, r.2 as f32 / 255.0];
        let s = &self.stops;
        let Some(first) = s.first() else {
            return [0.0; 3];
        };
        if t <= first.0 {
            return c(first.1);
        }
        for w in s.windows(2) {
            let ((p0, c0), (p1, c1)) = (w[0], w[1]);
            if t <= p1 {
                let k = ((t - p0) / (p1 - p0).max(1e-6)).clamp(0.0, 1.0);
                let (a, b) = (c(c0), c(c1));
                return [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * k);
            }
        }
        c(s[s.len() - 1].1)
    }

    pub fn clamp(&mut self) {
        for s in &mut self.stops {
            s.0 = if s.0.is_finite() {
                s.0.clamp(0.0, 1.0)
            } else {
                0.0
            };
        }
        self.stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        self.stops.truncate(MAX_STOPS);
        if self.stops.len() < 2 {
            self.stops = Self::default().stops;
        }
        self.opacity = if self.opacity.is_finite() {
            self.opacity.clamp(0.0, 100.0)
        } else {
            60.0
        };
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Falloff {
    pub enabled: bool,
    pub shape: Shape,
    /// The centre in fractions of width and height (may be outside 0–1).
    pub center: [f32; 2],
    /// The radius (or half the transition length) in fractions of half the diagonal, 0.01–2.
    pub radius: f32,
    /// Spread 0–100: the soft edge width (100 — smooth from the very centre).
    pub spread: f32,
    /// Oval flattening 0.2–5 (1 — a circle; more — wider).
    pub aspect: f32,
    /// Angle 0–360°.
    pub angle: f32,
    /// Linear: symmetric in both directions (a band).
    pub mirror: bool,
    /// The layer acts outside, not inside.
    pub invert: bool,
    /// The shape drives the layer strength (off — only colour by distance).
    pub affects_strength: bool,
    pub color: ColorRamp,
}

impl Default for Falloff {
    fn default() -> Self {
        Self {
            enabled: true,
            shape: Shape::Radial,
            center: [0.5, 0.5],
            radius: 0.5,
            spread: 60.0,
            aspect: 1.0,
            angle: 0.0,
            mirror: false,
            invert: false,
            affects_strength: true,
            color: ColorRamp::default(),
        }
    }
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Precomputed values for pixels of one size.
pub struct Geometry {
    cx: f32,
    cy: f32,
    cos: f32,
    sin: f32,
    r_px: f32,
    aspect: f32,
    shape: Shape,
    mirror: bool,
    feather: f32,
    invert: bool,
}

impl Geometry {
    /// Distance `r` for the pixel centre (x, y): 0 — the centre, 1 — the edge.
    pub fn distance(&self, x: u32, y: u32) -> f32 {
        let (dx, dy) = (x as f32 + 0.5 - self.cx, y as f32 + 0.5 - self.cy);
        // Coordinates along the angle (u) and across (v).
        let u = dx * self.cos + dy * self.sin;
        let v = -dx * self.sin + dy * self.cos;
        match self.shape {
            Shape::Radial => ((u / self.aspect).powi(2) + v * v).sqrt() / self.r_px,
            Shape::Linear if self.mirror => u.abs() / self.r_px,
            Shape::Linear => (u / self.r_px + 1.0) / 2.0,
        }
    }

    /// Layer strength 0–1 for distance `r`.
    pub fn strength(&self, r: f32) -> f32 {
        let s = 1.0 - smoothstep(1.0 - self.feather, 1.0, r);
        if self.invert { 1.0 - s } else { s }
    }
}

impl Falloff {
    pub fn geometry(&self, w: u32, h: u32) -> Geometry {
        let (w, h) = (w as f32, h as f32);
        let half_diag = (w * w + h * h).sqrt() / 2.0;
        let (sin, cos) = self.angle.to_radians().sin_cos();
        Geometry {
            cx: self.center[0] * w,
            cy: self.center[1] * h,
            cos,
            sin,
            r_px: (self.radius * half_diag).max(0.5),
            aspect: self.aspect.max(0.05),
            shape: self.shape,
            mirror: self.mirror,
            feather: (self.spread / 100.0).clamp(0.001, 1.0),
            invert: self.invert,
        }
    }

    /// Whether it changes anything in the render.
    pub fn is_active(&self) -> bool {
        self.enabled && (self.affects_strength || self.color.enabled)
    }

    pub fn clamp(&mut self) {
        let fin = |v: &mut f32, lo: f32, hi: f32, d: f32| {
            *v = if v.is_finite() { v.clamp(lo, hi) } else { d };
        };
        fin(&mut self.center[0], -1.0, 2.0, 0.5);
        fin(&mut self.center[1], -1.0, 2.0, 0.5);
        fin(&mut self.radius, 0.01, 2.0, 0.5);
        fin(&mut self.spread, 0.0, 100.0, 60.0);
        fin(&mut self.aspect, 0.2, 5.0, 1.0);
        self.angle = if self.angle.is_finite() {
            self.angle.rem_euclid(360.0)
        } else {
            0.0
        };
        self.color.clamp();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(f: &Falloff, x: u32, y: u32) -> f32 {
        let g = f.geometry(200, 100);
        g.strength(g.distance(x, y))
    }

    #[test]
    fn radial_center_full_far_zero_and_invert() {
        let f = Falloff {
            radius: 0.3,
            spread: 50.0,
            ..Falloff::default()
        };
        assert!(s(&f, 100, 50) > 0.99);
        assert!(s(&f, 2, 2) < 0.01);
        let inv = Falloff {
            invert: true,
            ..f.clone()
        };
        assert!(s(&inv, 100, 50) < 0.01 && s(&inv, 2, 2) > 0.99);
        // Falls off smoothly from the centre outwards.
        let mut prev = 2.0;
        for x in (100..200).step_by(5) {
            let v = s(&f, x, 50);
            assert!(v <= prev + 1e-6);
            prev = v;
        }
    }

    #[test]
    fn oval_and_angle() {
        // A wide oval: horizontally the strength is greater than at the same distance vertically.
        let f = Falloff {
            radius: 0.4,
            aspect: 3.0,
            ..Falloff::default()
        };
        assert!(s(&f, 140, 50) > s(&f, 100, 90));
        // A 90° rotation swaps the axes.
        let r = Falloff { angle: 90.0, ..f };
        assert!(s(&r, 140, 50) < s(&r, 100, 90));
    }

    #[test]
    fn linear_and_band() {
        let f = Falloff {
            shape: Shape::Linear,
            radius: 0.4,
            spread: 100.0,
            ..Falloff::default()
        };
        // Angle 0: the strength falls off from left to right.
        assert!(s(&f, 5, 50) > 0.95 && s(&f, 195, 50) < 0.05);
        assert!((s(&f, 100, 10) - s(&f, 100, 90)).abs() < 1e-5);
        let band = Falloff {
            mirror: true,
            angle: 90.0,
            radius: 0.2,
            ..f
        };
        // A horizontal band: the centre is strong, the top and bottom are weak and equal.
        assert!(s(&band, 100, 50) > 0.95);
        assert!((s(&band, 100, 20) - s(&band, 100, 80)).abs() < 0.02);
        assert!(s(&band, 100, 1) < 0.05);
    }

    #[test]
    fn ramp_colors_and_clamp() {
        let r = ColorRamp {
            stops: vec![
                (0.0, Rgb(0, 0, 0)),
                (0.5, Rgb(255, 0, 0)),
                (1.0, Rgb(255, 255, 255)),
            ],
            ..ColorRamp::default()
        };
        assert_eq!(r.at(-1.0), [0.0, 0.0, 0.0]);
        assert!((r.at(0.25)[0] - 0.5).abs() < 0.01);
        assert_eq!(r.at(0.5), [1.0, 0.0, 0.0]);
        assert_eq!(r.at(2.0), [1.0, 1.0, 1.0]);
        let mut f = Falloff {
            radius: f32::NAN,
            angle: -90.0,
            aspect: 99.0,
            ..Falloff::default()
        };
        f.color.stops = vec![(0.3, Rgb(1, 2, 3))];
        f.clamp();
        assert_eq!((f.radius, f.angle, f.aspect), (0.5, 270.0, 5.0));
        assert_eq!(f.color.stops, ColorRamp::default().stops);
    }
}
