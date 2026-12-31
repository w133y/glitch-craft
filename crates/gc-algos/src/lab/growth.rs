//! Wave 5 — growth and reaction-diffusion: Turing patterns (Gray–Scott), animal
//! markings, mycelium, anisotropic diffusion, differential growth and predator–prey.
//! The simulations run on a grid tied to the shorter side of the frame, so the preview
//! and the export give the same pattern.
use super::{
    Rng, Src, blur1, gradient, luma, luma_of, mix3, pct, ramp, ramp_colors, render, sample1,
    smoothstep, stamp_segment, thin_film, voronoi,
};
use crate::util::{hash2, value_noise};
use crate::{Category, Effect, EffectCtx, EffectMeta, Features};
use gc_core::params::{dropdown, slider};
use gc_core::{Image, ParamMap};
use rayon::prelude::*;

const PAL: Features = Features {
    palette: true,
    depth: false,
    dpi: false,
    lum: false,
};

fn too_small(img: &Image) -> bool {
    img.width() < 2 || img.height() < 2
}

#[inline]
fn rgb3(c: [f32; 4]) -> [f32; 3] {
    [c[0], c[1], c[2]]
}

/// Grid size: `cells` cells per shorter side of the frame — but no more cells in all than
/// twice a square frame has (a thin strip or a panorama would make the grid, and the time
/// it takes, many times larger: 3×200 pixels — 380×25 000 cells).
fn grid_dims(w: u32, h: u32, cells: f32) -> (usize, usize) {
    let (wf, hf) = (w as f32, h as f32);
    let s = (cells / wf.min(hf)).min((2.0 * cells * cells / (wf * hf)).sqrt());
    (
        ((w as f32 * s).round() as usize).max(8),
        ((h as f32 * s).round() as usize).max(8),
    )
}

/// Photo luminance averaged to the `gw×gh` grid.
fn luma_grid(src: &Src, gw: usize, gh: usize) -> Vec<f32> {
    let (w, h) = (src.w, src.h);
    let l = blur1(&luma_of(src), w, h, (w as f32 / gw as f32) * 0.6);
    (0..gw * gh)
        .map(|i| {
            let (x, y) = ((i % gw) as f32 + 0.5, (i / gw) as f32 + 0.5);
            sample1(&l, w, h, x * w as f32 / gw as f32, y * h as f32 / gh as f32)
        })
        .collect()
}

/// Grid value at a frame pixel (bilinear).
#[inline]
fn grid_at(v: &[f32], gw: usize, gh: usize, w: f32, h: f32, x: u32, y: u32) -> f32 {
    sample1(
        v,
        gw,
        gh,
        (x as f32 + 0.5) * gw as f32 / w,
        (y as f32 + 0.5) * gh as f32 / h,
    )
}

/// Gray–Scott reaction-diffusion (DA = 1, DB = 0.5, step 1). A 3×3 Laplacian with
/// weights `(wx, wy)` for the axis neighbours (anisotropy) and 0.05 on the diagonals.
/// Returns field B.
fn gray_scott(
    gw: usize,
    gh: usize,
    feed: &[f32],
    kill: f32,
    steps: usize,
    seed_b: Vec<f32>,
    (wx, wy): (f32, f32),
) -> Vec<f32> {
    let n = gw * gh;
    let mut b = seed_b;
    let mut a: Vec<f32> = b.iter().map(|v| 1.0 - (v * 2.0).min(0.5)).collect();
    let (mut na, mut nb) = (vec![0.0f32; n], vec![0.0f32; n]);
    const WD: f32 = 0.05;
    let wc = 2.0 * wx + 2.0 * wy + 4.0 * WD;
    for _ in 0..steps {
        na.par_chunks_mut(gw)
            .zip(nb.par_chunks_mut(gw))
            .enumerate()
            .with_min_len(8)
            .for_each(|(y, (ra, rb))| {
                let ym = y.saturating_sub(1) * gw;
                let yp = (y + 1).min(gh - 1) * gw;
                let yc = y * gw;
                let (am, ac, ap) = (&a[ym..ym + gw], &a[yc..yc + gw], &a[yp..yp + gw]);
                let (bm, bc, bp) = (&b[ym..ym + gw], &b[yc..yc + gw], &b[yp..yp + gw]);
                let fr = &feed[yc..yc + gw];
                let cell = |x: usize, xm: usize, xp: usize| {
                    let lap = |m: &[f32], c: &[f32], p: &[f32]| {
                        wx * (c[xm] + c[xp])
                            + wy * (m[x] + p[x])
                            + WD * (m[xm] + m[xp] + p[xm] + p[xp])
                            - wc * c[x]
                    };
                    let (av, bv, f) = (ac[x], bc[x], fr[x]);
                    let abb = av * bv * bv;
                    (
                        (av + lap(am, ac, ap) - abb + f * (1.0 - av)).clamp(0.0, 1.0),
                        (bv + 0.5 * lap(bm, bc, bp) + abb - (kill + f) * bv).clamp(0.0, 1.0),
                    )
                };
                // The edge columns clamp; the rest runs over shifted slices of equal length
                // (no bounds checks, so it vectorises) — the same arithmetic in the same order.
                (ra[0], rb[0]) = cell(0, 0, 1.min(gw - 1));
                let e = gw - 1;
                (ra[e], rb[e]) = cell(e, e.saturating_sub(1), e);
                if gw > 2 {
                    let n = gw - 2;
                    fn sh(s: &[f32], o: usize) -> &[f32] {
                        &s[o..o + s.len() - 2]
                    }
                    let (aml, amc, amr) = (sh(am, 0), sh(am, 1), sh(am, 2));
                    let (acl, acc, acr) = (sh(ac, 0), sh(ac, 1), sh(ac, 2));
                    let (apl, apc, apr) = (sh(ap, 0), sh(ap, 1), sh(ap, 2));
                    let (bml, bmc, bmr) = (sh(bm, 0), sh(bm, 1), sh(bm, 2));
                    let (bcl, bcc, bcr) = (sh(bc, 0), sh(bc, 1), sh(bc, 2));
                    let (bpl, bpc, bpr) = (sh(bp, 0), sh(bp, 1), sh(bp, 2));
                    let f = sh(fr, 1);
                    let (oa, ob) = (&mut ra[1..1 + n], &mut rb[1..1 + n]);
                    for i in 0..n {
                        let la = wx * (acl[i] + acr[i])
                            + wy * (amc[i] + apc[i])
                            + WD * (aml[i] + amr[i] + apl[i] + apr[i])
                            - wc * acc[i];
                        let lb = wx * (bcl[i] + bcr[i])
                            + wy * (bmc[i] + bpc[i])
                            + WD * (bml[i] + bmr[i] + bpl[i] + bpr[i])
                            - wc * bcc[i];
                        let (av, bv, fv) = (acc[i], bcc[i], f[i]);
                        let abb = av * bv * bv;
                        oa[i] = (av + la - abb + fv * (1.0 - av)).clamp(0.0, 1.0);
                        ob[i] = (bv + 0.5 * lb + abb - (kill + fv) * bv).clamp(0.0, 1.0);
                    }
                }
            });
        std::mem::swap(&mut a, &mut na);
        std::mem::swap(&mut b, &mut nb);
    }
    b
}

