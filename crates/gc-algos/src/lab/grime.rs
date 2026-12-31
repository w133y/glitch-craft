//! Dirt & Wear: dust and scratches, grime, mud splatter, water stains, rust,
//! craquelure, soot, lens dirt and mould. Each one draws its own dirt over the picture;
//! sizes are fractions of the frame, so the preview and a large export match.
use super::{Rng, Src, TAU, blur1, c3, luma, luma_of, mix3, pct, render, screen, smoothstep};
use super::{stamp_segment, voronoi};
use crate::util::{fbm, gaussian_rgb, hash2, value_noise};
use crate::{Category, Effect, EffectCtx, EffectMeta, Features};
use gc_core::params::{dropdown, slider};
use gc_core::{Image, ParamMap};

fn too_small(img: &Image) -> bool {
    img.width() < 2 || img.height() < 2
}

/// How many times more items a frame holds than a square one with the same short side.
fn area_k(w: f32, h: f32) -> f32 {
    (w * h) / (w.min(h) * w.min(h))
}

/// A soft disc into a coverage buffer.
fn disc(buf: &mut [f32], w: usize, h: usize, x: f32, y: f32, r: f32, v: f32) {
    stamp_segment(buf, w, h, (x, y), (x, y), r, v);
}

/// A wobbly line (hair, scratch) as a chain of short segments: `turn` — how much
/// the direction drifts per step.
#[allow(clippy::too_many_arguments)]
fn strand(
    buf: &mut [f32],
    (w, h): (usize, usize),
    rng: &mut Rng,
    start: (f32, f32),
    angle: f32,
    len: f32,
    r: f32,
    turn: f32,
    v: f32,
) {
    let steps = 24;
    let step = len / steps as f32;
    let (mut p, mut a, mut da) = (start, angle, 0.0);
    for _ in 0..steps {
        da = da * 0.8 + rng.r(-turn, turn);
        a += da;
        let q = (p.0 + a.cos() * step, p.1 + a.sin() * step);
        stamp_segment(buf, w, h, p, q, r, v);
        p = q;
    }
}

/// A grain cell of `size` px: the same speck at 1× and 2×.
#[inline]
fn cell_hash(x: u32, y: u32, size: f32, seed: u64) -> f32 {
    hash2((x as f32 / size) as u32, (y as f32 / size) as u32, seed)
}

// ---------- Dust & Scratches ----------

pub struct DustScratches;

static DUST_META: EffectMeta = EffectMeta {
    id: "dust-scratches",
    name: "Dust & Scratches",
    category: Category::Grime,
    description: "Specks of dust, hairs and fine scratches over the picture, like an old print or a dusty scan.",
    features: Features::NONE,
    controls: &[
        slider("dust", "Dust", 0.0, 100.0, 1.0, 45.0).within(0.0, 3000.0),
        slider("hairs", "Hairs", 0.0, 100.0, 1.0, 30.0),
        slider("scratches", "Scratches", 0.0, 100.0, 1.0, 35.0),
        slider("size", "Size", 0.0, 100.0, 1.0, 50.0).within(0.0, 3000.0),
        dropdown("tone", "Tone", &["mixed", "dark", "light"], "mixed"),
        slider("opacity", "Opacity", 0.0, 100.0, 1.0, 85.0),
    ],
};

