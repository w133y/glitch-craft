use crate::{Effect, basic, diffusion, halftone, ordered, patterned, polygon, shapes};

static ALL: &[&dyn Effect] = &[
    &basic::ColorSeparation,
    &basic::Original,
    &diffusion::ARTIFACT_MODULATION,
    &diffusion::ATKINSON,
    &diffusion::BURKES,
    &diffusion::Cracked,
    &diffusion::FLOYD_STEINBERG,
    &diffusion::Fractal,
    &diffusion::Gaussian,
    &diffusion::JJN,
    &diffusion::Ostromukhov,
    &diffusion::SIERRA_LITE,
    &diffusion::SIERRA,
    &diffusion::STEVENSON_ARCE,
    &diffusion::STUCKI,
    &diffusion::TWO_ROW_SIERRA,
    &diffusion::VortexDiffusion,
    &ordered::BayerMatrix,
    &ordered::BayerVoid,
    &ordered::BitTone,
    &ordered::Mosaic,
    &ordered::RandomOrdered,
    &patterned::BlockTone,
    &patterned::Camo,
    &patterned::Checkers,
    &patterned::Crosshatch,
    &patterned::Diamond,
    &patterned::Gridlock,
    &patterned::PrintPattern,
    &patterned::Stippling,
    &shapes::CircleGrid,
    &shapes::DiamondGrid,
    &shapes::HeartGrid,
    &shapes::PopTone,
    &shapes::SquareMosaic,
    &polygon::HexaPoly,
    &polygon::LowPoly,
    &polygon::PentaPoly,
    &polygon::TriPoly,
    &halftone::Halftone,
];

pub fn all() -> &'static [&'static dyn Effect] {
    ALL
}

pub fn get(id: &str) -> Option<&'static dyn Effect> {
    ALL.iter().copied().find(|e| e.meta().id == id)
}