/// Initial B "seeds", more often on light areas.
fn seeds(lg: &[f32], gw: usize, gh: usize, density: f32, infl: f32, seed: u64) -> Vec<f32> {
    let mut b = vec![0.0f32; gw * gh];
    // 6×6 squares on a step of 8: smaller ones die out in spots mode.
    let (stride, bs) = (8, 6);
    for by in 0..gh.div_ceil(stride) {
        for bx in 0..gw.div_ceil(stride) {
            let (cx, cy) = ((bx * stride + 1).min(gw - 1), (by * stride + 1).min(gh - 1));
            let l = lg[cy * gw + cx];
            let p = density * (1.0 - infl * 0.6 + infl * 1.2 * l);
            if hash2(bx as u32, by as u32, seed) < p {
                for dy in 0..bs {
                    for dx in 0..bs {
                        let (x, y) = ((cx + dx).min(gw - 1), (cy + dy).min(gh - 1));
                        b[y * gw + x] = 1.0;
                    }
                }
            }
        }
    }
    b
}

/// (feed, kill) for a pattern name.
fn preset(name: &str) -> (f32, f32) {
    match name {
        "stripes" => (0.055, 0.062),
        "maze" => (0.029, 0.057),
        "holes" => (0.039, 0.058),
        "worms" => (0.078, 0.061),
        _ => (0.0367, 0.0649),
    }
}

// ---------- Turing patterns ----------

pub struct TuringPatterns;

static TURING_META: EffectMeta = EffectMeta {
    id: "turing-patterns",
    name: "Turing Patterns",
    category: Category::Growth,
    description: "Reaction-diffusion grows spots, stripes or mazes; the photo's brightness seeds and steers the pattern.",
    features: PAL,
    controls: &[
        dropdown(
            "pattern",
            "Pattern",
            &["spots", "stripes", "maze", "holes", "worms"],
            "stripes",
        ),
        slider("size", "Pattern Size", 0.0, 100.0, 1.0, 40.0).within(-40.0, 125.0),
        slider("time", "Time", 0.0, 100.0, 1.0, 60.0).within(0.0, 300.0),
        slider("influence", "Photo Influence", 0.0, 100.0, 1.0, 50.0),
        slider("softness", "Softness", 0.0, 100.0, 1.0, 30.0),
        dropdown("colors", "Colours", &["photo", "ink", "palette"], "photo"),
    ],
};

/// Number of steps for "Time" 0…100.
fn steps_of(p: &ParamMap, max: f32) -> usize {
    (60.0 + pct(p, "time").powf(1.3) * max) as usize
}

impl Effect for TuringPatterns {
    fn meta(&self) -> &EffectMeta {
        &TURING_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = img.dimensions();
        let src = Src::new(img);
        let cells = 380.0 - 290.0 * pct(p, "size");
        let (gw, gh) = grid_dims(w, h, cells);
        let lg = luma_grid(&src, gw, gh);
        let infl = pct(p, "influence");
        let (f0, k) = preset(p.text("pattern"));
        let feed: Vec<f32> = lg.iter().map(|l| f0 + (l - 0.5) * infl * 0.012).collect();
        // Spots grow by division slowly — they get more seeds.
        let density = if p.text("pattern") == "spots" {
            0.2
        } else {
            0.12
        };
        let b0 = seeds(&lg, gw, gh, density, infl, ctx.seed);
        let b = gray_scott(gw, gh, &feed, k, steps_of(p, 4000.0), b0, (0.2, 0.2));
        let soft = pct(p, "softness");
        let (lo, hi) = (0.2 - 0.12 * soft - 0.02, 0.2 + 0.1 * soft + 0.02);
        let mode = p.text("colors");
        let pal = ramp_colors(ctx.palette);
        let (wf, hf) = (w as f32, h as f32);
        render(img, |x, y| {
            let v = grid_at(&b, gw, gh, wf, hf, x, y);
            let m = smoothstep(lo, hi, v);
            let ph = rgb3(src.at(x as i32, y as i32));
            match mode {
                "ink" => mix3([0.95, 0.93, 0.88], [0.08, 0.08, 0.1], m),
                "palette" => ramp(&pal, 1.0 - m),
                _ => mix3(ph.map(|c| c * 0.85 + 0.15), ph.map(|c| c * 0.22), m),
            }
        })
    }
}

// ---------- Animal markings ----------

pub struct AnimalCoat;

static COAT_META: EffectMeta = EffectMeta {
    id: "animal-coat",
    name: "Animal Coat",
    category: Category::Growth,
    description: "Grows a cheetah, leopard, tiger, zebra or giraffe coat over the picture, shaded by the photo.",
    features: Features::NONE,
    controls: &[
        dropdown(
            "animal",
            "Animal",
            &["leopard", "cheetah", "tiger", "zebra", "giraffe"],
            "leopard",
        ),
        slider("size", "Pattern Size", 0.0, 100.0, 1.0, 40.0).within(-40.0, 125.0),
        slider("time", "Time", 0.0, 100.0, 1.0, 60.0).within(0.0, 300.0),
        slider("photo", "Photo", 0.0, 100.0, 1.0, 45.0),
        slider("fur", "Fur", 0.0, 100.0, 1.0, 40.0),
        slider("angle", "Angle", 0.0, 180.0, 1.0, 0.0),
    ],
};

