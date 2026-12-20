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

/// The target of a track that remaps the effect's own motion: its value is the phase
/// (in cycles) the effect is drawn at, so the motion can speed up, slow down or stop.
pub const TIME_TARGET: &str = "time";

/// How a key's value is approached or left: a straight line, or a curve handle with
/// `influence` (0…1 of the segment's duration) and `slope` (value per animation cycle;
/// 0 — the motion eases to a stop at the key).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Ease {
    #[default]
    Linear,
    Curve {
        influence: f32,
        slope: f64,
    },
}

impl Ease {
    /// The classic "ease": a third of the segment, flat at the key.
    pub const SMOOTH: Ease = Ease::Curve {
        influence: 1.0 / 3.0,
        slope: 0.0,
    };

    fn is_linear(&self) -> bool {
        *self == Ease::Linear
    }
}

/// A keyframe: at animation phase `t` (0…1) the target has value `v`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Key {
    pub t: f32,
    pub v: f64,
    /// How the curve arrives at this key.
    #[serde(skip_serializing_if = "Ease::is_linear")]
    pub ease_in: Ease,
    /// How the curve leaves this key.
    #[serde(skip_serializing_if = "Ease::is_linear")]
    pub ease_out: Ease,
    /// The value holds until the next key, then jumps.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hold: bool,
}

impl Default for Key {
    fn default() -> Self {
        Self {
            t: 0.0,
            v: 0.0,
            ease_in: Ease::Linear,
            ease_out: Ease::Linear,
            hold: false,
        }
    }
}

impl Key {
    pub fn new(t: f32, v: f64) -> Self {
        Self {
            t,
            v,
            ..Default::default()
        }
    }
}

/// Keyframes of one numeric target (the same targets as [`Lfo`], plus [`TIME_TARGET`]),
/// kept sorted by time. Before the first key and after the last one the value holds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Track {
    pub target: String,
    pub keys: Vec<Key>,
}

impl Track {
    pub fn new(target: impl Into<String>, keys: Vec<Key>) -> Self {
        let mut t = Self {
            target: target.into(),
            keys,
        };
        t.sort();
        t
    }

    /// Keep the keys in time order (after moving one).
    pub fn sort(&mut self) {
        for k in &mut self.keys {
            k.t = if k.t.is_finite() {
                k.t.clamp(0.0, 1.0)
            } else {
                0.0
            };
        }
        self.keys.sort_by(|a, b| a.t.total_cmp(&b.t));
    }

    /// The Bézier control points of the segment from key `i` to key `i + 1`:
    /// (time, value) of the outgoing and the incoming handle.
    pub fn handles(&self, i: usize) -> ([f64; 2], [f64; 2]) {
        let (a, b) = (&self.keys[i], &self.keys[i + 1]);
        let (t0, t1) = (a.t as f64, b.t as f64);
        let dt = (t1 - t0).max(1e-9);
        let lin = (b.v - a.v) / 3.0;
        let p1 = match a.ease_out {
            Ease::Linear => [t0 + dt / 3.0, a.v + lin],
            Ease::Curve { influence, slope } => {
                let x = dt * influence.clamp(0.01, 1.0) as f64;
                [t0 + x, a.v + slope * x]
            }
        };
        let p2 = match b.ease_in {
            Ease::Linear => [t1 - dt / 3.0, b.v - lin],
            Ease::Curve { influence, slope } => {
                let x = dt * influence.clamp(0.01, 1.0) as f64;
                [t1 - x, b.v - slope * x]
            }
        };
        (p1, p2)
    }