impl Effect for DustScratches {
    fn meta(&self) -> &EffectMeta {
        &DUST_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = (img.width() as usize, img.height() as usize);
        let (wf, hf) = (w as f32, h as f32);
        let side = wf.min(hf);
        let k = 0.5 + 1.5 * pct(p, "size");
        let area = area_k(wf, hf);
        let tone = p.text("tone");
        // Which buffer a mark goes to: 0 — dark, 1 — light.
        let pick = |rng: &mut Rng, dark_share: f32| match tone {
            "dark" => 0,
            "light" => 1,
            _ => usize::from(rng.f() > dark_share),
        };
        let mut bufs = [vec![0.0f32; w * h], vec![0.0f32; w * h]];
        let mut rng = Rng::new(ctx.seed ^ 0xD057);
        let min_r = ctx.px(0.7);

        let specks = (pct(p, "dust").powf(1.5) * 700.0 * area) as usize;
        for _ in 0..specks {
            let (x, y) = (rng.r(0.0, wf), rng.r(0.0, hf));
            let f = rng.f();
            let r = (side * 0.0012 * k * (1.0 + 5.0 * f.powi(4))).max(min_r);
            let b = pick(&mut rng, 0.7);
            let v = rng.r(0.6, 1.0);
            disc(&mut bufs[b], w, h, x, y, r, v);
            // Big specks are lumps, not circles.
            if r > 2.0 {
                for _ in 0..3 {
                    let (ox, oy) = (rng.r(-r, r), rng.r(-r, r));
                    disc(&mut bufs[b], w, h, x + ox, y + oy, r * rng.r(0.4, 0.8), v);
                }
            }
        }

        let hairs = (pct(p, "hairs") * 14.0 * area) as usize;
        let hair_r = (side * 0.0007 * k).max(ctx.px(0.6));
        for _ in 0..hairs {
            let start = (rng.r(0.0, wf), rng.r(0.0, hf));
            let len = side * rng.r(0.03, 0.12) * k;
            let a = rng.r(0.0, TAU);
            let b = pick(&mut rng, 0.75);
            strand(
                &mut bufs[b],
                (w, h),
                &mut rng,
                start,
                a,
                len,
                hair_r,
                0.25,
                0.9,
            );
        }

        let scratches = (pct(p, "scratches") * 10.0 * area.sqrt()) as usize;
        let scr_r = (side * 0.0006 * k).max(ctx.px(0.5));
        for i in 0..scratches {
            let b = pick(&mut rng, 0.35);
            if i % 3 == 0 {
                // A film scratch: long and nearly vertical.
                let x = rng.r(0.0, wf);
                let y0 = rng.r(-0.2, 0.5) * hf;
                let len = hf * rng.r(0.4, 1.2);
                let a = TAU * 0.25 + rng.r(-0.01, 0.01);
                strand(
                    &mut bufs[b],
                    (w, h),
                    &mut rng,
                    (x, y0),
                    a,
                    len,
                    scr_r,
                    0.002,
                    0.7,
                );
            } else {
                let start = (rng.r(0.0, wf), rng.r(0.0, hf));
                let len = side * rng.r(0.04, 0.25);
                let a = rng.r(0.0, TAU);
                strand(
                    &mut bufs[b],
                    (w, h),
                    &mut rng,
                    start,
                    a,
                    len,
                    scr_r,
                    0.01,
                    0.6,
                );
            }
        }

        let op = pct(p, "opacity");
        let src = Src::new(img);
        let [dark, light] = &bufs;
        render(img, |x, y| {
            let i = y as usize * w + x as usize;
            let s = src.at(x as i32, y as i32);
            let c = mix3([s[0], s[1], s[2]], [0.05, 0.045, 0.04], dark[i] * op);
            mix3(c, [0.95, 0.94, 0.9], light[i] * op)
        })
    }
}

// ---------- Grime ----------

pub struct Grime;

static GRIME_META: EffectMeta = EffectMeta {
    id: "grime",
    name: "Grime",
    category: Category::Grime,
    description: "Built-up dirt: blotchy stains that gather at the edges of the frame and in the dark crevices of the picture, with fine grit.",
    features: Features::NONE,
    controls: &[
        slider("amount", "Amount", 0.0, 100.0, 1.0, 60.0),
        slider("scale", "Scale", 0.0, 100.0, 1.0, 50.0),
        slider("edges", "Edge Build-up", 0.0, 100.0, 1.0, 50.0),
        slider("crevices", "Crevices", 0.0, 100.0, 1.0, 50.0),
        slider("grit", "Grit", 0.0, 100.0, 1.0, 40.0),
        dropdown("color", "Color", &["soil", "soot", "moss", "rust"], "soil"),
    ],
};

pub(super) fn dirt_color(name: &str) -> [f32; 3] {
    match name {
        "soot" => c3(32, 29, 26),
        "moss" => c3(62, 78, 36),
        "rust" => c3(118, 58, 24),
        _ => c3(94, 70, 44),
    }
}

impl Effect for Grime {
    fn meta(&self) -> &EffectMeta {
        &GRIME_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = (img.width() as usize, img.height() as usize);
        let (wf, hf) = (w as f32, h as f32);
        let side = wf.min(hf);
        let src = Src::new(img);
        let l = luma_of(&src);
        let around = blur1(&l, w, h, side * 0.012);
        let (amount, edges, crev, grit) = (
            pct(p, "amount"),
            pct(p, "edges"),
            pct(p, "crevices"),
            pct(p, "grit"),
        );
        let s = side * (0.06 + 0.4 * pct(p, "scale"));
        let col = dirt_color(p.text("color"));
        let seed = ctx.seed ^ 0x6213;
        let speck = (side / 600.0).max(ctx.px(1.0));
        render(img, |x, y| {
            let i = y as usize * w + x as usize;
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let n = fbm(fx / s, fy / s, seed, 5);
            let n2 = fbm(fx / (s * 0.22), fy / (s * 0.22), seed ^ 1, 3);
            let e = fx.min(wf - fx).min(fy).min(hf - fy) / side;
            let edge = (1.0 - smoothstep(0.0, 0.35, e)) * edges;
            let stain = smoothstep(
                0.55,
                0.72,
                n * 0.75 + n2 * 0.25 + edge * 0.45 + (amount - 0.5) * 0.45,
            ) * (0.55 + 0.45 * n2);
            let cavity = ((around[i] - l[i]).max(0.0) * 5.0 * crev).min(1.0);
            let mut d = (stain * 0.85 + cavity * 0.7) * (0.4 + 0.6 * amount);
            if cell_hash(x, y, speck, seed ^ 0x9) < grit * 0.05 {
                d += 0.6 * grit;
            }
            let s = src.at(x as i32, y as i32);
            let c = [s[0], s[1], s[2]];
            let tone = 0.55 + 0.45 * luma(c) + (n2 - 0.5) * 0.3;
            mix3(c, col.map(|v| v * tone * 1.4), d.min(0.92))
        })
    }
}

// ---------- Mud Splatter ----------

pub struct MudSplatter;