impl Effect for AnimalCoat {
    fn meta(&self) -> &EffectMeta {
        &COAT_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = img.dimensions();
        let (wf, hf) = (w as f32, h as f32);
        let side = wf.min(hf);
        let src = Src::new(img);
        let animal = p.text("animal");
        let size = pct(p, "size");
        let seed = ctx.seed;
        let a = (p.num("angle") as f32).to_radians();
        let (ca, sa) = (a.cos(), a.sin());
        // Spot/stripe mask (1 — dark pattern) and the rosettes' "core".
        let (mask, inner, gdims): (Vec<f32>, Vec<f32>, (usize, usize)) = if animal == "giraffe" {
            (Vec::new(), Vec::new(), (0, 0))
        } else {
            let cells = (300.0 - 220.0 * size) * if animal == "leopard" { 0.75 } else { 1.0 };
            let (gw, gh) = grid_dims(w, h, cells);
            let lg = luma_grid(&src, gw, gh);
            let (f, k, wx, wy) = match animal {
                "cheetah" => (0.0367, 0.0649, 0.2, 0.2),
                "leopard" => (0.0367, 0.0649, 0.2, 0.2),
                "tiger" => (0.042, 0.0605, 0.32, 0.08),
                _ => (0.05, 0.062, 0.34, 0.06),
            };
            let feed: Vec<f32> = lg.iter().map(|l| f + (l - 0.5) * 0.004).collect();
            let density = if matches!(animal, "cheetah" | "leopard") {
                0.2
            } else {
                0.12
            };
            let b0 = seeds(&lg, gw, gh, density, 0.3, seed);
            let b = gray_scott(gw, gh, &feed, k, steps_of(p, 4000.0), b0, (wx, wy));
            let m: Vec<f32> = b.iter().map(|&v| smoothstep(0.16, 0.24, v)).collect();
            let inner = if animal == "leopard" {
                blur1(&m, gw, gh, 1.6)
                    .iter()
                    .map(|&v| smoothstep(0.55, 0.8, v))
                    .collect()
            } else {
                Vec::new()
            };
            (m, inner, (gw, gh))
        };
        let (gw, gh) = gdims;
        let (base, dark, mid) = match animal {
            "cheetah" => ([0.86, 0.66, 0.36], [0.1, 0.07, 0.05], [0.1, 0.07, 0.05]),
            "leopard" => ([0.88, 0.7, 0.4], [0.12, 0.08, 0.05], [0.66, 0.42, 0.18]),
            "tiger" => ([0.93, 0.52, 0.13], [0.07, 0.05, 0.04], [0.07, 0.05, 0.04]),
            "zebra" => ([0.95, 0.94, 0.9], [0.06, 0.06, 0.07], [0.06, 0.06, 0.07]),
            _ => ([0.93, 0.86, 0.7], [0.55, 0.3, 0.12], [0.55, 0.3, 0.12]),
        };
        let photo = pct(p, "photo");
        let fur = pct(p, "fur");
        let cell = side * (0.06 + 0.2 * size).max(0.01);
        render(img, |x, y| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let mut c = if animal == "giraffe" {
                // Giraffe: large patches split by a light grid (jittered Voronoi).
                let jx =
                    (value_noise(px / side * 6.0, py / side * 6.0, seed ^ 1) - 0.5) * cell * 0.25;
                let jy =
                    (value_noise(px / side * 6.0, py / side * 6.0, seed ^ 2) - 0.5) * cell * 0.25;
                let (_, d1, d2) = voronoi(px + jx, py + jy, cell, seed);
                let line = 1.0 - smoothstep(cell * 0.04, cell * 0.09, d2 - d1);
                mix3(dark, base, line)
            } else {
                let m = grid_at(&mask, gw, gh, wf, hf, x, y);
                let mut c = mix3(base, dark, m);
                if !inner.is_empty() {
                    let i = grid_at(&inner, gw, gh, wf, hf, x, y);
                    c = mix3(c, mid, i);
                }
                c
            };
            if fur > 0.0 {
                let (u, v) = (px * ca + py * sa, -px * sa + py * ca);
                let n = value_noise(u / side * 260.0, v / side * 18.0, seed ^ 0xF0);
                c = c.map(|k| k * (1.0 + (n - 0.5) * fur * 0.35));
            }
            let lm = luma(rgb3(src.at(x as i32, y as i32)));
            c.map(|k| k * (1.0 - photo + photo * (0.5 + lm * 0.7)))
        })
    }
}

// ---------- Mycelium ----------

pub struct Mycelium;

static MYCELIUM_META: EffectMeta = EffectMeta {
    id: "mycelium",
    name: "Mycelium",
    category: Category::Growth,
    description: "Fine fungal threads grow from a few spores, branch, wander toward the light and glow softly.",
    features: Features::NONE,
    controls: &[
        slider("seeds", "Spores", 0.0, 100.0, 1.0, 35.0),
        slider("time", "Time", 0.0, 100.0, 1.0, 60.0),
        slider("branching", "Branching", 0.0, 100.0, 1.0, 45.0),
        slider("wander", "Wander", 0.0, 100.0, 1.0, 40.0),
        slider("follow", "Follow Light", 0.0, 100.0, 1.0, 40.0),
        slider("glow", "Glow", 0.0, 100.0, 1.0, 50.0),
        dropdown("background", "Background", &["dark", "photo"], "dark"),
    ],
};

struct Tip {
    x: f32,
    y: f32,
    a: f32,
    depth: u8,
    id: u32,
    born: u32,
}

