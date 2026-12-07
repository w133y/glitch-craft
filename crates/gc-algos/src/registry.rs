use crate::{Effect, basic, diffusion};

static ALL: &[&dyn Effect] = &[
    &basic::ColorSeparation,
    &basic::Original,
    &diffusion::ARTIFACT_MODULATION,
    &diffusion::ATKINSON,
    &diffusion::BURKES,
    &diffusion::FLOYD_STEINBERG,
    &diffusion::JJN,
    &diffusion::SIERRA_LITE,
    &diffusion::SIERRA,
    &diffusion::STEVENSON_ARCE,
    &diffusion::STUCKI,
    &diffusion::TWO_ROW_SIERRA,
];

pub fn all() -> &'static [&'static dyn Effect] {
    ALL
}

pub fn get(id: &str) -> Option<&'static dyn Effect> {
    ALL.iter().copied().find(|e| e.meta().id == id)
}
