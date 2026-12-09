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
    /// Символи й свої форми (ASCII, «Своя форма»).
    Text,
    /// Анімовані ефекти: змінюються з фазою циклу анімації.
    Motion,
    /// «Лабораторія»: фото й плівка.
    Film,
    /// Генератори: малюють власне зображення (гілки, візерунки…).
    Generate,
    /// «Лабораторія»: друк і графіка.
    Print,
    /// «Лабораторія»: скло, вода, вогонь.
    Glass,
    /// «Лабораторія»: наука й матеріали.
    Matter,
    /// «Лабораторія»: ріст і реакція-дифузія.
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
    /// Категорії «Лабораторії» (власні ефекти поза специфікацією етапу 1).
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

/// Ефекти поза «Рухом», що теж змінюються з фазою (дощ, вогонь, генератори…).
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
    /// Чи змінюється ефект із фазою анімації (документ з ним — анімований).
    pub fn animated(&self) -> bool {
        self.category == Category::Motion || MOVING.contains(&self.id)
    }
}

pub struct EffectCtx<'a> {
    pub palette: &'a Palette,
    pub seed: u64,
    /// Фаза циклу анімації 0…1 (0 — статичний кадр).
    pub phase: f32,
    /// GPU-прискорювач (якщо є); ефекти використовують його через спільні рушії.
    pub accel: Option<&'a dyn crate::Accel>,
}

pub trait Effect: Send + Sync {
    fn meta(&self) -> &EffectMeta;
    /// `p` уже пройшов `sanitize`. Вихід — того ж розміру, альфа скопійована з входу.
    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image;
}