impl Effect for Mycelium {
    fn meta(&self) -> &EffectMeta {
        &MYCELIUM_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = (img.width() as usize, img.height() as usize);
        let (wf, hf) = (w as f32, h as f32);
        let side = wf.min(hf);
        let src = Src::new(img);
        let l = blur1(&luma_of(&src), w, h, side * 0.02);
        let g = gradient(&l, w, h);
        let step = side * 0.004;
        let steps = (20.0 + pct(p, "time") * 380.0) as u32;
        let branching = pct(p, "branching");
        let wander = pct(p, "wander");
        let follow = pct(p, "follow");
        let mut rng = Rng::new(ctx.seed ^ 0x3C3C);
        // Occupancy: who passed the cell (thread id, step).
        let oc = step * 1.3;
        let (ow, oh) = ((wf / oc).ceil() as usize + 1, (hf / oc).ceil() as usize + 1);
        let mut occ: Vec<(u32, u32)> = vec![(u32::MAX, 0); ow * oh];
        let mut tips: Vec<Tip> = Vec::new();
        let mut next_id = 0u32;
        let n_seeds = (1.0 + pct(p, "seeds") * 24.0) as usize;
        for _ in 0..n_seeds {
            let (sx, sy) = (rng.r(0.1, 0.9) * wf, rng.r(0.1, 0.9) * hf);
            let n = 3 + (rng.f() * 4.0) as usize;
            for k in 0..n {
                tips.push(Tip {
                    x: sx,
                    y: sy,
                    a: k as f32 / n as f32 * std::f32::consts::TAU + rng.r(-0.3, 0.3),
                    depth: 0,
                    id: next_id,
                    born: 0,
                });
                next_id += 1;
            }
        }
        let mut core = vec![0.0f32; w * h];
        let base_r = side * 0.0011 + ctx.px(0.45);
        for s in 0..steps {
            let mut born: Vec<Tip> = Vec::new();
            tips.retain_mut(|t| {
                let (gx, gy) = g[(t.y as usize).min(h - 1) * w + (t.x as usize).min(w - 1)];
                let (dx, dy) = (t.a.cos(), t.a.sin());
                // Turning towards the light: the cross product of direction and gradient
                // (the gradient per pixel is k times smaller on a k times larger image).
                let turn = (dx * gy - dy * gx) * follow * 60.0 * ctx.scale;
                t.a += rng.r(-1.0, 1.0) * wander * 0.35 + turn.clamp(-0.25, 0.25);
                let (nx, ny) = (t.x + t.a.cos() * step, t.y + t.a.sin() * step);
                if nx < 0.0 || ny < 0.0 || nx >= wf || ny >= hf {
                    return false;
                }
                let ci = (ny / oc) as usize * ow + (nx / oc) as usize;
                let (owner, when) = occ[ci];
                if owner != u32::MAX && owner != t.id && s > t.born + 3 && s > when + 12 {
                    // Met another thread — merges and stops.
                    stamp_segment(&mut core, w, h, (t.x, t.y), (nx, ny), base_r, 1.0);
                    return false;
                }
                let r = base_r * 0.85f32.powi(t.depth as i32);
                stamp_segment(&mut core, w, h, (t.x, t.y), (nx, ny), r, 1.0);
                occ[ci] = (t.id, s);
                (t.x, t.y) = (nx, ny);
                if rng.f() < branching * 0.06 && t.depth < 14 {
                    let side_k = if rng.f() < 0.5 { -1.0 } else { 1.0 };
                    born.push(Tip {
                        x: nx,
                        y: ny,
                        a: t.a + side_k * rng.r(0.45, 1.1),
                        depth: t.depth + 1,
                        id: next_id,
                        born: s,
                    });
                    next_id += 1;
                }
                true
            });
            let room = 3000usize.saturating_sub(tips.len());
            tips.extend(born.into_iter().take(room));
            if tips.is_empty() {
                break;
            }
        }
        let gk = pct(p, "glow");
        let glow = blur1(&core, w, h, side * (0.003 + 0.02 * gk));
        let dark = p.text("background") == "dark";
        render(img, |x, y| {
            let i = y as usize * w + x as usize;
            let ph = rgb3(src.at(x as i32, y as i32));
            let bg = if dark {
                ph.map(|c| c * 0.18 + 0.01)
            } else {
                ph
            };
            let thread = [0.97, 0.95, 0.86];
            let gl = (glow[i] * gk * 2.5).min(1.0);
            let c = mix3(bg, [0.8, 0.85, 0.7], gl * 0.5);
            mix3(c, thread, core[i].min(1.0))
        })
    }
}

// ---------- Anisotropic diffusion ----------

pub struct AnisotropicDiffusion;

static ANISO_META: EffectMeta = EffectMeta {
    id: "anisotropic-diffusion",
    name: "Anisotropic Diffusion",
    category: Category::Growth,
    description: "Heat flows inside regions but stops at edges: textures melt into flat, painterly areas while outlines stay sharp.",
    features: Features::NONE,
    controls: &[
        slider("time", "Time", 0.0, 100.0, 1.0, 50.0).within(0.0, 400.0),
        slider("edge", "Edge Threshold", 0.0, 100.0, 1.0, 30.0),
        dropdown(
            "function",
            "Edge Function",
            &["exponential", "rational"],
            "exponential",
        ),
        slider("detail", "Detail", 0.0, 100.0, 1.0, 0.0),
    ],
};

/// Perona–Malik on RGB: conductance by luminance difference, 4 neighbours, λ = 0.2.
/// The luminance is found once per pixel and the conductance once per pair of neighbours
/// (it is the same both ways: `g(-d) == g(d)` exactly) — the same numbers as per neighbour.
fn perona_malik(buf: &mut Vec<[f32; 3]>, w: usize, h: usize, iters: usize, k: f32, rational: bool) {
    let g = |d: f32| {
        let q = (d / k).powi(2);
        if rational {
            1.0 / (1.0 + q)
        } else {
            (-q).exp()
        }
    };
    let mut next = buf.clone();
    let mut l: Vec<f32> = buf.iter().map(|&c| luma(c)).collect();
    let mut l_next = vec![0.0f32; w * h];
    // One pass per step over bands of rows: each band finds the conductances it needs
    // (to the right `gx[x]` between x and x + 1, down `gy` between a row and the next) and
    // writes the new colours and their luminance for the next step.
    const BAND: usize = 8;
    for _ in 0..iters {
        let (cur, lum) = (&*buf, &l);
        next.par_chunks_mut(BAND * w)
            .zip(l_next.par_chunks_mut(BAND * w))
            .enumerate()
            .for_each(|(bi, (rows, lrows))| {
                let y0 = bi * BAND;
                let y1 = y0 + rows.len() / w;
                // gy for rows y0 - 1 … y1 - 1 (those with a row below).
                let r0 = y0.saturating_sub(1);
                let r1 = y1.min(h - 1);
                let mut gy = vec![0.0f32; (r1.saturating_sub(r0)) * w];
                for r in r0..r1 {
                    let (a, b) = (&lum[r * w..(r + 1) * w], &lum[(r + 1) * w..(r + 2) * w]);
                    for (x, o) in gy[(r - r0) * w..(r - r0 + 1) * w].iter_mut().enumerate() {
                        *o = g(b[x] - a[x]);
                    }
                }
                let gy_at = |r: usize, x: usize| gy[(r - r0) * w + x];
                let mut gx = vec![0.0f32; w];
                for y in y0..y1 {
                    let lr = &lum[y * w..(y + 1) * w];
                    for x in 0..w - 1 {
                        gx[x] = g(lr[x + 1] - lr[x]);
                    }
                    let row = &mut rows[(y - y0) * w..(y - y0 + 1) * w];
                    let lrow = &mut lrows[(y - y0) * w..(y - y0 + 1) * w];
                    for (x, o) in row.iter_mut().enumerate() {
                        let i = y * w + x;
                        let c = cur[i];
                        let mut acc = [0.0f32; 3];
                        let mut nb = |j: usize, gg: f32| {
                            let n = cur[j];
                            for k in 0..3 {
                                acc[k] += gg * (n[k] - c[k]);
                            }
                        };
                        if x > 0 {
                            nb(i - 1, gx[x - 1]);
                        }
                        if x + 1 < w {
                            nb(i + 1, gx[x]);
                        }
                        if y > 0 {
                            nb(i - w, gy_at(y - 1, x));
                        }
                        if y + 1 < h {
                            nb(i + w, gy_at(y, x));
                        }
                        *o = [
                            c[0] + 0.2 * acc[0],
                            c[1] + 0.2 * acc[1],
                            c[2] + 0.2 * acc[2],
                        ];
                        lrow[x] = luma(*o);
                    }
                }
            });
        std::mem::swap(&mut l, &mut l_next);
        std::mem::swap(buf, &mut next);
    }
}

