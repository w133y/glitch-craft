//! Photo animation: the document's duration and frame rate, the "motion" of effect layers.
//!
//! The animation is a seamless loop: frame `k` has phase `k / frames` in [0, 1), and all oscillations
//! make a whole number of cycles, so the last frame joins the first.
use serde::{Deserialize, Serialize};

/// The document's animation settings.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Animation {
    /// Cycle duration, seconds (0.5–60).
    pub duration: f32,
    /// Frames per second (1–60).
    pub fps: u32,
}

impl Default for Animation {
    fn default() -> Self {
        Self {
            duration: 4.0,
            fps: 24,
        }
    }
}

impl Animation {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn fps(&self) -> u32 {
        self.fps.clamp(1, 60)
    }

    pub fn duration(&self) -> f32 {
        if self.duration.is_finite() {
            self.duration.clamp(0.5, 60.0)
        } else {
            4.0
        }
    }

    /// Frames in the cycle (≥ 1).
    pub fn frames(&self) -> u32 {
        ((self.duration() * self.fps() as f32).round() as u32).max(1)
    }

    /// The phase of frame `k` in [0, 1).
    pub fn phase(&self, k: u32) -> f32 {
        let n = self.frames();
        (k % n) as f32 / n as f32
    }

    /// The frame for time `t` seconds (the cycle repeats).
    pub fn frame_at(&self, t: f32) -> u32 {
        ((t.max(0.0) * self.fps() as f32) as u32) % self.frames()
    }
}

/// The oscillation shape: a value 0…1 at the cycle phase.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Wave {
    /// Smoothly there and back (starts from "from").
    #[default]
    Sine,
    /// Linearly there and back.
    Triangle,
    /// Linearly there, a jump back.
    Saw,
    /// Half the cycle "from", half "to".
    Square,
}

impl Wave {
    pub const ALL: [Wave; 4] = [Wave::Sine, Wave::Triangle, Wave::Saw, Wave::Square];

    pub fn key(self) -> &'static str {
        match self {
            Wave::Sine => "sine",
            Wave::Triangle => "triangle",
            Wave::Saw => "saw",
            Wave::Square => "square",
        }
    }

    /// The value 0…1 at point `x` (in cycles; the whole part is dropped).
    pub fn at(self, x: f32) -> f32 {
        let f = x.rem_euclid(1.0);
        match self {
            Wave::Sine => 0.5 - 0.5 * (std::f32::consts::TAU * f).cos(),
            Wave::Triangle => 1.0 - (1.0 - 2.0 * f).abs(),
            Wave::Saw => f,
            Wave::Square => {
                if f < 0.5 {
                    0.0
                } else {
                    1.0
                }
            }
        }
    }
}

/// The oscillation of one numeric parameter between `from` and `to`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Lfo {
    /// What changes: an effect control id (`cellSize`), a path in the effect layer settings
    /// (`post.glow.intensity`, `pre.brightness`, `lum_threshold`) or the layer's `opacity`.
    pub target: String,
    pub from: f64,
    pub to: f64,
    /// Cycles per animation (≥ 1) — that is why the loop is seamless.
    pub cycles: u32,
    pub wave: Wave,
    /// The phase offset, a fraction of the cycle 0…1.
    pub offset: f32,
}

impl Default for Lfo {
    fn default() -> Self {
        Self {
            target: String::new(),
            from: 0.0,
            to: 1.0,
            cycles: 1,
            wave: Wave::Sine,
            offset: 0.0,
        }
    }
}

impl Lfo {
    /// The value at animation phase `phase` (0…1).
    pub fn value(&self, phase: f32) -> f64 {
        let k = self
            .wave
            .at(phase * self.cycles.max(1) as f32 + self.offset) as f64;
        self.from + (self.to - self.from) * k
    }
}

/// The motion of an effect layer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Motion {
    /// "Boiling": a new pattern (seed) every N frames; 0 — off.
    pub boil: u32,
    pub lfos: Vec<Lfo>,
}

impl Motion {
    pub fn is_off(&self) -> bool {
        self.boil == 0 && self.lfos.is_empty()
    }

    /// The seed for frame `k`: unchanged without boiling, the base one at frame 0.
    pub fn seed_at(&self, seed: u64, k: u32) -> u64 {
        if self.boil == 0 {
            return seed;
        }
        let step = (k / self.boil) as u64;
        seed.wrapping_add(step.wrapping_mul(0x9E37_79B9_7F4A_7C15))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_and_phase_loop() {
        let a = Animation {
            duration: 2.0,
            fps: 12,
        };
        assert_eq!(a.frames(), 24);
        assert_eq!(a.phase(0), 0.0);
        assert_eq!(a.phase(24), 0.0);
        assert_eq!(a.phase(6), 0.25);
        assert_eq!(a.frame_at(1.0), 12);
        assert_eq!(a.frame_at(2.5), 6);
        let bad = Animation {
            duration: f32::NAN,
            fps: 0,
        };
        assert_eq!(bad.frames(), 4);
    }

    #[test]
    fn waves_start_at_from_and_loop() {
        for w in Wave::ALL {
            assert_eq!(w.at(0.0), 0.0, "{w:?}");
            assert!((w.at(1.0) - w.at(0.0)).abs() < 1e-6, "{w:?}");
            for i in 0..20 {
                let v = w.at(i as f32 / 20.0);
                assert!((0.0..=1.0).contains(&v));
            }
        }
        assert!((Wave::Sine.at(0.5) - 1.0).abs() < 1e-6);
        assert_eq!(Wave::Triangle.at(0.25), 0.5);
        let l = Lfo {
            target: "x".into(),
            from: 10.0,
            to: 20.0,
            cycles: 2,
            ..Default::default()
        };
        assert_eq!(l.value(0.0), 10.0);
        assert!((l.value(0.25) - 20.0).abs() < 1e-4);
    }

    #[test]
    fn boil_changes_seed_every_n_frames() {
        let m = Motion {
            boil: 2,
            lfos: vec![],
        };
        assert_eq!(m.seed_at(7, 0), 7);
        assert_eq!(m.seed_at(7, 1), 7);
        assert_ne!(m.seed_at(7, 2), 7);
        assert_eq!(Motion::default().seed_at(7, 5), 7);
    }
}
