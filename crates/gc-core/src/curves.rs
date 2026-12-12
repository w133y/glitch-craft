//! Colour curves: points 0–1 with monotone cubic interpolation (Fritsch–Carlson).
//! `Curves::tables()` — three tables of 256 values (the channel, then RGB), shared by CPU and GPU.
use serde::{Deserialize, Serialize};

/// The most points on a curve.
pub const MAX_POINTS: usize = 16;

/// Points `[x, y]`, sorted by x.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Curve(pub Vec<[f32; 2]>);

impl Default for Curve {
    fn default() -> Self {
        Self(vec![[0.0, 0.0], [1.0, 1.0]])
    }
}

impl Curve {
    pub fn is_identity(&self) -> bool {
        self.0.len() >= 2
            && self.0.iter().all(|p| (p[0] - p[1]).abs() < 1e-4)
            && self.0[0][0] <= 1e-4
            && self.0[self.0.len() - 1][0] >= 1.0 - 1e-4
    }

    /// Fritsch–Carlson tangents: no overshoot between points, monotone parts stay monotone.
    fn tangents(&self) -> Vec<f32> {
        let p = &self.0;
        let n = p.len();
        let d: Vec<f32> = p
            .windows(2)
            .map(|w| (w[1][1] - w[0][1]) / (w[1][0] - w[0][0]).max(1e-6))
            .collect();
        let mut m = vec![0.0f32; n];
        m[0] = d[0];
        m[n - 1] = d[n - 2];
        for k in 1..n - 1 {
            m[k] = if d[k - 1] * d[k] <= 0.0 {
                0.0
            } else {
                (d[k - 1] + d[k]) / 2.0
            };
        }
        for k in 0..n - 1 {
            if d[k] == 0.0 {
                m[k] = 0.0;
                m[k + 1] = 0.0;
                continue;
            }
            let (a, b) = (m[k] / d[k], m[k + 1] / d[k]);
            let s = a * a + b * b;
            if s > 9.0 {
                let t = 3.0 / s.sqrt();
                m[k] = t * a * d[k];
                m[k + 1] = t * b * d[k];
            }
        }
        m
    }

    /// The curve value at x (outside the end points — their y), 0–1.
    pub fn eval(&self, x: f32) -> f32 {
        let p = &self.0;
        match p.len() {
            0 => return x.clamp(0.0, 1.0),
            1 => return p[0][1].clamp(0.0, 1.0),
            _ => {}
        }
        if x <= p[0][0] {
            return p[0][1].clamp(0.0, 1.0);
        }
        if x >= p[p.len() - 1][0] {
            return p[p.len() - 1][1].clamp(0.0, 1.0);
        }
        let m = self.tangents();
        let k = p
            .windows(2)
            .position(|w| x < w[1][0])
            .unwrap_or(p.len() - 2);
        let (x0, y0, x1, y1) = (p[k][0], p[k][1], p[k + 1][0], p[k + 1][1]);
        let h = (x1 - x0).max(1e-6);
        let t = (x - x0) / h;
        let (t2, t3) = (t * t, t * t * t);
        let y = (2.0 * t3 - 3.0 * t2 + 1.0) * y0
            + (t3 - 2.0 * t2 + t) * h * m[k]
            + (-2.0 * t3 + 3.0 * t2) * y1
            + (t3 - t2) * h * m[k + 1];
        y.clamp(0.0, 1.0)
    }

    /// Tidy up: finite 0–1, sorted by x, no equal x, 2–`MAX_POINTS` points.
    pub fn clamp(&mut self) {
        let mut pts: Vec<[f32; 2]> = self
            .0
            .iter()
            .filter(|p| p[0].is_finite() && p[1].is_finite())
            .map(|p| [p[0].clamp(0.0, 1.0), p[1].clamp(0.0, 1.0)])
            .collect();
        pts.sort_by(|a, b| a[0].total_cmp(&b[0]));
        pts.dedup_by(|b, a| (b[0] - a[0]).abs() < 1e-3);
        pts.truncate(MAX_POINTS);
        if pts.len() < 2 {
            pts = Self::default().0;
        }
        self.0 = pts;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CurvePreset {
    SContrast,
    FadedFilm,
    CrossProcess,
    Invert,
}

impl CurvePreset {
    pub const ALL: [CurvePreset; 4] = [
        CurvePreset::SContrast,
        CurvePreset::FadedFilm,
        CurvePreset::CrossProcess,
        CurvePreset::Invert,
    ];

    /// The name translation key.
    pub fn key(self) -> &'static str {
        match self {
            CurvePreset::SContrast => "curves-s-contrast",
            CurvePreset::FadedFilm => "curves-faded",
            CurvePreset::CrossProcess => "curves-cross",
            CurvePreset::Invert => "curves-invert",
        }
    }
}

/// The master curve and the channel curves.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Curves {
    pub master: Curve,
    pub r: Curve,
    pub g: Curve,
    pub b: Curve,
}