impl Effect for AnisotropicDiffusion {
    fn meta(&self) -> &EffectMeta {
        &ANISO_META
    }

    fn apply(&self, img: &Image, _ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = img.dimensions();
        // The working resolution is fixed (720 on the shorter side) so the preview and
        // the export match and large frames compute fast.
        const WORK: f32 = 720.0;
        let s = (WORK / w.min(h) as f32).min(1.0);
        let (sw, sh) = (
            ((w as f32 * s).round() as u32).max(2),
            ((h as f32 * s).round() as u32).max(2),
        );
        let small = if s < 1.0 {
            image::imageops::resize(img, sw, sh, image::imageops::FilterType::Triangle)
        } else {
            img.clone()
        };
        let ss = Src::new(&small);
        let mut buf = ss.rgb_buf();
        let iters = (2.0 + pct(p, "time").powf(1.2) * 120.0) as usize;
        let k = 0.015 + 0.2 * pct(p, "edge");
        perona_malik(
            &mut buf,
            sw as usize,
            sh as usize,
            iters,
            k,
            p.text("function") == "rational",
        );
        let detail = pct(p, "detail");
        let out = Src::from_rgb(sw as usize, sh as usize, buf);
        let src = Src::new(img);
        let (fx, fy) = (sw as f32 / w as f32, sh as f32 / h as f32);
        render(img, |x, y| {
            let (px, py) = ((x as f32 + 0.5) * fx, (y as f32 + 0.5) * fy);
            let d = rgb3(out.sample(px, py));
            if detail > 0.0 {
                // The original's fine detail lost to downscaling comes back by the slider.
                let o = rgb3(src.at(x as i32, y as i32));
                let os = rgb3(ss.sample(px, py));
                [
                    d[0] + (o[0] - os[0]) * detail,
                    d[1] + (o[1] - os[1]) * detail,
                    d[2] + (o[2] - os[2]) * detail,
                ]
            } else {
                d
            }
        })
    }
}

// ---------- Differential growth ----------

pub struct DifferentialGrowth;

static DIFF_META: EffectMeta = EffectMeta {
    id: "differential-growth",
    name: "Differential Growth",
    category: Category::Growth,
    description: "A closed line keeps growing and pushing itself apart, folding into coral- and brain-like meanders.",
    features: Features::NONE,
    controls: &[
        dropdown(
            "start",
            "Start Shape",
            &["circle", "rings", "square"],
            "circle",
        ),
        slider("time", "Time", 0.0, 100.0, 1.0, 60.0).within(0.0, 250.0),
        slider("spacing", "Spacing", 0.0, 100.0, 1.0, 35.0).within(0.0, 400.0),
        slider("growth", "Growth", 0.0, 100.0, 1.0, 50.0),
        slider("follow", "Follow Light", 0.0, 100.0, 1.0, 40.0),
        slider("width", "Line Width", 0.0, 100.0, 1.0, 30.0).within(0.0, 1000.0),
        dropdown("style", "Style", &["ink", "photo", "neon", "filled"], "ink"),
    ],
};

