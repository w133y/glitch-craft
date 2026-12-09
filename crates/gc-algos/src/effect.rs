use gc_core::{ControlDef, Image, ParamMap};
use gc_palette::Palette;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Category {
    Basic,
    ErrorDiffusion,
    Ordered,
    Patterned,
    Polygon,
    Glitch,
    Special,
    Halftone,
    /// Symbols and custom shapes (ASCII, Custom Shape).
    Text,
    /// Animated effects: change with the animation cycle phase.
    Motion,
    /// Lab: photo and film.
    Film,
    /// Generators: draw their own picture (branches, patterns…).
    Generate,
    /// Lab: print and graphics.
    Print,
    /// Lab: glass, water, fire.
    Glass,
    /// Lab: science and materials.
    Matter,
    /// Lab: growth and reaction-diffusion.
    Growth,
}

#[derive(Clone, Copy, Debug)]
pub struct Features {
    pub palette: bool,
    pub depth: bool,
    pub dpi: bool,
    pub lum: bool,
}

impl Features {
    pub const ALL: Self = Self {
        palette: true,
        depth: true,
        dpi: true,
        lum: true,
    };
    pub const NONE: Self = Self {
        palette: false,
        depth: false,
        dpi: false,
        lum: false,
    };
}

pub struct EffectMeta {
    pub id: &'static str,
    pub name: &'static str,
    pub category: Category,
    pub description: &'static str,
    pub features: Features,
    pub controls: &'static [ControlDef],
}

impl Category {
    /// Lab categories (own effects outside the stage 1 spec).
    pub fn is_lab(self) -> bool {
        matches!(
            self,
            Category::Film
                | Category::Generate
                | Category::Print
                | Category::Glass
                | Category::Matter
                | Category::Growth
        )
    }
}

/// Effects outside Motion that also change with the phase (rain, fire, generators…).
const MOVING: &[&str] = &[
    "tree-branches",
    "soap-bubble",
    "water-ripples",
    "steam",
    "fire",
    "volcanic-ash",
    "aurora-shimmer",
    "radioactive-decay",
    "droste",
    "plasma-arc",
    "cell-division",
    "light-ribbons",
    "particle-flow",
    "liquid-onyx",
    "holographic-grid",
    "dappled-light",
];

impl EffectMeta {
    /// Whether the effect changes with the animation phase (a document with it is animated).
    pub fn animated(&self) -> bool {
        self.category == Category::Motion || MOVING.contains(&self.id)
    }
}

pub struct EffectCtx<'a> {
    pub palette: &'a Palette,
    pub seed: u64,
    /// Animation cycle phase 0…1 (0 — a still frame).
    pub phase: f32,
    /// GPU accelerator (if any); effects use it through the shared engines.
    pub accel: Option<&'a dyn crate::Accel>,
    /// How many times larger the image is than the one the parameters were chosen on
    /// (high-quality export). Sliders marked `px`/`per_px` are already adapted; an effect
    /// multiplies its own fixed pixel sizes by it through `px`.
    pub scale: f32,
}

impl EffectCtx<'_> {
    /// A fixed length in pixels, adapted to the resolution.
    pub fn px(&self, v: f32) -> f32 {
        v * self.scale
    }
}

pub trait Effect: Send + Sync {
    fn meta(&self) -> &EffectMeta;
    /// `p` has already passed `sanitize`. The output has the same size, alpha copied from the input.
    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image;
}
