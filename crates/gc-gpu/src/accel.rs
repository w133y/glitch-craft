//! The GPU implementation of `gc_algos::Accel`.
use crate::{Gpu, Uniforms, groups};
use gc_algos::Accel;
use gc_core::{Adjustments, BlendMode, Chromatic, EpsilonGlow, Image, Mask, Tint};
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

const ADJUST: &str = include_str!("shaders/adjust.wgsl");
const BLEND: &str = concat!(
    include_str!("shaders/blend_fns.wgsl"),
    include_str!("shaders/blend.wgsl")
);
const TINT: &str = concat!(
    include_str!("shaders/blend_fns.wgsl"),
    include_str!("shaders/tint.wgsl")
);
const GLOW: &str = include_str!("shaders/glow.wgsl");

fn mode_index(mode: BlendMode) -> u32 {
    BlendMode::ALL.iter().position(|&b| b == mode).unwrap_or(0) as u32
}

/// Uniform parameters of the adjustment kernel; derived values are computed here, as in the CPU code.
fn adjust_uniforms(w: u32, h: u32, op: u32, r: u32, amount: f32, a: &Adjustments) -> Uniforms {
    let hue = a.hue.rem_euclid(360.0) != 0.0;
    let m = gc_algos::adjust::hue_matrix(a.hue);
    Uniforms::new()
        .u(w)
        .u(h)
        .u(op)
        .u(r)
        .f(amount)
        .f(a.brightness / 100.0)
        .f(a.contrast / 100.0)
        .f(100.0 / a.gamma.max(1.0))
        .f(a.shadows / 50.0 - 1.0)
        .f(a.highlights / 50.0 - 1.0)
        .f(2f32.powf((50.0 - a.midtones) / 50.0))
        .f(a.saturation / 100.0)
        .u(hue as u32)
        .f(m[0][0])
        .f(m[0][1])
        .f(m[0][2])
        .f(m[1][0])
        .f(m[1][1])
        .f(m[1][2])
        .f(m[2][0])
        .f(m[2][1])
        .f(m[2][2])
        .u(a.grayscale as u32)
        .u(a.threshold as u32)
        .f(a.threshold_level / 100.0)
        .f(a.threshold_smoothing / 100.0)
        .u(a.invert as u32)
        .u((a.saturation != 100.0) as u32)
        .u(!a.curves.is_identity() as u32)
}

/// Runs adjustment kernel passes over three f32 buffers.
struct AdjustRun<'a> {
    pl: Arc<wgpu::ComputePipeline>,
    src: &'a wgpu::Buffer,
    bufs: &'a [wgpu::Buffer; 3],
    out: &'a wgpu::Buffer,
    /// Curve tables (3 × 256 f32).
    curves: &'a wgpu::Buffer,
    a: &'a Adjustments,
    w: u32,
    h: u32,
}

impl AdjustRun<'_> {
    /// Pass `op`: reads buffer `x` (binding a), writes `y` (binding b) or `out`.
    fn pass(&self, job: &mut crate::Job, op: u32, r: u32, amount: f32, x: usize, y: usize) {
        let u = adjust_uniforms(self.w, self.h, op, r, amount, self.a);
        job.dispatch(
            &self.pl,
            &u,
            &[
                self.src,
                &self.bufs[x],
                &self.bufs[y],
                self.out,
                self.curves,
            ],
            groups(self.w, self.h),
        );
    }

    /// A Gaussian (3 box passes over rows and columns) from buffer `from` through the other two; the result index.
    fn blur(&self, job: &mut crate::Job, from: usize, sigma: f32) -> usize {
        let radii = gc_algos::util::gauss_box_radii(sigma);
        let others: Vec<usize> = (0..3).filter(|&i| i != from).collect();
        let (mut cur, mut next) = (from, others[0]);
        for op in [2u32, 3] {
            for &r in &radii {
                self.pass(job, op, r as u32, 0.0, cur, next);
                let after = if next == others[0] {
                    others[1]
                } else {
                    others[0]
                };
                cur = next;
                next = after;
            }
        }
        cur
    }
}

impl GpuAccel {
    /// The tint/chromatic kernel: one pass `src → dst`.
    fn tint_pass(&self, img: &Image, u: Uniforms) -> Option<Image> {
        let (w, h) = img.dimensions();
        if w == 0 || h == 0 {
            return None;
        }
        let g = &self.gpu;
        let src = g.image(img)?;
        let dst = g.scratch(w as u64 * h as u64 * 4)?;
        let pl = g.pipeline("tint", TINT)?;
        let mut job = g.job();
        job.dispatch(&pl, &u, &[&src, &dst], groups(w, h));
        job.read_image(&dst, w, h)
    }
}

impl Accel for GpuAccel {
    fn tint(&self, img: &Image, t: &Tint) -> Option<Image> {
        let k = (t.opacity / 100.0).clamp(0.0, 1.0);
        if !t.enabled || k == 0.0 {
            return Some(img.clone());
        }
        let c = t.color.to_f32();
        let (w, h) = img.dimensions();
        let u = Uniforms::new()
            .u(w)
            .u(h)
            .u(0)
            .u(mode_index(t.blend))
            .f(k)
            .f(c[0])
            .f(c[1])
            .f(c[2])
            .i(0)
            .i(0)
            .i(0);
        self.tint_pass(img, u)
    }

    fn chromatic(&self, img: &Image, c: &Chromatic) -> Option<Image> {
        let sh =
            [c.red, c.green, c.blue].map(|v| ((v - 50.0) / 50.0 * c.max_displace).round() as i32);
        if !c.enabled || sh == [0; 3] {
            return Some(img.clone());
        }
        let (w, h) = img.dimensions();
        let u = Uniforms::new()
            .u(w)
            .u(h)
            .u(1)
            .u(0)
            .f(0.0)
            .f(0.0)
            .f(0.0)
            .f(0.0)
            .i(sh[0])
            .i(sh[1])
            .i(sh[2]);
        self.tint_pass(img, u)
    }