static MUD_META: EffectMeta = EffectMeta {
    id: "mud-splatter",
    name: "Mud Splatter",
    category: Category::Grime,
    description: "Splashes of mud or paint: lumpy blots, a spray of droplets around them and short streaks flying outwards.",
    features: Features::NONE,
    controls: &[
        slider("amount", "Amount", 0.0, 100.0, 1.0, 40.0),
        slider("size", "Size", 0.0, 100.0, 1.0, 50.0),
        slider("spread", "Spread", 0.0, 100.0, 1.0, 50.0),
        dropdown("color", "Color", &["mud", "black", "red", "white"], "mud"),
        slider("opacity", "Opacity", 0.0, 100.0, 1.0, 90.0),
    ],
};

pub(super) fn mud(name: &str) -> [f32; 3] {
    match name {
        "black" => c3(18, 17, 16),
        "red" => c3(150, 18, 22),
        "white" => c3(238, 234, 226),
        _ => c3(86, 64, 40),
    }
}

impl Effect for MudSplatter {
    fn meta(&self) -> &EffectMeta {
        &MUD_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = (img.width() as usize, img.height() as usize);
        let (wf, hf) = (w as f32, h as f32);
        let side = wf.min(hf);
        let mut cov = vec![0.0f32; w * h];
        let mut rng = Rng::new(ctx.seed ^ 0x3D0D);
        let spread = pct(p, "spread");
        let min_r = ctx.px(0.7);
        let n = 1 + (pct(p, "amount") * 12.0 * area_k(wf, hf).sqrt()) as usize;
        for _ in 0..n {
            let (cx, cy) = (rng.r(0.0, wf), rng.r(0.0, hf));
            let big = side * (0.025 + 0.09 * pct(p, "size")) * rng.r(0.5, 1.5);
            for _ in 0..8 {
                let (a, d) = (rng.r(0.0, TAU), big * 0.5 * rng.f());
                let r = big * rng.r(0.4, 0.8);
                disc(&mut cov, w, h, cx + a.cos() * d, cy + a.sin() * d, r, 1.0);
            }
            let drops = 20 + (rng.f() * 40.0) as usize;
            for _ in 0..drops {
                let a = rng.r(0.0, TAU);
                let f = rng.f();
                let d = big * (1.0 + spread * 3.0 * f * f);
                let r = (big * 0.2 * (1.0 - f * 0.8) * rng.r(0.2, 1.0)).max(min_r);
                let (x, y) = (cx + a.cos() * d, cy + a.sin() * d);
                if rng.f() < 0.15 {
                    // A streak: the drop flew outwards.
                    let t = r * rng.r(2.0, 5.0);
                    let q = (x + a.cos() * t, y + a.sin() * t);
                    stamp_segment(&mut cov, w, h, (x, y), q, r * 0.7, 1.0);
                }
                disc(&mut cov, w, h, x, y, r, 1.0);
            }
        }
        // A raised rim: where the blot is denser than its surroundings.
        let soft = blur1(&cov, w, h, side * 0.004);
        let col = mud(p.text("color"));
        let op = pct(p, "opacity");
        let seed = ctx.seed ^ 0x3D0E;
        let src = Src::new(img);
        render(img, |x, y| {
            let i = y as usize * w + x as usize;
            let s = src.at(x as i32, y as i32);
            let c = [s[0], s[1], s[2]];
            if cov[i] <= 0.0 {
                return c;
            }
            let v = fbm(x as f32 / (side * 0.03), y as f32 / (side * 0.03), seed, 3);
            let rim = ((cov[i] - soft[i]).max(0.0) * 2.5).min(1.0);
            let paint = col.map(|q| q * (0.85 + 0.3 * v) * (1.0 - rim * 0.35));
            mix3(c, paint, cov[i] * op)
        })
    }
}

// ---------- Water Stains ----------

pub struct WaterStains;

static STAINS_META: EffectMeta = EffectMeta {
    id: "water-stains",
    name: "Water Stains",
    category: Category::Grime,
    description: "Dried rings left by cups and drops: a faint tinted patch with a darker uneven edge, some rings only partly closed.",
    features: Features::NONE,
    controls: &[
        slider("count", "Count", 0.0, 100.0, 1.0, 30.0).within(0.0, 2000.0),
        slider("size", "Size", 0.0, 100.0, 1.0, 50.0),
        slider("rim", "Rim", 0.0, 100.0, 1.0, 60.0),
        dropdown(
            "tint",
            "Tint",
            &["coffee", "water", "tea", "rust"],
            "coffee",
        ),
        slider("opacity", "Opacity", 0.0, 100.0, 1.0, 70.0),
    ],
};

/// One stain ring: centre, radius, the start and length of its arc, its own noise seed.
struct Ring {
    x: f32,
    y: f32,
    r: f32,
    a0: f32,
    arc: f32,
    seed: u64,
}

pub(super) fn water_tint(name: &str) -> [f32; 3] {
    match name {
        "water" => c3(170, 166, 156),
        "tea" => c3(196, 146, 72),
        "rust" => c3(176, 92, 42),
        _ => c3(150, 96, 48),
    }
}

