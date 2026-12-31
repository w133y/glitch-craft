//! Settings the simple dithers, patterns and mosaics share: how strong the pattern is, which
//! way it leans and turns, how coarse it is. Every default leaves the effect as it was.
use crate::{EffectCtx, ordered};
use gc_core::params::{dial, slider, toggle};
use gc_core::{ControlDef, Image, ParamMap};

/// How far the pattern pushes colours apart: 0 — none (flat colours), below zero — inside out.
pub const STRENGTH: ControlDef = slider(
    "patternStrength",
    "Pattern Strength",
    -100.0,
    200.0,
    1.0,
    100.0,
)
.tuning();
/// Above zero lighter colours win, below — darker ones.
pub const SHIFT: ControlDef = slider("toneShift", "Tone Shift", -100.0, 100.0, 1.0, 0.0).tuning();
pub const ANGLE: ControlDef = dial("angle", "Angle", 0.0);
/// One dot of the pattern, in pixels (the picture keeps its detail).
pub const SCALE: ControlDef = slider("patternScale", "Pattern Scale", 1.0, 16.0, 1.0, 1.0)
    .within(1.0, 500.0)
    .tuning();
/// Random noise in the choice of a colour: breaks up the "worms" of error diffusion.
pub const NOISE: ControlDef = slider("noise", "Noise", 0.0, 100.0, 1.0, 0.0).tuning();
/// The error lands this many pixels away instead of next door.
pub const KERNEL_SPREAD: ControlDef = slider("kernelSpread", "Kernel Spread", 1.0, 8.0, 1.0, 1.0)
    .within(1.0, 200.0)
    .tuning();
pub const ERROR: ControlDef =
    slider("errorStrength", "Error Strength", 0.0, 200.0, 5.0, 100.0).tuning();
pub const SERPENTINE: ControlDef = toggle("serpentine", "Serpentine Scan", false);
/// How much the picture bends the waves (below zero — the other way).
pub const INFLUENCE: ControlDef =
    slider("influence", "Photo Influence", -200.0, 200.0, 1.0, 100.0).tuning();
pub const CENTER_X: ControlDef = slider("centerX", "Center X", -100.0, 100.0, 1.0, 0.0).tuning();
pub const CENTER_Y: ControlDef = slider("centerY", "Center Y", -100.0, 100.0, 1.0, 0.0).tuning();

/// The threshold engine with the pattern `t` made stronger, weaker or turned inside out
/// ([`STRENGTH`]) and moved towards light or dark ([`SHIFT`]).
pub(crate) fn threshold(
    img: &Image,
    ctx: &EffectCtx,
    p: &ParamMap,
    t: impl Fn(u32, u32) -> f32 + Sync,
) -> Image {
    let k = (p.num(STRENGTH.id) / 100.0) as f32;
    let b = (p.num(SHIFT.id) / 200.0) as f32;
    if k == 1.0 && b == 0.0 {
        return ordered::threshold(img, ctx, t);
    }
    ordered::threshold(img, ctx, |x, y| {
        ((t(x, y) - 0.5) * k + 0.5 + b).clamp(0.0, 0.999)
    })
}

/// The pattern's own coordinates: turned by an angle and made of dots of several pixels.
#[derive(Clone, Copy)]
pub(crate) struct Turn {
    s: f32,
    c: f32,
    cell: f32,
}

impl Turn {
    /// By the effect's [`ANGLE`] (and [`SCALE`], if it has one).
    pub(crate) fn of(ctx: &EffectCtx, p: &ParamMap) -> Self {
        let n = p.num(SCALE.id) as f32;
        // One pixel stays one pixel at any resolution, as the pattern always was.
        let cell = if n > 1.0 {
            (n * ctx.scale).round().max(1.0)
        } else {
            1.0
        };
        let (s, c) = (p.num(ANGLE.id) as f32).to_radians().sin_cos();
        Self { s, c, cell }
    }

    /// The pixel's place in the pattern.
    pub(crate) fn at(&self, x: u32, y: u32) -> (i64, i64) {
        if self.s == 0.0 && self.c == 1.0 {
            let n = self.cell as u32;
            return ((x / n) as i64, (y / n) as i64);
        }
        let (u, v) = self.point(x as f32 + 0.5, y as f32 + 0.5);
        (
            (u / self.cell).floor() as i64,
            (v / self.cell).floor() as i64,
        )
    }

    /// The same for a point, without the dots.
    pub(crate) fn point(&self, x: f32, y: f32) -> (f32, f32) {
        (x * self.c + y * self.s, y * self.c - x * self.s)
    }
}

/// A value of the square matrix `m` of side `n` at a (possibly negative) place.
pub(crate) fn cell_of(m: &[f32], n: usize, (x, y): (i64, i64)) -> f32 {
    let k = n as i64;
    m[y.rem_euclid(k) as usize * n + x.rem_euclid(k) as usize]
}

/// The centre set by [`CENTER_X`] and [`CENTER_Y`] (0 — the middle of the picture).
pub(crate) fn centre(p: &ParamMap, w: u32, h: u32) -> (f32, f32) {
    let at = |id: &str, size: u32| size as f32 / 2.0 * (1.0 + (p.num(id) / 100.0) as f32);
    (at(CENTER_X.id, w), at(CENTER_Y.id, h))
}
