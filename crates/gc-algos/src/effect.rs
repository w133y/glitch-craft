use gc_core::{ControlDef, Image, ParamMap};
use gc_palette::Palette;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Category {
    Basic,
    ErrorDiffusion,
    Ordered,
    Patterned,
    Polygon,
    /// Glitches: corrupted data, sorted pixels, broken screens.
    Glitch,
    /// Dithering that runs line by line (1D diffusion, scanline and wave modulation).
    LineDither,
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
    /// Lab: geometric drawings on the structure of the picture.
    Geometry,
    /// Lab: dirt and wear drawn over the picture (dust, stains, rust…).
    Grime,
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
    /// Categories of effects that work on the picture itself (film, print, materials, growth…)
    /// rather than reducing it to a palette.
    pub fn is_lab(self) -> bool {
        matches!(
            self,
            Category::Film
                | Category::Generate
                | Category::Print
                | Category::Glass
                | Category::Matter
                | Category::Growth
                | Category::Geometry
                | Category::Grime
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
    "contour-nodes",
    "drafting-marks",
    "editorial-grid",
    "color-curtain",
    "pixel-memory",
    "isolines",
    "circle-packing",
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
    /// Edits of single particles (particle effects taken apart into objects).
    pub objects: Option<&'a gc_core::Objects>,
    /// Collects where each particle was drawn, for picking it on the canvas.
    pub probe: Option<&'a std::sync::Mutex<Vec<ObjHit>>>,
}

/// Where a particle was drawn: its number, centre and radius in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ObjHit {
    pub i: u32,
    pub x: f32,
    pub y: f32,
    pub r: f32,
}

/// How a single particle is moved and resized.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ObjMove {
    pub dx: f32,
    pub dy: f32,
    pub scale: f32,
}

impl ObjMove {
    pub fn at(&self, p: (f32, f32)) -> (f32, f32) {
        (p.0 + self.dx, p.1 + self.dy)
    }
}

impl EffectCtx<'_> {
    /// A fixed length in pixels, adapted to the resolution.
    pub fn px(&self, v: f32) -> f32 {
        v * self.scale
    }

    /// The edit of particle `i` in a `w`×`h` picture; `None` — it is hidden.
    pub fn object(&self, i: u32, w: f32, h: f32) -> Option<ObjMove> {
        match self.objects.and_then(|o| o.get(i)) {
            Some(e) if e.hidden => None,
            Some(e) => Some(ObjMove {
                dx: e.dx * w,
                dy: e.dy * h,
                scale: e.scale.clamp(0.0, 20.0),
            }),
            None => Some(ObjMove {
                dx: 0.0,
                dy: 0.0,
                scale: 1.0,
            }),
        }
    }

    /// Particle `i`'s own animation phase (sped up or stopped).
    pub fn object_phase(&self, i: u32, phase: f32) -> f32 {
        self.objects
            .and_then(|o| o.get(i))
            .map_or(phase, |e| e.phase(phase))
    }

    /// Note where particle `i` was drawn (only while picking).
    pub fn mark(&self, i: u32, x: f32, y: f32, r: f32) {
        if let Some(p) = self.probe
            && let Ok(mut v) = p.lock()
        {
            v.push(ObjHit { i, x, y, r });
        }
    }
}

pub trait Effect: Send + Sync {
    fn meta(&self) -> &EffectMeta;
    /// `p` has already passed `sanitize`. The output has the same size, alpha copied from the input.
    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image;
}
