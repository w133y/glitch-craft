//! Particles taken apart into objects: edits of single particles over a particle effect. The
//! effect still draws and animates every particle; an edited one is moved, resized, slowed down,
//! stopped or hidden on its own path.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Objects {
    /// Taken apart: particles are picked and edited one by one.
    pub on: bool,
    /// By particle number.
    pub edits: BTreeMap<u32, ObjEdit>,
}

impl Objects {
    pub fn is_off(&self) -> bool {
        !self.on && self.edits.is_empty()
    }

    /// The edit of particle `i` while taken apart.
    pub fn get(&self, i: u32) -> Option<&ObjEdit> {
        if self.on { self.edits.get(&i) } else { None }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ObjEdit {
    /// The offset as a share of the picture's width and height (the same at any size).
    pub dx: f32,
    pub dy: f32,
    pub scale: f32,
    pub hidden: bool,
    /// Whole times as fast as the rest (the loop stays seamless); 0 — stands still at `hold`.
    pub speed: u32,
    /// The animation phase a stopped particle keeps.
    pub hold: f32,
}

impl Default for ObjEdit {
    fn default() -> Self {
        Self {
            dx: 0.0,
            dy: 0.0,
            scale: 1.0,
            hidden: false,
            speed: 1,
            hold: 0.0,
        }
    }
}

impl ObjEdit {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// The particle's own animation phase.
    pub fn phase(&self, phase: f32) -> f32 {
        match self.speed {
            0 => self.hold,
            1 => phase,
            s => (phase * s as f32).fract(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_apply_only_while_taken_apart_and_round_trip() {
        let mut o = Objects::default();
        assert!(o.is_off());
        o.edits.insert(
            3,
            ObjEdit {
                dx: 0.1,
                speed: 0,
                hold: 0.25,
                ..Default::default()
            },
        );
        assert!(
            o.get(3).is_none(),
            "assembled back: edits are kept but not used"
        );
        o.on = true;
        let e = o.get(3).unwrap();
        assert_eq!(e.phase(0.9), 0.25);
        assert_eq!(
            ObjEdit {
                speed: 2,
                ..Default::default()
            }
            .phase(0.75),
            0.5
        );
        let json = serde_json::to_string(&o).unwrap();
        assert_eq!(serde_json::from_str::<Objects>(&json).unwrap(), o);
    }
}