    fn glow(&self, img: &Image, eg: &EpsilonGlow) -> Option<Image> {
        let (w, h) = img.dimensions();
        let Some(plan) = gc_algos::postfx::glow_plan(eg, w, h) else {
            return Some(img.clone());
        };
        let g = &self.gpu;
        let taps: Vec<[f32; 4]> = plan
            .taps
            .iter()
            .map(|&(x, y, wt)| [x as f32, y as f32, wt, 0.0])
            .collect();
        let src = g.image(img)?;
        let tb = g.data(&taps)?;
        let cells = plan.sw as u64 * plan.sh as u64 * 16;
        let small = g.scratch(cells)?;
        let glow = g.scratch(cells)?;
        let dst = g.scratch(w as u64 * h as u64 * 4)?;
        let pl = g.pipeline("glow", GLOW)?;
        let mut job = g.job();
        for op in 0..3u32 {
            let u = Uniforms::new()
                .u(w)
                .u(h)
                .u(plan.sw)
                .u(plan.sh)
                .u(plan.f)
                .u(op)
                .u(taps.len() as u32)
                .f(plan.t0)
                .f(plan.t1)
                .f(plan.norm)
                .f(plan.gain);
            let grid = if op == 2 {
                groups(w, h)
            } else {
                groups(plan.sw, plan.sh)
            };
            job.dispatch(&pl, &u, &[&src, &tb, &small, &glow, &dst], grid);
        }
        job.read_image(&dst, w, h)
    }

    fn adjust(&self, img: &Image, a: &Adjustments) -> Option<Image> {
        if a.is_identity() {
            return Some(img.clone());
        }
        let (w, h) = img.dimensions();
        if w == 0 || h == 0 {
            return None;
        }
        let g = &self.gpu;
        let px = w as u64 * h as u64;
        let src = g.image(img)?;
        let spatial = a.denoise > 0.0 || a.blur > 0.0 || a.sharpen > 0.0;
        // Intermediate f32 buffers are needed only for spatial operations.
        let size = if spatial { px * 16 } else { 16 };
        let bufs = [g.scratch(size)?, g.scratch(size)?, g.scratch(size)?];
        let out = g.scratch(px * 4)?;
        let tables: Vec<f32> = a.curves.tables().concat();
        let curves = g.data(&tables)?;
        let r = AdjustRun {
            pl: g.pipeline("adjust", ADJUST)?,
            src: &src,
            bufs: &bufs,
            out: &out,
            curves: &curves,
            a,
            w,
            h,
        };
        let mut job = g.job();
        if !spatial {
            r.pass(&mut job, 6, 0, 0.0, 0, 1);
            return job.read_image(&out, w, h);
        }
        r.pass(&mut job, 0, 0, 0.0, 0, 1);
        // cur — the index of the buffer with the current result.
        let mut cur = 0usize;
        if a.denoise > 0.0 {
            let to = (cur + 1) % 3;
            r.pass(&mut job, 1, 0, (a.denoise / 100.0).min(1.0), cur, to);
            cur = to;
        }
        if a.blur > 0.0 {
            cur = r.blur(&mut job, cur, a.blur / 10.0);
        }
        if a.sharpen > 0.0 {
            let soft = r.blur(&mut job, cur, 1.0);
            r.pass(&mut job, 4, 0, a.sharpen / 50.0, cur, soft);
        }
        r.pass(&mut job, 5, 0, 0.0, cur, (cur + 1) % 3);
        job.read_image(&out, w, h)
    }

    fn mix(
        &self,
        acc: &Image,
        out: &Image,
        mode: BlendMode,
        opacity: f32,
        mask: Option<&Mask>,
    ) -> Option<Image> {
        let (w, h) = acc.dimensions();
        if out.dimensions() != (w, h) || w == 0 || h == 0 {
            return None;
        }
        let g = &self.gpu;
        let a = g.image(acc)?;
        let o = g.image(out)?;
        let m = match mask {
            Some(m) if m.width == w && m.height == h && m.data.len() == (w * h) as usize => {
                g.data(&m.data)?
            }
            Some(_) => return None,
            None => g.scratch(16)?,
        };
        let dst = g.scratch(w as u64 * h as u64 * 4)?;
        let mode_ix = mode_index(mode);
        let u = Uniforms::new()
            .u(w)
            .u(h)
            .u(mode_ix)
            .f(opacity)
            .u(mask.is_some() as u32);
        let pl = g.pipeline("blend", BLEND)?;
        let mut job = g.job();
        job.dispatch(&pl, &u, &[&a, &o, &m, &dst], groups(w, h));
        job.read_image(&dst, w, h)
    }

    fn pattern_dither(&self, img: &Image, pal: &Palette, t: &[f32]) -> Option<Image> {
        let (w, h) = img.dimensions();
        if w == 0
            || h == 0
            || pal.colors.is_empty()
            || pal.colors.len() > 256
            || t.len() != (w * h) as usize
        {
            return None;
        }
        let g = &self.gpu;
        let src = g.image(img)?;
        let palb = g.data(&palette_buf(pal))?;
        let thr = g.data(t)?;
        let dst = g.scratch(w as u64 * h as u64 * 4)?;
        let pl = g.pipeline("dither", include_str!("shaders/dither.wgsl"))?;
        let mut job = g.job();
        let u = Uniforms::new().u(w).u(h).u(pal.colors.len() as u32);
        job.dispatch(&pl, &u, &[&src, &palb, &thr, &dst], groups(w, h));
        job.read_image(&dst, w, h)
    }
}
