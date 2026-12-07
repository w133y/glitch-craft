//! Реалізація `gc_algos::Accel` на GPU.
use crate::{Gpu, Uniforms, groups};
use gc_algos::Accel;
use gc_core::Image;
use gc_palette::Palette;
use std::sync::Arc;

pub struct GpuAccel {
    pub gpu: Arc<Gpu>,
}

impl GpuAccel {
    pub fn new(gpu: Arc<Gpu>) -> Self {
        Self { gpu }
    }
}

fn palette_buf(pal: &Palette) -> Vec<[f32; 4]> {
    pal.colors
        .iter()
        .map(|c| {
            let f = c.to_f32();
            [f[0], f[1], f[2], c.luma()]
        })
        .collect()
}

impl Accel for GpuAccel {
    fn pattern_dither(&self, img: &Image, pal: &Palette, t: &[f32]) -> Option<Image> {
        let (w, h) = img.dimensions();
        if w == 0 || h == 0 || pal.colors.is_empty() || t.len() != (w * h) as usize {
            return None;
        }
        let g = &self.gpu;
        let src = g.image(img)?;
        let palb = g.data(&palette_buf(pal))?;
        let thr = g.data(t)?;
        let dst = g.scratch(w as u64 * h as u64 * 4)?;
        let pl = g.pipeline("dither", include_str!("shaders/dither.wgsl"));
        let mut job = g.job();
        let u = Uniforms::new().u(w).u(h).u(pal.colors.len() as u32);
        job.dispatch(&pl, &u, &[&src, &palb, &thr, &dst], groups(w, h));
        job.read_image(&dst, w, h)
    }
}