/// One growth iteration: attraction to neighbours, repulsion from all closer than `rr`.
fn grow_step(loops: &mut [Vec<(f32, f32)>], l: f32, rr: f32, bounds: (f32, f32)) {
    let all: Vec<(f32, f32)> = loops.iter().flatten().copied().collect();
    let n = all.len();
    if n == 0 {
        return;
    }
    // A spatial grid with `rr` cells (counting sort).
    let (gw, gh) = (
        (bounds.0 / rr).ceil() as usize + 1,
        (bounds.1 / rr).ceil() as usize + 1,
    );
    let cell_of = |p: (f32, f32)| {
        let cx = ((p.0 / rr).max(0.0) as usize).min(gw - 1);
        let cy = ((p.1 / rr).max(0.0) as usize).min(gh - 1);
        cy * gw + cx
    };
    let mut start = vec![0u32; gw * gh + 1];
    for &q in &all {
        start[cell_of(q) + 1] += 1;
    }
    for i in 0..gw * gh {
        start[i + 1] += start[i];
    }
    let mut fill = start.clone();
    let mut idx = vec![0u32; n];
    for (i, &q) in all.iter().enumerate() {
        let c = cell_of(q);
        idx[fill[c] as usize] = i as u32;
        fill[c] += 1;
    }
    let mut offset = 0;
    for lp in loops.iter_mut() {
        let m = lp.len();
        let old = lp.clone();
        lp.par_iter_mut().enumerate().for_each(|(k, p)| {
            let q = old[k];
            let (a, b) = (old[(k + m - 1) % m], old[(k + 1) % m]);
            let mid = ((a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5);
            let mut fx = (mid.0 - q.0) * 0.35;
            let mut fy = (mid.1 - q.1) * 0.35;
            let (cx, cy) = ((q.0 / rr) as i64, (q.1 / rr) as i64);
            let mut rx = 0.0;
            let mut ry = 0.0;
            for yy in cy - 1..=cy + 1 {
                for xx in cx - 1..=cx + 1 {
                    if xx < 0 || yy < 0 || xx >= gw as i64 || yy >= gh as i64 {
                        continue;
                    }
                    let c = yy as usize * gw + xx as usize;
                    for &j in &idx[start[c] as usize..start[c + 1] as usize] {
                        if j as usize == offset + k {
                            continue;
                        }
                        let o = all[j as usize];
                        let (dx, dy) = (q.0 - o.0, q.1 - o.1);
                        let d = (dx * dx + dy * dy).sqrt();
                        if d < rr && d > 1e-6 {
                            let f = (rr - d) / rr;
                            rx += dx / d * f;
                            ry += dy / d * f;
                        }
                    }
                }
            }
            fx += rx * l * 0.5;
            fy += ry * l * 0.5;
            let mv = (fx * fx + fy * fy).sqrt();
            if mv > l * 0.5 {
                fx *= l * 0.5 / mv;
                fy *= l * 0.5 / mv;
            }
            let m = l * 2.0;
            *p = (
                (q.0 + fx).clamp(m, bounds.0 - m),
                (q.1 + fy).clamp(m, bounds.1 - m),
            );
        });
        offset += m;
    }
}

/// Polygon fill (even-odd) into a `w×h` buffer.
fn fill_polygon(buf: &mut [f32], w: usize, h: usize, pts: &[(f32, f32)]) {
    let n = pts.len();
    if n < 3 {
        return;
    }
    let mut xs: Vec<f32> = Vec::new();
    for y in 0..h {
        let yc = y as f32 + 0.5;
        xs.clear();
        for i in 0..n {
            let (a, b) = (pts[i], pts[(i + 1) % n]);
            if (a.1 <= yc) != (b.1 <= yc) {
                xs.push(a.0 + (yc - a.1) / (b.1 - a.1) * (b.0 - a.0));
            }
        }
        xs.sort_by(f32::total_cmp);
        for pair in xs.chunks(2) {
            if pair.len() < 2 {
                break;
            }
            let x0 = (pair[0] - 0.5).ceil().max(0.0) as usize;
            let x1 = ((pair[1] - 0.5).floor() + 1.0).max(0.0) as usize;
            for x in x0..x1.min(w) {
                let o = &mut buf[y * w + x];
                *o = 1.0 - *o;
            }
        }
    }
}

impl Effect for DifferentialGrowth {
    fn meta(&self) -> &EffectMeta {
        &DIFF_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = (img.width() as usize, img.height() as usize);
        let (wf, hf) = (w as f32, h as f32);
        let side = wf.min(hf);
        let src = Src::new(img);
        // Simulation in units where "the shorter side = 1".
        let bounds = (wf / side, hf / side);
        let l = 0.004 + 0.012 * pct(p, "spacing");
        let rr = l * 2.6;
        let growth = pct(p, "growth");
        let follow = pct(p, "follow");
        let lum = blur1(&luma_of(&src), w, h, side * 0.01);
        let lum_at = |q: (f32, f32)| {
            let (x, y) = ((q.0 * side) as usize, (q.1 * side) as usize);
            lum[y.min(h - 1) * w + x.min(w - 1)]
        };
        let mut rng = Rng::new(ctx.seed ^ 0xD1FF);
        let circle = |cx: f32, cy: f32, r: f32| -> Vec<(f32, f32)> {
            let n = ((std::f32::consts::TAU * r / l) as usize).max(8);
            (0..n)
                .map(|i| {
                    let a = i as f32 / n as f32 * std::f32::consts::TAU;
                    (cx + a.cos() * r, cy + a.sin() * r)
                })
                .collect()
        };
        let (mx, my) = (bounds.0 * 0.5, bounds.1 * 0.5);
        let mut loops: Vec<Vec<(f32, f32)>> = match p.text("start") {
            "rings" => (0..5)
                .map(|_| {
                    circle(
                        rng.r(0.2, 0.8) * bounds.0,
                        rng.r(0.2, 0.8) * bounds.1,
                        rng.r(0.03, 0.07),
                    )
                })
                .collect(),
            "square" => {
                let (hw, hh) = (bounds.0 * 0.38, bounds.1 * 0.38);
                let mut v = Vec::new();
                let per = |a: (f32, f32), b: (f32, f32), v: &mut Vec<(f32, f32)>| {
                    let n = (((b.0 - a.0).hypot(b.1 - a.1) / l) as usize).max(2);
                    for i in 0..n {
                        let t = i as f32 / n as f32;
                        v.push((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
                    }
                };
                let c = [
                    (mx - hw, my - hh),
                    (mx + hw, my - hh),
                    (mx + hw, my + hh),
                    (mx - hw, my + hh),
                ];
                for i in 0..4 {
                    per(c[i], c[(i + 1) % 4], &mut v);
                }
                vec![v]
            }
            _ => vec![circle(mx, my, 0.08)],
        };
        let iters = (10.0 + pct(p, "time").powf(1.2) * 600.0) as usize;
        const CAP: usize = 7000;
        for _ in 0..iters {
            grow_step(&mut loops, l, rr, bounds);
            let total: usize = loops.iter().map(Vec::len).sum();
            if total >= CAP {
                continue;
            }
            let mut budget = CAP - total;
            for lp in loops.iter_mut() {
                let mut out = Vec::with_capacity(lp.len() + 16);
                let m = lp.len();
                for k in 0..m {
                    let (a, b) = (lp[k], lp[(k + 1) % m]);
                    out.push(a);
                    let d = (b.0 - a.0).hypot(b.1 - a.1);
                    let bright = lum_at(a);
                    let chance = growth * 0.02 * (1.0 - follow + follow * bright * 1.6);
                    if budget > 0 && (d > l * 1.4 || rng.f() < chance) {
                        out.push(((a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5));
                        budget -= 1;
                    }
                }
                *lp = out;
            }
        }
        let style = p.text("style");
        let lw = side * (0.0008 + 0.004 * pct(p, "width")) + ctx.px(0.5);
        let mut line = vec![0.0f32; w * h];
        let mut fill = vec![0.0f32; w * h];
        for lp in &loops {
            let px: Vec<(f32, f32)> = lp.iter().map(|q| (q.0 * side, q.1 * side)).collect();
            for k in 0..px.len() {
                stamp_segment(&mut line, w, h, px[k], px[(k + 1) % px.len()], lw, 1.0);
            }
            if style == "filled" {
                fill_polygon(&mut fill, w, h, &px);
            }
        }
        let glow = if style == "neon" {
            blur1(&line, w, h, side * 0.008)
        } else {
            Vec::new()
        };
        render(img, |x, y| {
            let i = y as usize * w + x as usize;
            let ph = rgb3(src.at(x as i32, y as i32));
            let ln = line[i].min(1.0);
            match style {
                "photo" => mix3(ph.map(|c| c * 0.35 + 0.6), ph.map(|c| c * 0.8), ln),
                "neon" => {
                    let bg = ph.map(|c| c * 0.15);
                    let g = (glow[i] * 2.0).min(1.0);
                    let col = [0.2 + 0.8 * luma(ph), 0.9, 1.0];
                    mix3(mix3(bg, col.map(|c| c * 0.6), g), col, ln)
                }
                "filled" => {
                    let inside = fill[i];
                    let c = mix3([0.95, 0.93, 0.88], ph.map(|c| c * 0.9), inside);
                    mix3(c, [0.1, 0.1, 0.12], ln)
                }
                _ => mix3([0.95, 0.93, 0.88], [0.1, 0.1, 0.12], ln),
            }
        })
    }
}

// ---------- Predator–prey ----------

pub struct PredatorPrey;

static PREY_META: EffectMeta = EffectMeta {
    id: "predator-prey",
    name: "Predator–Prey",
    category: Category::Growth,
    description: "Several species each eat the next one in a circle: from the photo's tones, chasing waves wind up into spirals.",
    features: PAL,
    controls: &[
        slider("species", "Species", 3.0, 10.0, 1.0, 3.0),
        slider("time", "Time", 0.0, 100.0, 1.0, 60.0).within(0.0, 600.0),
        slider("size", "Cell Size", 0.0, 100.0, 1.0, 15.0),
        slider("threshold", "Threshold", 1.0, 4.0, 1.0, 3.0),
        slider("noise", "Noise", 0.0, 100.0, 1.0, 70.0),
        dropdown(
            "colors",
            "Colours",
            &["photo", "rainbow", "palette"],
            "photo",
        ),
    ],
};

impl Effect for PredatorPrey {
    fn meta(&self) -> &EffectMeta {
        &PREY_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = img.dimensions();
        let src = Src::new(img);
        let side = w.min(h) as f32;
        let cell = (side * (0.002 + 0.02 * pct(p, "size"))).max(ctx.px(1.0));
        let (gw, gh) = grid_dims(w, h, side / cell);
        let lg = luma_grid(&src, gw, gh);
        let n = p.num("species").clamp(3.0, 10.0) as u8;
        let noise = pct(p, "noise");
        let seed = ctx.seed;
        let mut st: Vec<u8> = lg
            .iter()
            .enumerate()
            .map(|(i, &l)| {
                let r = hash2((i % gw) as u32, (i / gw) as u32, seed);
                ((l * n as f32 + r * noise * n as f32) as u32 % n as u32) as u8
            })
            .collect();
        // The average photo colour for each initial species.
        let mut sums = vec![[0.0f32; 4]; n as usize];
        let ref_c: Vec<[f32; 3]> = (0..gw * gh)
            .map(|i| {
                let (x, y) = ((i % gw) as f32 + 0.5, (i / gw) as f32 + 0.5);
                rgb3(src.sample(x * w as f32 / gw as f32, y * h as f32 / gh as f32))
            })
            .collect();
        for (i, &s) in st.iter().enumerate() {
            let e = &mut sums[s as usize];
            for k in 0..3 {
                e[k] += ref_c[i][k];
            }
            e[3] += 1.0;
        }
        let thr = p.num("threshold").clamp(1.0, 4.0) as u8;
        let steps = (pct(p, "time").powf(1.2) * 400.0) as usize;
        let mut next = st.clone();
        for _ in 0..steps {
            let cur = &st;
            next.par_chunks_mut(gw)
                .enumerate()
                .with_min_len(8)
                .for_each(|(y, row)| {
                    for (x, o) in row.iter_mut().enumerate() {
                        let s = cur[y * gw + x];
                        let pred = (s + 1) % n;
                        let mut cnt = 0u8;
                        for dy in -1i64..=1 {
                            for dx in -1i64..=1 {
                                if dx == 0 && dy == 0 {
                                    continue;
                                }
                                let (xx, yy) = (x as i64 + dx, y as i64 + dy);
                                if xx < 0 || yy < 0 || xx >= gw as i64 || yy >= gh as i64 {
                                    continue;
                                }
                                if cur[yy as usize * gw + xx as usize] == pred {
                                    cnt += 1;
                                }
                            }
                        }
                        *o = if cnt >= thr { pred } else { s };
                    }
                });
            std::mem::swap(&mut st, &mut next);
        }
        let pal = ramp_colors(ctx.palette);
        let colors: Vec<[f32; 3]> = (0..n as usize)
            .map(|s| match p.text("colors") {
                "rainbow" => {
                    let t = s as f32 / n as f32;
                    thin_film(t).map(|c| c * 0.85 + 0.1)
                }
                "palette" => ramp(&pal, s as f32 / (n - 1) as f32),
                _ => {
                    let e = sums[s];
                    if e[3] > 0.0 {
                        [e[0] / e[3], e[1] / e[3], e[2] / e[3]]
                    } else {
                        let t = s as f32 / (n - 1) as f32;
                        [t, t, t]
                    }
                }
            })
            .collect();
        let (wf, hf) = (w as f32, h as f32);
        render(img, |x, y| {
            let gx = (((x as f32 + 0.5) * gw as f32 / wf) as usize).min(gw - 1);
            let gy = (((y as f32 + 0.5) * gh as f32 / hf) as usize).min(gh - 1);
            colors[st[gy * gw + gx] as usize]
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::luma;
    use crate::{Category, EffectCtx, registry};
    use gc_core::Image;

    /// Frames up to 2:1 keep `cells` across the shorter side (as always); a thin strip or a
    /// panorama gets a grid no larger than twice a square frame's — not one that takes
    /// minutes (3×200 pixels used to make 380×25 333 cells).
    #[test]
    fn the_simulation_grid_stays_small_on_thin_frames() {
        assert_eq!(super::grid_dims(1920, 1080, 380.0), (676, 380));
        assert_eq!(super::grid_dims(1000, 500, 100.0), (200, 100));
        for (w, h) in [(3, 200), (200, 3), (4000, 300), (2, 2)] {
            let (gw, gh) = super::grid_dims(w, h, 380.0);
            // Rounding up adds at most a row and a column.
            assert!(gw * gh <= 2 * 380 * 380 + gw + gh + 1, "{w}×{h}: {gw}×{gh}");
        }
    }
    use gc_core::params::defaults;
    use rayon::prelude::*;

    /// The plain form: one step over the whole field at a time.
    fn gray_scott_plain(
        gw: usize,
        gh: usize,
        feed: &[f32],
        kill: f32,
        steps: usize,
        mut b: Vec<f32>,
        (wx, wy): (f32, f32),
    ) -> Vec<f32> {
        let mut a: Vec<f32> = b.iter().map(|v| 1.0 - (v * 2.0).min(0.5)).collect();
        const WD: f32 = 0.05;
        let wc = 2.0 * wx + 2.0 * wy + 4.0 * WD;
        for _ in 0..steps {
            let (mut na, mut nb) = (a.clone(), b.clone());
            for y in 0..gh {
                for x in 0..gw {
                    let at = |f: &[f32], dx: isize, dy: isize| {
                        let xx = (x as isize + dx).clamp(0, gw as isize - 1) as usize;
                        let yy = (y as isize + dy).clamp(0, gh as isize - 1) as usize;
                        f[yy * gw + xx]
                    };
                    let lap = |f: &[f32]| {
                        wx * (at(f, -1, 0) + at(f, 1, 0))
                            + wy * (at(f, 0, -1) + at(f, 0, 1))
                            + WD * (at(f, -1, -1) + at(f, 1, -1) + at(f, -1, 1) + at(f, 1, 1))
                            - wc * at(f, 0, 0)
                    };
                    let i = y * gw + x;
                    let (av, bv) = (a[i], b[i]);
                    let abb = av * bv * bv;
                    let f = feed[i];
                    na[i] = (av + lap(&a) - abb + f * (1.0 - av)).clamp(0.0, 1.0);
                    nb[i] = (bv + 0.5 * lap(&b) + abb - (kill + f) * bv).clamp(0.0, 1.0);
                }
            }
            (a, b) = (na, nb);
        }
        b
    }

    /// The plain form: every neighbour on its own.
    fn perona_malik_plain(
        buf: &mut Vec<[f32; 3]>,
        w: usize,
        h: usize,
        iters: usize,
        k: f32,
        rational: bool,
    ) {
        let g = |d: f32| {
            let q = (d / k).powi(2);
            if rational {
                1.0 / (1.0 + q)
            } else {
                (-q).exp()
            }
        };
        let mut next = buf.clone();
        for _ in 0..iters {
            let cur = &*buf;
            next.par_chunks_mut(w)
                .enumerate()
                .with_min_len(4)
                .for_each(|(y, row)| {
                    for (x, o) in row.iter_mut().enumerate() {
                        let i = y * w + x;
                        let c = cur[i];
                        let lc = luma(c);
                        let mut acc = [0.0f32; 3];
                        let mut nb = |j: usize| {
                            let n = cur[j];
                            let gg = g(luma(n) - lc);
                            for k in 0..3 {
                                acc[k] += gg * (n[k] - c[k]);
                            }
                        };
                        if x > 0 {
                            nb(i - 1);
                        }
                        if x + 1 < w {
                            nb(i + 1);
                        }
                        if y > 0 {
                            nb(i - w);
                        }
                        if y + 1 < h {
                            nb(i + w);
                        }
                        *o = [
                            c[0] + 0.2 * acc[0],
                            c[1] + 0.2 * acc[1],
                            c[2] + 0.2 * acc[2],
                        ];
                    }
                });
            std::mem::swap(buf, &mut next);
        }
    }

    #[test]
    fn shared_conductances_match_the_plain_diffusion_exactly() {
        for (w, h, rational) in [(23, 17, false), (9, 31, true)] {
            let mut r = 11u32;
            let mut rnd = || {
                r ^= r << 13;
                r ^= r >> 17;
                r ^= r << 5;
                (r % 1000) as f32 / 1000.0
            };
            let buf: Vec<[f32; 3]> = (0..w * h).map(|_| [rnd(), rnd(), rnd()]).collect();
            let (mut fast, mut plain) = (buf.clone(), buf);
            super::perona_malik(&mut fast, w, h, 7, 0.1, rational);
            perona_malik_plain(&mut plain, w, h, 7, 0.1, rational);
            let bits = |v: &[[f32; 3]]| v.iter().flatten().map(|f| f.to_bits()).collect::<Vec<_>>();
            assert_eq!(bits(&fast), bits(&plain), "{w}x{h}");
        }
    }

    #[test]
    fn fast_reaction_diffusion_matches_the_plain_one_exactly() {
        // Narrow and odd sizes (the edge columns take the slow path).
        for (gw, gh, steps) in [(37, 53, 29), (12, 9, 5), (64, 40, 17)] {
            let n = gw * gh;
            let mut r = 7u32;
            let mut rnd = || {
                r ^= r << 13;
                r ^= r >> 17;
                r ^= r << 5;
                (r % 1000) as f32 / 1000.0
            };
            let b0: Vec<f32> = (0..n)
                .map(|_| if rnd() < 0.1 { 0.5 } else { 0.0 })
                .collect();
            let feed: Vec<f32> = (0..n).map(|_| 0.03 + rnd() * 0.02).collect();
            let fast = super::gray_scott(gw, gh, &feed, 0.06, steps, b0.clone(), (0.2, 0.15));
            let plain = gray_scott_plain(gw, gh, &feed, 0.06, steps, b0, (0.2, 0.15));
            assert!(
                fast.iter()
                    .zip(&plain)
                    .all(|(a, b)| a.to_bits() == b.to_bits()),
                "{gw}x{gh}, {steps} steps"
            );
        }
    }

    #[test]
    fn growth_effects_change_the_picture() {
        let img = Image::from_fn(80, 60, |x, y| {
            image::Rgba([(x * 3) as u8, (y * 4) as u8, ((x * y) % 255) as u8, 255])
        });
        let pal = gc_palette::find_builtin("Green Phosphor").unwrap().clone();
        let ctx = EffectCtx {
            palette: &pal,
            seed: 6,
            phase: 0.0,
            accel: None,
            scale: 1.0,
            objects: None,
            probe: None,
        };
        let all: Vec<_> = registry::all()
            .iter()
            .filter(|e| e.meta().category == Category::Growth)
            .collect();
        assert_eq!(all.len(), 6);
        for e in all {
            let m = e.meta();
            let p = defaults(m.controls);
            let a = e.apply(&img, &ctx, &p);
            assert_eq!(a.dimensions(), img.dimensions(), "{}", m.id);
            assert_ne!(a.as_raw(), img.as_raw(), "{} changes the picture", m.id);
        }
    }

    #[test]
    fn more_time_changes_the_pattern() {
        let img = Image::from_fn(64, 48, |x, y| {
            image::Rgba([(x * 4) as u8, (y * 5) as u8, 90, 255])
        });
        let pal = gc_palette::find_builtin("Green Phosphor").unwrap().clone();
        let ctx = EffectCtx {
            palette: &pal,
            seed: 2,
            phase: 0.0,
            accel: None,
            scale: 1.0,
            objects: None,
            probe: None,
        };
        for id in ["turing-patterns", "differential-growth", "predator-prey"] {
            let e = registry::get(id).unwrap();
            let mut p = defaults(e.meta().controls);
            p.set("time", 10.0);
            let a = e.apply(&img, &ctx, &p);
            p.set("time", 70.0);
            let b = e.apply(&img, &ctx, &p);
            assert_ne!(a.as_raw(), b.as_raw(), "{id}");
        }
    }
}
