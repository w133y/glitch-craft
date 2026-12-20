use gc_core::{ControlDef, Image, ParamMap};
use gc_palette::Palette;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Category {
    Basic,
    /// Dithering: error diffusion, ordered matrices and noise, line by line (1D diffusion,
    /// scanline and wave modulation).
    Dither,
    Patterned,
    Polygon,
    /// Glitches: corrupted data, sorted pixels, broken screens.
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

/// Where an object was drawn: its number, centre and radius in pixels; a cell of a layout
/// also has its half width and height (`hw`, `hh`; 0 — a round particle).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ObjHit {
    pub i: u32,
    pub x: f32,
    pub y: f32,
    pub r: f32,
    pub hw: f32,
    pub hh: f32,
    /// Edited: it lies over the untouched ones (picked first where they overlap).
    pub top: bool,
}

impl ObjHit {
    /// A rectangle (a cell), not a round particle.
    pub fn is_rect(&self) -> bool {
        self.hw > 0.0 && self.hh > 0.0
    }
}

/// How a single object is moved, resized and restyled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ObjMove {
    pub dx: f32,
    pub dy: f32,
    pub scale: f32,
    /// Width and height factors, `scale` included.
    pub sx: f32,
    pub sy: f32,
    /// The effect's own look (a number in its list of fills), if changed.
    pub fill: Option<u8>,
    /// Its own colour (0…1), if changed.
    pub color: Option<[f32; 3]>,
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
            Some(e) => {
                let scale = e.scale.clamp(0.0, 20.0);
                Some(ObjMove {
                    dx: e.dx * w,
                    dy: e.dy * h,
                    scale,
                    sx: (scale * e.sx).clamp(0.0, 20.0),
                    sy: (scale * e.sy).clamp(0.0, 20.0),
                    fill: e.fill,
                    color: e.color.map(|c| c.map(|v| v as f32 / 255.0)),
                })
            }
            None => Some(ObjMove {
                dx: 0.0,
                dy: 0.0,
                scale: 1.0,
                sx: 1.0,
                sy: 1.0,
                fill: None,
                color: None,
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
            v.push(ObjHit {
                i,
                x,
                y,
                r,
                top: self.edited(i),
                ..Default::default()
            });
        }
    }

    /// Note where cell `i` was drawn: its centre and half width and height.
    pub fn mark_rect(&self, i: u32, x: f32, y: f32, hw: f32, hh: f32) {
        if let Some(p) = self.probe
            && let Ok(mut v) = p.lock()
        {
            v.push(ObjHit {
                i,
                x,
                y,
                r: hw.max(hh),
                hw,
                hh,
                top: self.edited(i),
            });
        }
    }

    /// Whether object `i` has its own edit (it is drawn over the untouched ones).
    pub fn edited(&self, i: u32) -> bool {
        self.objects.and_then(|o| o.get(i)).is_some()
    }
}

pub trait Effect: Send + Sync {
    fn meta(&self) -> &EffectMeta;
    /// `p` has already passed `sanitize`. The output has the same size, alpha copied from the input.
    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image;
    /// The cell the effect draws in (width, height), on a grid from the top left corner, for
    /// sanitized parameters `p`; `None` — it does not draw in cells.
    fn cell(&self, _p: &ParamMap) -> Option<(u32, u32)> {
        None
    }
}