impl Effect for WaterStains {
    fn meta(&self) -> &EffectMeta {
        &STAINS_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = (img.width() as f32, img.height() as f32);
        let side = w.min(h);
        let mut rng = Rng::new(ctx.seed ^ 0x57A1);
        let n = 1 + (pct(p, "count") * 14.0 * area_k(w, h).sqrt()) as usize;
        let mut rings = Vec::with_capacity(n * 2);
        for i in 0..n {
            let (x, y) = (rng.r(0.0, w), rng.r(0.0, h));
            let r = side * (0.04 + 0.16 * pct(p, "size")) * rng.r(0.5, 1.4);
            let arc = if rng.f() < 0.4 { rng.r(0.4, 0.85) } else { 1.0 };
            let a0 = rng.r(0.0, TAU);
            rings.push(Ring {
                x,
                y,
                r,
                a0,
                arc,
                seed: ctx.seed ^ (i as u64 * 131 + 7),
            });
            // A cup set down twice: a second ring slightly off.
            if rng.f() < 0.3 {
                let (dx, dy) = (rng.r(-0.15, 0.15) * r, rng.r(-0.15, 0.15) * r);
                rings.push(Ring {
                    x: x + dx,
                    y: y + dy,
                    r: r * rng.r(0.9, 1.05),
                    a0: rng.r(0.0, TAU),
                    arc: rng.r(0.3, 0.7),
                    seed: ctx.seed ^ (i as u64 * 131 + 99),
                });
            }
        }
        let tint = water_tint(p.text("tint"));
        let rim_w = side * (0.003 + 0.008 * pct(p, "rim"));
        let rim_k = 0.3 + 0.7 * pct(p, "rim");
        let op = pct(p, "opacity");
        let src = Src::new(img);
        render(img, |x, y| {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let mut d = 0.0f32;
            for g in &rings {
                let reach = g.r * 1.3;
                if (fx - g.x).abs() > reach || (fy - g.y).abs() > reach {
                    continue;
                }
                let (dx, dy) = (fx - g.x, fy - g.y);
                let dist = (dx * dx + dy * dy).sqrt();
                let a = dy.atan2(dx);
                let (ca, sa) = (a.cos(), a.sin());
                let wob = value_noise(ca * 1.6 + 5.0, sa * 1.6 + 5.0, g.seed) - 0.5;
                let fine = value_noise(ca * 6.0 + 9.0, sa * 6.0 + 9.0, g.seed ^ 3) - 0.5;
                let rr = g.r * (1.0 + 0.24 * wob + 0.05 * fine);
                if dist > rr + rim_w * 3.0 {
                    continue;
                }
                // The arc: how far round the ring this angle is.
                let t = (a - g.a0).rem_euclid(TAU) / TAU;
                let on = if g.arc >= 1.0 {
                    1.0
                } else {
                    smoothstep(0.0, 0.05, t) * (1.0 - smoothstep(g.arc - 0.08, g.arc, t))
                };
                // A coffee ring: sharp outside, fading slowly towards the middle.
                let edge = if dist > rr {
                    (-((dist - rr) / (rim_w * 0.6)).powi(2)).exp()
                } else {
                    (-(rr - dist) / (rim_w * 2.5)).exp()
                } * rim_k
                    * on;
                let inside = (1.0 - smoothstep(rr - rim_w, rr, dist)) * 0.3 * on.max(0.4);
                d = d + edge.max(inside) * (1.0 - d * 0.5);
            }
            let s = src.at(x as i32, y as i32);
            let c = [s[0], s[1], s[2]];
            let k = (d * op).min(1.0);
            [
                c[0] * (1.0 - k * (1.0 - tint[0])),
                c[1] * (1.0 - k * (1.0 - tint[1])),
                c[2] * (1.0 - k * (1.0 - tint[2])),
            ]
        })
    }
}

// ---------- Rust ----------

pub struct Rust;

static RUST_META: EffectMeta = EffectMeta {
    id: "rust",
    name: "Rust",
    category: Category::Grime,
    description: "Patches of corrosion eat into the picture: flaky rust with pits and dark edges, and streaks running down from it.",
    features: Features::NONE,
    controls: &[
        slider("amount", "Amount", 0.0, 100.0, 1.0, 35.0),
        slider("scale", "Scale", 0.0, 100.0, 1.0, 50.0),
        slider("streaks", "Streaks", 0.0, 100.0, 1.0, 40.0),
        slider("pitting", "Pitting", 0.0, 100.0, 1.0, 50.0),
        dropdown("tone", "Tone", &["orange", "dark", "patina"], "orange"),
    ],
};

pub(super) fn rust_tones(name: &str) -> [[f32; 3]; 3] {
    match name {
        "dark" => [c3(40, 22, 14), c3(92, 44, 22), c3(140, 80, 40)],
        "patina" => [c3(40, 70, 60), c3(70, 135, 112), c3(130, 185, 160)],
        _ => [c3(70, 30, 14), c3(160, 72, 28), c3(214, 140, 70)],
    }
}