/// A table value with linear interpolation between neighbouring entries.
pub fn lut(t: &[f32; 256], v: f32) -> f32 {
    let x = v.clamp(0.0, 1.0) * 255.0;
    let i = (x as usize).min(254);
    let f = x - i as f32;
    t[i] + (t[i + 1] - t[i]) * f
}

impl Curves {
    pub fn is_identity(&self) -> bool {
        [&self.master, &self.r, &self.g, &self.b]
            .iter()
            .all(|c| c.is_identity())
    }

    pub fn channels_mut(&mut self) -> [&mut Curve; 4] {
        [&mut self.master, &mut self.r, &mut self.g, &mut self.b]
    }

    pub fn clamp(&mut self) {
        for c in self.channels_mut() {
            c.clamp();
        }
    }

    /// The R, G, B tables: the channel curve first, then the master one.
    pub fn tables(&self) -> [[f32; 256]; 3] {
        [&self.r, &self.g, &self.b]
            .map(|c| std::array::from_fn(|i| self.master.eval(c.eval(i as f32 / 255.0))))
    }

    pub fn preset(p: CurvePreset) -> Self {
        let c = |pts: &[[f32; 2]]| Curve(pts.to_vec());
        match p {
            CurvePreset::SContrast => Self {
                master: c(&[[0.0, 0.0], [0.25, 0.17], [0.75, 0.83], [1.0, 1.0]]),
                ..Self::default()
            },
            CurvePreset::FadedFilm => Self {
                master: c(&[[0.0, 0.12], [0.5, 0.52], [1.0, 0.92]]),
                r: c(&[[0.0, 0.03], [1.0, 0.98]]),
                b: c(&[[0.0, 0.08], [1.0, 0.94]]),
                ..Self::default()
            },
            CurvePreset::CrossProcess => Self {
                r: c(&[[0.0, 0.0], [0.3, 0.2], [0.7, 0.82], [1.0, 1.0]]),
                g: c(&[[0.0, 0.0], [0.3, 0.25], [0.7, 0.8], [1.0, 1.0]]),
                b: c(&[[0.0, 0.16], [0.5, 0.5], [1.0, 0.84]]),
                ..Self::default()
            },
            CurvePreset::Invert => Self {
                master: c(&[[0.0, 1.0], [1.0, 0.0]]),
                ..Self::default()
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_and_eval() {
        let c = Curve::default();
        assert!(c.is_identity());
        for i in 0..=10 {
            let x = i as f32 / 10.0;
            assert!((c.eval(x) - x).abs() < 1e-5);
        }
        let three = Curve(vec![[0.0, 0.0], [0.5, 0.5], [1.0, 1.0]]);
        assert!(three.is_identity());
        assert!(Curves::default().is_identity());
        let inv = Curves::preset(CurvePreset::Invert).tables();
        assert!((inv[0][0] - 1.0).abs() < 1e-5 && inv[2][255].abs() < 1e-5);
    }

    #[test]
    fn monotone_points_give_monotone_curve_without_overshoot() {
        let c = Curve(vec![[0.0, 0.0], [0.1, 0.6], [0.2, 0.62], [1.0, 1.0]]);
        let mut prev = -1.0;
        for i in 0..=1000 {
            let y = c.eval(i as f32 / 1000.0);
            assert!(y >= prev - 1e-6, "not monotone at {i}");
            assert!((0.0..=1.0).contains(&y));
            prev = y;
        }
        // Passes through the points.
        assert!((c.eval(0.1) - 0.6).abs() < 1e-5);
        let s = Curves::preset(CurvePreset::SContrast).tables();
        assert!(s[0][64] < 64.0 / 255.0 && s[0][192] > 192.0 / 255.0);
    }

    #[test]
    fn clamp_cleans_points() {
        let mut c = Curve(vec![
            [0.7, 2.0],
            [f32::NAN, 0.1],
            [0.2, -1.0],
            [0.2005, 0.4],
        ]);
        c.clamp();
        assert_eq!(c.0, vec![[0.2, 0.0], [0.7, 1.0]]);
        let mut one = Curve(vec![[0.5, 0.5]]);
        one.clamp();
        assert_eq!(one, Curve::default());
    }

    #[test]
    fn lut_interpolates() {
        let t: [f32; 256] = std::array::from_fn(|i| i as f32 / 255.0);
        assert!((lut(&t, 0.3337) - 0.3337).abs() < 1e-5);
        assert_eq!(lut(&t, 2.0), 1.0);
    }
}