    /// The value at phase `t`; `None` without keys.
    pub fn value(&self, t: f32) -> Option<f64> {
        let first = self.keys.first()?;
        let last = self.keys.last()?;
        if t <= first.t {
            return Some(first.v);
        }
        if t >= last.t {
            return Some(last.v);
        }
        let i = self.keys.partition_point(|k| k.t <= t).saturating_sub(1);
        let (a, b) = (&self.keys[i], &self.keys[i + 1]);
        if a.hold || b.t <= a.t {
            return Some(a.v);
        }
        let (p1, p2) = self.handles(i);
        let bez = |p0: f64, p1: f64, p2: f64, p3: f64, s: f64| {
            let u = 1.0 - s;
            u * u * u * p0 + 3.0 * u * u * s * p1 + 3.0 * u * s * s * p2 + s * s * s * p3
        };
        // Time along the curve never goes back (handles stay within the segment), so the
        // curve parameter for `t` is found by bisection.
        let (t0, t1, x) = (a.t as f64, b.t as f64, t as f64);
        let (mut lo, mut hi) = (0.0f64, 1.0f64);
        for _ in 0..40 {
            let mid = (lo + hi) * 0.5;
            if bez(t0, p1[0], p2[0], t1, mid) < x {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        Some(bez(a.v, p1[1], p2[1], b.v, (lo + hi) * 0.5))
    }

    /// The key within `eps` of phase `t`.
    pub fn key_at(&self, t: f32, eps: f32) -> Option<usize> {
        self.keys.iter().position(|k| (k.t - t).abs() <= eps)
    }

    /// Set the value at phase `t` as an edit does: on a key — that key; between two keys —
    /// the curve between them bends to pass through `v` there (no key is added: changing a
    /// value between keys shapes the curve, as dragging its handles does); before the first
    /// or after the last key, or after a held key — a new key. The key's index, `None` — the
    /// curve was bent.
    pub fn set_value(&mut self, t: f32, v: f64, eps: f32) -> Option<usize> {
        if self.key_at(t, eps).is_some() || self.keys.len() < 2 {
            return Some(self.set_key(t, v, eps));
        }
        let inside =
            self.keys.first().is_some_and(|k| k.t < t) && self.keys.last().is_some_and(|k| t < k.t);
        let i = self.keys.partition_point(|k| k.t <= t).saturating_sub(1);
        if inside && !self.keys[i].hold && self.bend(i, t, v) {
            None
        } else {
            Some(self.set_key(t, v, eps))
        }
    }

    /// Bend the segment from key `i` to pass through `v` at `t`: both handles move up or down
    /// together (their times stay, so does every key and every other segment).
    fn bend(&mut self, i: usize, t: f32, v: f64) -> bool {
        let (p1, p2) = self.handles(i);
        let (t0, t1) = (self.keys[i].t as f64, self.keys[i + 1].t as f64);
        let dt = t1 - t0;
        let Some(now) = self.value(t) else {
            return false;
        };
        let bez = |p0: f64, p1: f64, p2: f64, p3: f64, s: f64| {
            let u = 1.0 - s;
            u * u * u * p0 + 3.0 * u * u * s * p1 + 3.0 * u * s * s * p2 + s * s * s * p3
        };
        let (mut lo, mut hi) = (0.0f64, 1.0f64);
        for _ in 0..40 {
            let mid = (lo + hi) * 0.5;
            if bez(t0, p1[0], p2[0], t1, mid) < t as f64 {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let s = (lo + hi) * 0.5;
        // How much the value at `s` moves per unit both handles move.
        let w = 3.0 * s * (1.0 - s);
        let (x1, x2) = (p1[0] - t0, t1 - p2[0]);
        if dt <= 0.0 || w < 1e-6 || x1 <= 0.0 || x2 <= 0.0 || !v.is_finite() {
            return false;
        }
        let d = (v - now) / w;
        let (a, b) = (self.keys[i].v, self.keys[i + 1].v);
        self.keys[i].ease_out = Ease::Curve {
            influence: (x1 / dt) as f32,
            slope: (p1[1] + d - a) / x1,
        };
        self.keys[i + 1].ease_in = Ease::Curve {
            influence: (x2 / dt) as f32,
            slope: (b - (p2[1] + d)) / x2,
        };
        true
    }

    /// Set the value at phase `t`: the key there changes, or a new one is added.
    /// Returns its index.
    pub fn set_key(&mut self, t: f32, v: f64, eps: f32) -> usize {
        match self.key_at(t, eps) {
            Some(i) => {
                self.keys[i].v = v;
                i
            }
            None => {
                self.keys.push(Key::new(t, v));
                self.sort();
                self.key_at(t, eps).unwrap_or(0)
            }
        }
    }
}

/// The motion of an effect layer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Motion {
    /// "Boiling": a new pattern (seed) every N frames; 0 — off.
    pub boil: u32,
    pub lfos: Vec<Lfo>,
    /// Keyframed parameters (applied after the oscillations).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tracks: Vec<Track>,
}

impl Motion {
    pub fn is_off(&self) -> bool {
        self.boil == 0 && self.lfos.is_empty() && self.tracks.iter().all(|t| t.keys.is_empty())
    }

    /// The track of `target`.
    pub fn track(&self, target: &str) -> Option<&Track> {
        self.tracks.iter().find(|t| t.target == target)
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
    fn keys_interpolate_linearly_ease_hold_and_clamp_at_the_ends() {
        let mut tr = Track::new("x", vec![Key::new(0.5, 20.0), Key::new(0.0, 10.0)]);
        assert_eq!(tr.keys[0].t, 0.0, "sorted");
        assert_eq!(tr.value(0.0), Some(10.0));
        assert!((tr.value(0.25).unwrap() - 15.0).abs() < 1e-6, "linear");
        assert_eq!(tr.value(0.9), Some(20.0), "holds after the last key");
        // An ease on both sides: slow near the keys, the midpoint unchanged.
        tr.keys[0].ease_out = Ease::SMOOTH;
        tr.keys[1].ease_in = Ease::SMOOTH;
        let early = tr.value(0.05).unwrap();
        assert!(early < 10.5, "starts slowly: {early}");
        assert!((tr.value(0.25).unwrap() - 15.0).abs() < 1e-3);
        // A steep outgoing slope overshoots past the next value.
        tr.keys[0].ease_out = Ease::Curve {
            influence: 0.6,
            slope: 200.0,
        };
        let peak = (1..50)
            .map(|i| tr.value(i as f32 / 100.0).unwrap())
            .fold(f64::MIN, f64::max);
        assert!(peak > 20.0, "{peak}");
        tr.keys[0].hold = true;
        assert_eq!(tr.value(0.4), Some(10.0));
        assert_eq!(Track::default().value(0.3), None);
    }

    /// A change between two keys bends the curve there instead of adding a key; the keys,
    /// the other segments and the curve's ends stay; many changes at different times still
    /// leave the same keys.
    #[test]
    fn a_change_between_keys_bends_the_curve() {
        let mut tr = Track::new(
            "y",
            vec![
                Key::new(0.0, 0.0),
                Key::new(0.5, 100.0),
                Key::new(1.0, 40.0),
            ],
        );
        let other = tr.value(0.75);
        assert_eq!(tr.set_value(0.2, 70.0, 0.001), None, "no key added");
        assert_eq!(tr.keys.len(), 3);
        assert!(
            (tr.value(0.2).unwrap() - 70.0).abs() < 1e-3,
            "{:?}",
            tr.value(0.2)
        );
        assert_eq!(tr.value(0.0), Some(0.0));
        assert!((tr.value(0.5).unwrap() - 100.0).abs() < 1e-9);
        assert_eq!(tr.value(0.75), other, "the next segment as it was");
        // Dragging the value (many changes, then at other times): still three keys.
        for k in 0..40 {
            let t = 0.05 + k as f32 * 0.01;
            tr.set_value(t, 20.0 + k as f64, 0.001);
            assert!((tr.value(t).unwrap() - (20.0 + k as f64)).abs() < 1e-3);
        }
        assert_eq!(tr.keys.len(), 3);
        // On a key — that key; past the last one — a new key; after a held key — a key too.
        assert_eq!(tr.set_value(0.5, 90.0, 0.001), Some(1));
        assert_eq!(tr.keys[1].v, 90.0);
        let mut one = Track::new("y", vec![Key::new(0.2, 1.0)]);
        assert_eq!(one.set_value(0.6, 2.0, 0.001), Some(1));
        tr.keys[1].hold = true;
        assert!(tr.set_value(0.7, 5.0, 0.001).is_some());
        assert_eq!(tr.keys.len(), 4);
    }

    #[test]
    fn set_key_updates_or_inserts_in_order() {
        let mut tr = Track::new("x", vec![Key::new(0.0, 1.0), Key::new(1.0, 3.0)]);
        assert_eq!(tr.set_key(0.5, 9.0, 0.01), 1);
        assert_eq!(tr.keys.len(), 3);
        assert_eq!(tr.set_key(0.505, 7.0, 0.01), 1);
        assert_eq!(tr.keys[1].v, 7.0);
        assert_eq!(tr.key_at(1.0, 0.01), Some(2));
        let m = Motion {
            tracks: vec![tr],
            ..Default::default()
        };
        assert!(!m.is_off());
        let back: Motion = serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
        assert_eq!(back, m);
    }

    #[test]
    fn boil_changes_seed_every_n_frames() {
        let m = Motion {
            boil: 2,
            ..Default::default()
        };
        assert_eq!(m.seed_at(7, 0), 7);
        assert_eq!(m.seed_at(7, 1), 7);
        assert_ne!(m.seed_at(7, 2), 7);
        assert_eq!(Motion::default().seed_at(7, 5), 7);
    }
}