impl Effect for Rust {
    fn meta(&self) -> &EffectMeta {
        &RUST_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = (img.width() as usize, img.height() as usize);
        let (wf, hf) = (w as f32, h as f32);
        let side = wf.min(hf);
        let seed = ctx.seed ^ 0x2057;
        let s = side * (0.05 + 0.35 * pct(p, "scale"));
        let t0 = 0.72 - pct(p, "amount") * 0.42;
        let mask: Vec<f32> = {
            use rayon::prelude::*;
            (0..w * h)
                .into_par_iter()
                .map(|i| {
                    let (x, y) = ((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
                    let e = x.min(wf - x).min(y).min(hf - y) / side;
                    let n = fbm(x / s, y / s, seed, 5) + (0.12 - e).max(0.0) * 0.8;
                    smoothstep(t0, t0 + 0.1, n)
                })
                .collect()
        };
        // Streaks: rust carried down by water, fading with distance.
        let streaks = pct(p, "streaks");
        let mut run = vec![0.0f32; w * h];
        if streaks > 0.0 {
            let len: Vec<f32> = (0..w)
                .map(|x| {
                    let v = value_noise(x as f32 / (side * 0.008), 3.7, seed ^ 5);
                    side * (0.02 + 0.3 * streaks) * v * v
                })
                .collect();
            let fall: Vec<f32> = len.iter().map(|l| (-1.0 / l.max(0.5)).exp()).collect();
            run[..w].copy_from_slice(&mask[..w]);
            for y in 1..h {
                let (prev, cur) = run.split_at_mut(y * w);
                let prev = &prev[(y - 1) * w..];
                for x in 0..w {
                    cur[x] = mask[y * w + x].max(prev[x] * fall[x]);
                }
            }
        }
        let ramp: [[f32; 3]; 3] = rust_tones(p.text("tone"));
        let pit = pct(p, "pitting");
        let speck = (side / 450.0).max(ctx.px(1.0));
        let src = Src::new(img);
        render(img, |x, y| {
            let i = y as usize * w + x as usize;
            let s0 = src.at(x as i32, y as i32);
            let c = [s0[0], s0[1], s0[2]];
            let m = mask[i];
            let st = (run[i] - m).max(0.0) * streaks * 0.75;
            if m <= 0.0 && st <= 0.0 {
                return c;
            }
            let (fx, fy) = (x as f32, y as f32);
            let v = fbm(fx / (s * 0.15), fy / (s * 0.15), seed ^ 9, 4);
            let mut col = if v < 0.5 {
                mix3(ramp[0], ramp[1], v * 2.0)
            } else {
                mix3(ramp[1], ramp[2], (v - 0.5) * 2.0)
            };
            let cluster = smoothstep(
                0.5,
                0.8,
                fbm(fx / (s * 0.05), fy / (s * 0.05), seed ^ 0x12, 2),
            );
            if cell_hash(x, y, speck, seed ^ 0x11) < pit * 0.35 * m * cluster {
                col = col.map(|q| q * 0.35);
            }
            // A dark rim where the rust meets the paint.
            let rim = 1.0 - (m * (1.0 - m) * 4.0) * 0.45;
            let lit = 0.7 + 0.5 * luma(c);
            let c = mix3(c, col.map(|q| q * lit * rim), m * 0.95);
            mix3(c, mix3(c, ramp[1], 0.8), st.min(0.6))
        })
    }
}

// ---------- Craquelure ----------

pub struct Craquelure;

static CRAQ_META: EffectMeta = EffectMeta {
    id: "craquelure",
    name: "Craquelure",
    category: Category::Grime,
    description: "The network of fine cracks of an old painting: cupped plates of paint, dark cracks between them and yellowed varnish.",
    features: Features::NONE,
    controls: &[
        slider("size", "Cell Size", 0.0, 100.0, 1.0, 40.0),
        slider("width", "Crack Width", 0.0, 100.0, 1.0, 35.0),
        slider("depth", "Depth", 0.0, 100.0, 1.0, 60.0),
        slider("fine", "Fine Cracks", 0.0, 100.0, 1.0, 50.0),
        slider("warp", "Warp", 0.0, 100.0, 1.0, 50.0),
        slider("varnish", "Varnish", 0.0, 100.0, 1.0, 40.0),
    ],
};

impl Effect for Craquelure {
    fn meta(&self) -> &EffectMeta {
        &CRAQ_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let side = img.width().min(img.height()) as f32;
        let cell = side * (0.02 + 0.12 * pct(p, "size"));
        let crack_w = (side * 0.003 * (0.3 + 2.0 * pct(p, "width"))).max(ctx.px(1.1));
        let (depth, fine, warp, varnish) = (
            pct(p, "depth"),
            pct(p, "fine"),
            pct(p, "warp"),
            pct(p, "varnish"),
        );
        let seed = ctx.seed ^ 0xC4AC;
        let src = Src::new(img);
        render(img, |x, y| {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let q = cell * 2.0;
            let wx = fx + (fbm(fx / q, fy / q, seed ^ 1, 3) - 0.5) * cell * warp * 1.5;
            let wy = fy + (fbm(fx / q, fy / q, seed ^ 2, 3) - 0.5) * cell * warp * 1.5;
            let (_, d1, d2) = voronoi(wx, wy, cell, seed);
            let e = d2 - d1;
            let mut crack = 1.0 - smoothstep(0.0, crack_w, e);
            if fine > 0.0 {
                let (_, f1, f2) = voronoi(wx, wy, cell * 0.4, seed ^ 0x77);
                let thin = 1.0 - smoothstep(0.0, crack_w * 0.6, f2 - f1);
                crack = crack.max(thin * fine * 0.6);
            }
            // Cupped plates: their edges are lifted and catch less light.
            let plate = 1.0 - 0.18 * depth * (1.0 - smoothstep(0.0, cell * 0.3, e));
            let s = src.at(x as i32, y as i32);
            let mut c = [s[0] * plate, s[1] * plate, s[2] * plate];
            let aged = [c[0] * 0.98, c[1] * 0.9, c[2] * 0.66];
            c = mix3(c, aged, varnish * 0.7);
            mix3(c, c.map(|v| v * 0.2), crack * (0.3 + 0.7 * depth))
        })
    }
}

// ---------- Soot ----------

pub struct Soot;

static SOOT_META: EffectMeta = EffectMeta {
    id: "soot",
    name: "Soot",
    category: Category::Grime,
    description: "Smoke stains: soot climbs from an edge of the frame in uneven plumes and settles as fine dark grain.",
    features: Features::NONE,
    controls: &[
        slider("amount", "Amount", 0.0, 100.0, 1.0, 75.0),
        slider("height", "Height", 0.0, 100.0, 1.0, 55.0),
        dropdown(
            "side",
            "Side",
            &["bottom", "top", "left", "right", "edges"],
            "bottom",
        ),
        slider("turbulence", "Turbulence", 0.0, 100.0, 1.0, 50.0),
        slider("grain", "Grain", 0.0, 100.0, 1.0, 30.0),
    ],
};

impl Effect for Soot {
    fn meta(&self) -> &EffectMeta {
        &SOOT_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (wf, hf) = (img.width() as f32, img.height() as f32);
        let side = wf.min(hf);
        let (amount, turb, grain) = (pct(p, "amount"), pct(p, "turbulence"), pct(p, "grain"));
        let reach = 0.1 + 0.8 * pct(p, "height");
        let which = p.text("side");
        let seed = ctx.seed ^ 0x5007;
        let speck = (side / 700.0).max(ctx.px(1.0));
        let src = Src::new(img);
        render(img, |x, y| {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            // (along the edge, away from it), both as fractions of the frame.
            let (u, v) = match which {
                "top" => (fx / side, fy / hf),
                "left" => (fy / side, fx / wf),
                "right" => (fy / side, (wf - fx) / wf),
                "edges" => {
                    let e = fx.min(wf - fx).min(fy).min(hf - fy) / (side * 0.5);
                    (fx / side + fy / side, e)
                }
                _ => (fx / side, (hf - fy) / hf),
            };
            let bend = (fbm(u * 3.0, v * 2.0, seed ^ 1, 3) - 0.5) * 0.6 * turb;
            let plume = smoothstep(0.25, 0.75, fbm((u + bend) * 6.0, v * 1.8, seed, 5));
            let t = v / reach + (plume - 0.5) * (0.5 + 0.9 * turb);
            let mut d = (1.0 - smoothstep(0.0, 1.0, t)).powf(0.7) * (0.75 + 0.25 * plume) * amount;
            if grain > 0.0 {
                d += (cell_hash(x, y, speck, seed ^ 7) - 0.5) * grain * 0.35 * d.min(0.6) * 2.0;
            }
            let s = src.at(x as i32, y as i32);
            let c = [s[0], s[1], s[2]];
            mix3(c, [0.085, 0.07, 0.06], d.clamp(0.0, 0.95))
        })
    }
}

// ---------- Lens Dirt ----------

pub struct LensDirt;

static LENS_META: EffectMeta = EffectMeta {
    id: "lens-dirt",
    name: "Lens Dirt",
    category: Category::Grime,
    description: "Smudges, fingerprints and dust on the lens that only show up where light hits them: bright areas glow through the dirt.",
    features: Features::NONE,
    controls: &[
        slider("amount", "Amount", 0.0, 100.0, 1.0, 60.0),
        slider("smudges", "Smudges", 0.0, 100.0, 1.0, 60.0).within(0.0, 2000.0),
        slider("specks", "Specks", 0.0, 100.0, 1.0, 40.0),
        slider("glow", "Glow", 0.0, 100.0, 1.0, 50.0),
        slider("threshold", "Threshold", 0.0, 100.0, 1.0, 40.0),
        slider("haze", "Haze", 0.0, 100.0, 1.0, 20.0),
    ],
};

impl Effect for LensDirt {
    fn meta(&self) -> &EffectMeta {
        &LENS_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = (img.width() as usize, img.height() as usize);
        let (wf, hf) = (w as f32, h as f32);
        let side = wf.min(hf);
        let src = Src::new(img);
        let rgb = src.rgb_buf();
        let thr = pct(p, "threshold");
        let bright: Vec<[f32; 3]> = rgb
            .iter()
            .map(|c| {
                let k = smoothstep(thr, 1.0, luma(*c));
                c.map(|v| v * k)
            })
            .collect();
        let sigma = side * (0.02 + 0.1 * pct(p, "glow"));
        let mut light = gaussian_rgb(&bright, w as u32, h as u32, sigma);
        // Relative to the strongest glow: a small bright spot still lights the dirt.
        let top = light
            .iter()
            .map(|c| c[0].max(c[1]).max(c[2]))
            .fold(0.0f32, f32::max);
        let gain = 1.0 / top.max(0.2);
        for c in &mut light {
            *c = c.map(|v| (v * gain).min(1.0));
        }
        // Specks: soft out-of-focus dust discs.
        let mut dots = vec![0.0f32; w * h];
        let mut rng = Rng::new(ctx.seed ^ 0x1E25);
        let n = (pct(p, "specks") * 160.0 * area_k(wf, hf)) as usize;
        for _ in 0..n {
            let (x, y) = (rng.r(0.0, wf), rng.r(0.0, hf));
            let r = side * rng.r(0.002, 0.014);
            disc(&mut dots, w, h, x, y, r.max(ctx.px(1.0)), rng.r(0.3, 1.0));
        }
        // Fingerprints: ridges inside soft blobs.
        let prints: Vec<(f32, f32, f32, f32)> = (0..(pct(p, "smudges") * 5.0) as usize)
            .map(|_| {
                (
                    rng.r(0.0, wf),
                    rng.r(0.0, hf),
                    side * rng.r(0.06, 0.14),
                    rng.r(0.0, TAU),
                )
            })
            .collect();
        let ridge = (side * 0.0045).max(ctx.px(2.0));
        let (amount, smudges, specks, haze) = (
            pct(p, "amount"),
            pct(p, "smudges"),
            pct(p, "specks"),
            pct(p, "haze"),
        );
        let seed = ctx.seed ^ 0x1E26;
        render(img, |x, y| {
            let i = y as usize * w + x as usize;
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let smear = fbm(fx / (side * 0.1), fy / (side * 0.25), seed, 4);
            let mut dirt = smoothstep(0.4, 0.68, smear) * smudges;
            for &(px, py, r, a) in &prints {
                let (dx, dy) = (fx - px, fy - py);
                let (u, v) = (dx * a.cos() + dy * a.sin(), -dx * a.sin() + dy * a.cos());
                let d = (u * u + (v * 1.35).powi(2)).sqrt();
                if d < r {
                    let bend = fbm(fx / (side * 0.03), fy / (side * 0.03), seed ^ 5, 2) * 6.0;
                    let lines = 0.5 + 0.5 * (d / ridge + bend).sin();
                    dirt += lines * (1.0 - smoothstep(r * 0.5, r, d)) * 0.8;
                }
            }
            dirt += dots[i] * specks * 1.4;
            let k = dirt.min(1.5) * amount * 2.0;
            let lit = light[i];
            let glow = [
                lit[0] * k + haze * 0.25 * lit[0].max(0.03),
                lit[1] * k + haze * 0.25 * lit[1].max(0.03),
                lit[2] * k + haze * 0.25 * lit[2].max(0.03),
            ];
            screen(rgb[i], glow.map(|v| v.min(1.0)))
        })
    }
}

// ---------- Mould ----------

pub struct Mould;

static MOULD_META: EffectMeta = EffectMeta {
    id: "mold",
    name: "Mold",
    category: Category::Grime,
    description: "Spots of mold spread over the picture: dense colonies with growth rings and a fuzzy halo of spores.",
    features: Features::NONE,
    controls: &[
        slider("amount", "Amount", 0.0, 100.0, 1.0, 45.0).within(0.0, 1000.0),
        slider("size", "Size", 0.0, 100.0, 1.0, 50.0),
        slider("fuzz", "Fuzz", 0.0, 100.0, 1.0, 50.0),
        dropdown(
            "color",
            "Color",
            &["black", "green", "white", "pink"],
            "black",
        ),
        slider("opacity", "Opacity", 0.0, 100.0, 1.0, 85.0),
    ],
};

pub(super) fn mould(name: &str) -> [f32; 3] {
    match name {
        "green" => c3(62, 96, 44),
        "white" => c3(232, 232, 222),
        "pink" => c3(214, 120, 140),
        _ => c3(26, 28, 24),
    }
}

impl Effect for Mould {
    fn meta(&self) -> &EffectMeta {
        &MOULD_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (wf, hf) = (img.width() as f32, img.height() as f32);
        let side = wf.min(hf);
        let mut rng = Rng::new(ctx.seed ^ 0x3001);
        let n = 2 + (pct(p, "amount") * 30.0 * area_k(wf, hf)) as usize;
        let base = side * (0.01 + 0.05 * pct(p, "size"));
        // Colonies: (x, y, radius, seed); some grow in clusters.
        let mut spots: Vec<(f32, f32, f32, u64)> = Vec::new();
        for i in 0..n {
            let (x, y) = (rng.r(0.0, wf), rng.r(0.0, hf));
            let r = base * (0.3 + 1.7 * rng.f().powi(2));
            spots.push((x, y, r, ctx.seed ^ (i as u64 * 977 + 1)));
            for j in 0..(rng.f() * 4.0) as u64 {
                let a = rng.r(0.0, TAU);
                let d = r * rng.r(0.8, 2.0);
                let rr = r * rng.r(0.25, 0.6);
                spots.push((
                    x + a.cos() * d,
                    y + a.sin() * d,
                    rr,
                    ctx.seed ^ (i as u64 * 977 + 40 + j),
                ));
            }
        }
        let fuzz = pct(p, "fuzz");
        let col = mould(p.text("color"));
        let op = pct(p, "opacity");
        let speck = (side / 800.0).max(ctx.px(1.0));
        let seed = ctx.seed ^ 0x3002;
        let src = Src::new(img);
        render(img, |x, y| {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let mut cov = 0.0f32;
            for &(sx, sy, r, sd) in &spots {
                let reach = r * 1.6;
                if (fx - sx).abs() > reach || (fy - sy).abs() > reach {
                    continue;
                }
                let (dx, dy) = (fx - sx, fy - sy);
                let d = (dx * dx + dy * dy).sqrt() / r;
                if d > 1.6 {
                    continue;
                }
                let a = dy.atan2(dx);
                let wob =
                    1.0 + 0.7 * (value_noise(a.cos() * 2.0 + 4.0, a.sin() * 2.0 + 4.0, sd) - 0.5);
                let core = 1.0 - smoothstep(0.55 * wob, 0.85 * wob, d);
                let rings = 0.75 + 0.25 * (d * TAU * 3.0 + wob * 4.0).sin();
                let mut v = core * rings;
                let halo = (1.0 - smoothstep(0.8 * wob, 1.55 * wob, d)) * fuzz;
                if cell_hash(x, y, speck, sd) < halo * 0.55 {
                    v = v.max(0.8);
                }
                cov = cov.max(v);
            }
            let s = src.at(x as i32, y as i32);
            let c = [s[0], s[1], s[2]];
            if cov <= 0.0 {
                return c;
            }
            let tex = 0.8 + 0.4 * value_noise(fx / speck * 0.5, fy / speck * 0.5, seed);
            mix3(c, col.map(|q| q * tex), cov * op)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry;
    use gc_core::params::defaults;

    fn photo(w: u32, h: u32) -> Image {
        Image::from_fn(w, h, |x, y| {
            let v = ((x * 7 + y * 3) % 256) as u8;
            image::Rgba([
                v,
                (x * 255 / w.max(1)) as u8,
                (y * 255 / h.max(1)) as u8,
                255,
            ])
        })
    }

    fn ctx(pal: &gc_palette::Palette, seed: u64) -> EffectCtx<'_> {
        EffectCtx {
            palette: pal,
            seed,
            phase: 0.0,
            accel: None,
            scale: 1.0,
            objects: None,
            probe: None,
        }
    }

    fn grime() -> Vec<&'static dyn Effect> {
        registry::all()
            .iter()
            .copied()
            .filter(|e| e.meta().category == Category::Grime)
            .collect()
    }

    #[test]
    fn every_dirt_effect_marks_the_picture_the_same_way_each_time() {
        let img = photo(96, 64);
        let pal = gc_palette::find_builtin("Green Phosphor").unwrap().clone();
        let all = grime();
        assert_eq!(all.len(), 9);
        for e in all {
            let m = e.meta();
            assert!(!m.animated(), "{} is a still overlay", m.id);
            let p = defaults(m.controls);
            let out = e.apply(&img, &ctx(&pal, 4), &p);
            assert_eq!(out.dimensions(), img.dimensions(), "{}", m.id);
            assert_ne!(out.as_raw(), img.as_raw(), "{} changes the picture", m.id);
            assert!(out.pixels().all(|q| q[3] == 255), "{} keeps alpha", m.id);
            let again = e.apply(&img, &ctx(&pal, 4), &p);
            assert_eq!(out.as_raw(), again.as_raw(), "{} is deterministic", m.id);
            let other = e.apply(&img, &ctx(&pal, 5), &p);
            assert_ne!(out.as_raw(), other.as_raw(), "{} follows the seed", m.id);
        }
    }

    #[test]
    fn dirt_stays_off_when_its_amount_is_zero() {
        let img = photo(80, 80);
        let pal = gc_palette::find_builtin("Green Phosphor").unwrap().clone();
        let zero = |id: &str, keys: &[&str]| {
            let e = registry::get(id).unwrap();
            let mut p = defaults(e.meta().controls);
            for k in keys {
                p.set(k, 0.0);
            }
            e.apply(&img, &ctx(&pal, 2), &p)
        };
        assert_eq!(
            zero("dust-scratches", &["dust", "hairs", "scratches"]).as_raw(),
            img.as_raw()
        );
        assert_eq!(zero("mud-splatter", &["opacity"]).as_raw(), img.as_raw());
        assert_eq!(zero("water-stains", &["opacity"]).as_raw(), img.as_raw());
        assert_eq!(zero("mold", &["opacity"]).as_raw(), img.as_raw());
    }

    #[test]
    fn tiny_images_pass_through() {
        let img = photo(1, 1);
        let pal = gc_palette::find_builtin("Green Phosphor").unwrap().clone();
        for e in grime() {
            let out = e.apply(&img, &ctx(&pal, 3), &defaults(e.meta().controls));
            assert_eq!(out.dimensions(), (1, 1));
        }
    }
}
