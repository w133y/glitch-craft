//! Wave 2 — print and graphics: paper, copper engraving, ink bleed, stencil,
//! Japanese woodblock, risograph, ink wash, guilloché, photocopy, carbon copy,
//! lithography, impressionist strokes, smudging, embossing and outlines.
use super::{
    Src, TAU, blur1, c3, contrast, gauss, gradient, luma, luma_of, mix3, pct, ramp, ramp_colors,
    render, slope, smoothstep,
};
use crate::util::{fbm, hash2, value_noise};
use crate::{Category, Effect, EffectCtx, EffectMeta, Features};
use gc_core::params::{dial, dropdown, slider, toggle};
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

/// Paper: a light warm tone with fibres.
fn paper_at(x: u32, y: u32, seed: u64, base: [f32; 3]) -> [f32; 3] {
    let f = gauss(x, y, seed ^ 0xFAB) * 0.018;
    base.map(|c| c + f)
}

const PAPER: [f32; 3] = [0.95, 0.93, 0.88];

// ---------- Paper texture ----------

pub struct PaperTexture;

static PAPER_META: EffectMeta = EffectMeta {
    id: "paper-texture",
    name: "Paper Texture",
    category: Category::Print,
    description: "Prints the picture on real paper: fibres, creases from crumpling and a raking light.",
    features: Features::NONE,
    controls: &[
        slider("intensity", "Intensity", 0.0, 100.0, 1.0, 40.0),
        slider("fibres", "Fibres", 0.0, 100.0, 1.0, 50.0),
        slider("crumple", "Crumple", 0.0, 100.0, 1.0, 45.0),
        slider("crumpleScale", "Crumple Scale", 1.0, 100.0, 1.0, 40.0),
        slider("grain", "Grain", 0.0, 100.0, 1.0, 30.0),
        dial("light", "Light Angle", 135.0),
    ],
};

impl Effect for PaperTexture {
    fn meta(&self) -> &EffectMeta {
        &PAPER_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = img.dimensions();
        let (wu, hu) = (w as usize, h as usize);
        let side = w.min(h) as f32;
        let seed = ctx.seed;
        let (inten, fibres, crumple, grain) = (
            pct(p, "intensity"),
            pct(p, "fibres"),
            pct(p, "crumple"),
            pct(p, "grain"),
        );
        let scale = side * (0.04 + 0.4 * pct(p, "crumpleScale"));
        // Height: "crumpling" — fold ridges (|n − 0.5|), several scales.
        let height: Vec<f32> = (0..wu * hu)
            .into_par_iter()
            .map(|i| {
                let (x, y) = ((i % wu) as f32, (i / wu) as f32);
                let mut hgt = 0.0;
                let mut f = 1.0;
                for o in 0..4 {
                    let n = value_noise(x / scale * f, y / scale * f, seed.wrapping_add(o));
                    hgt += (0.5 - (n - 0.5).abs()) / f;
                    f *= 2.1;
                }
                hgt * crumple
            })
            .collect();
        let la = (p.num("light") as f32).to_radians();
        let (lx, ly) = (la.cos(), -la.sin());
        let src = Src::new(img);
        let k = scale * 0.6;
        render(img, |x, y| {
            let s = src.at(x as i32, y as i32);
            let i = y as usize * wu + x as usize;
            let xl = height[y as usize * wu + (x as usize).saturating_sub(1)];
            let xr = height[y as usize * wu + (x as usize + 1).min(wu - 1)];
            let yu = height[(y as usize).saturating_sub(1) * wu + x as usize];
            let yd = height[(y as usize + 1).min(hu - 1) * wu + x as usize];
            let (nx, ny) = ((xr - xl) * k, (yd - yu) * k);
            let shade = (nx * lx + ny * ly).clamp(-1.0, 1.0);
            let _ = height[i];
            // Fibres: thin elongated strips in several directions.
            let (fx, fy) = (x as f32, y as f32);
            let mut fib = 0.0f32;
            for (j, a) in [0.3f32, 1.4, 2.4].iter().enumerate() {
                let (c, sn) = (a.cos(), a.sin());
                let u = (fx * c + fy * sn) / 40.0;
                let v = (-fx * sn + fy * c) / 1.6;
                let n = value_noise(u, v, seed ^ (j as u64 + 0xF1));
                fib = fib.max(smoothstep(0.82, 0.95, n));
            }
            let g = gauss(x, y, seed ^ 0x6A1) * grain * 0.05;
            let light = 1.0 + shade * inten * 0.5 + g;
            let base = [s[0], s[1], s[2]];
            let lit = base.map(|c| (c * light).max(0.0));
            mix3(lit, [0.97, 0.96, 0.92], fib * fibres * 0.35 * inten)
        })
    }
}

// ---------- Copper engraving ----------

pub struct CopperEngraving;

static COPPER_META: EffectMeta = EffectMeta {
    id: "copper-engraving",
    name: "Copperplate Engraving",
    category: Category::Print,
    description: "An engraved banknote-style print: parallel lines that bend with the form and cross in the shadows.",
    features: PAL,
    controls: &[
        slider("density", "Line Density", 1.0, 100.0, 1.0, 45.0),
        slider("weight", "Line Weight", 0.0, 100.0, 1.0, 55.0),
        slider("cross", "Crosshatching", 0.0, 100.0, 1.0, 50.0),
        slider("follow", "Follow Form", 0.0, 100.0, 1.0, 60.0),
        slider("angle", "Angle", 0.0, 180.0, 1.0, 35.0),
        dropdown("ink", "Ink", &["black", "palette"], "black"),
    ],
};

impl Effect for CopperEngraving {
    fn meta(&self) -> &EffectMeta {
        &COPPER_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = img.dimensions();
        let (wu, hu) = (w as usize, h as usize);
        let side = w.min(h) as f32;
        let src = Src::new(img);
        let l0 = luma_of(&src);
        let l = blur1(&l0, wu, hu, side / 500.0);
        // Form: heavily blurred luminance bends the lines as if they flow around a volume.
        let form = blur1(&l0, wu, hu, side / 25.0);
        let spacing = side / (30.0 + 2.2 * p.num("density") as f32);
        let weight = pct(p, "weight");
        let cross = pct(p, "cross");
        let follow = pct(p, "follow") * spacing * 6.0;
        let a = (p.num("angle") as f32).to_radians();
        let (ca, sa) = (a.cos(), a.sin());
        let a2 = a + 1.05;
        let (cb, sb) = (a2.cos(), a2.sin());
        let (ink, paper) = if p.text("ink") == "palette" {
            let c = ramp_colors(ctx.palette);
            (c[0], c[c.len() - 1])
        } else {
            (c3(26, 22, 30), c3(240, 234, 220))
        };
        let line = |u: f32, dark: f32| -> f32 {
            // Stroke width grows with darkness ("burin swelling").
            let s = (u / spacing).rem_euclid(1.0);
            let d = (s - 0.5).abs() * 2.0;
            let wdt = (dark * (0.6 + weight * 0.9)).min(0.98);
            let aa = 1.5 / spacing;
            1.0 - smoothstep(1.0 - wdt - aa, 1.0 - wdt + aa, 1.0 - d)
        };
        render(img, |x, y| {
            let i = y as usize * wu + x as usize;
            let (px, py) = (x as f32, y as f32);
            let dark = 1.0 - contrast(l[i], 0.6);
            let bend = form[i] * follow;
            let u1 = px * ca + py * sa + bend;
            let mut cov = 1.0 - line(u1, dark);
            if dark > 0.45 && cross > 0.0 {
                let u2 = px * cb + py * sb - bend * 0.7;
                let k = smoothstep(0.45, 0.75, dark) * cross;
                cov = cov.max((1.0 - line(u2, dark * 0.9)) * k);
            }
            // The lightest areas — no lines, only "flick" dots.
            if dark < 0.12 {
                cov *= smoothstep(0.02, 0.12, dark);
            }
            mix3(paper, ink, cov.clamp(0.0, 1.0))
        })
    }
}

// ---------- Ink bleed ----------

pub struct InkBleed;

static BLEED_META: EffectMeta = EffectMeta {
    id: "ink-bleed",
    name: "Ink Bleed",
    category: Category::Print,
    description: "Ink soaking into absorbent paper: dark shapes spread with ragged, fibrous edges.",
    features: Features::NONE,
    controls: &[
        slider("radius", "Bleed Radius", 0.0, 100.0, 1.0, 40.0),
        slider("spread", "Ink Spread", 0.0, 100.0, 1.0, 50.0),
        slider("ragged", "Raggedness", 0.0, 100.0, 1.0, 55.0),
        slider("paperGrain", "Paper Grain", 0.0, 100.0, 1.0, 40.0),
        toggle("invert", "Invert", false),
    ],
};

impl Effect for InkBleed {
    fn meta(&self) -> &EffectMeta {
        &BLEED_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = img.dimensions();
        let (wu, hu) = (w as usize, h as usize);
        let side = w.min(h) as f32;
        let src = Src::new(img);
        let inv = p.flag("invert");
        let ink0: Vec<f32> = luma_of(&src)
            .into_iter()
            .map(|l| if inv { l } else { 1.0 - l })
            .collect();
        let radius = pct(p, "radius") * side / 60.0;
        let ink = blur1(&ink0, wu, hu, radius);
        let (spread, ragged, pg) = (pct(p, "spread"), pct(p, "ragged"), pct(p, "paperGrain"));
        let seed = ctx.seed;
        render(img, |x, y| {
            let i = y as usize * wu + x as usize;
            let (px, py) = (x as f32, y as f32);
            // Capillaries: fibrous anisotropic roughness of the border.
            let fib = value_noise(px / 18.0, py / 1.8, seed ^ 0xF1) * 0.5
                + value_noise(px / 1.8, py / 18.0, seed ^ 0xF2) * 0.5;
            let rough = fbm(px / side * 30.0, py / side * 30.0, seed ^ 0xF3, 3);
            let t = 0.68 - spread * 0.3 + (rough - 0.5 + (fib - 0.5) * 0.6) * ragged * 0.35;
            let core = smoothstep(t, t + 0.06, ink[i]);
            // A wet halo — lighter than the core.
            let halo = smoothstep(t - 0.18, t, ink[i]) * 0.25;
            let cov = (core.max(halo) + ink0[i] * 0.2).min(1.0);
            let base = paper_at(x, y, seed, PAPER).map(|c| c - gauss(x, y, seed ^ 0x9) * pg * 0.03);
            mix3(base, c3(18, 22, 40), cov)
        })
    }
}

// ---------- Stencil graffiti ----------

pub struct StencilSpray;

static STENCIL_META: EffectMeta = EffectMeta {
    id: "stencil-spray",
    name: "Stencil Spray",
    category: Category::Print,
    description: "A spray-painted stencil on a wall: hard cut tones, soft overspray, droplets and drips.",
    features: PAL,
    controls: &[
        slider("threshold", "Threshold", 0.0, 100.0, 1.0, 50.0),
        slider("layers", "Layers", 1.0, 4.0, 1.0, 2.0),
        slider("overspray", "Overspray", 0.0, 100.0, 1.0, 40.0),
        slider("droplets", "Droplets", 0.0, 100.0, 1.0, 45.0),
        toggle("drips", "Drips", true),
        dropdown("wall", "Wall", &["concrete", "brick", "white"], "concrete"),
    ],
};

fn wall_at(kind: &str, x: f32, y: f32, side: f32, seed: u64) -> [f32; 3] {
    let n = fbm(x / side * 12.0, y / side * 12.0, seed ^ 0xC0C, 4);
    let speck = hash2(x as u32, y as u32, seed ^ 0x5C) * 0.06;
    match kind {
        "brick" => {
            let bh = side / 14.0;
            let bw = bh * 2.6;
            let row = (y / bh).floor();
            let off = if row as i64 % 2 == 0 { 0.0 } else { bw * 0.5 };
            let (u, v) = (((x + off) / bw).fract() * bw, (y / bh).fract() * bh);
            let mortar = u < bh * 0.12 || v < bh * 0.12;
            if mortar {
                [0.72 + speck, 0.7 + speck, 0.66 + speck]
            } else {
                let k = 0.8 + n * 0.3;
                [0.6 * k + speck, 0.3 * k + speck, 0.22 * k + speck]
            }
        }
        "white" => [
            0.92 + n * 0.06 - speck,
            0.92 + n * 0.06 - speck,
            0.9 + n * 0.06 - speck,
        ],
        _ => {
            let k = 0.55 + n * 0.25 - speck;
            [k, k * 0.99, k * 0.96]
        }
    }
}

impl Effect for StencilSpray {
    fn meta(&self) -> &EffectMeta {
        &STENCIL_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = img.dimensions();
        let (wu, hu) = (w as usize, h as usize);
        let side = w.min(h) as f32;
        let src = Src::new(img);
        let l = blur1(&luma_of(&src), wu, hu, side / 300.0);
        let layers = p.num("layers").round().clamp(1.0, 4.0) as usize;
        let thr = pct(p, "threshold");
        // Paint level: 0 — wall, 1..=layers — stencil layers (darker is higher).
        let level: Vec<f32> = l
            .iter()
            .map(|&v| {
                let d = 1.0 - v + (thr - 0.5) * 0.6;
                (d * (layers as f32 + 1.0))
                    .floor()
                    .clamp(0.0, layers as f32)
            })
            .collect();
        let mist = blur1(&level, wu, hu, side / 80.0 + 1.0);
        let over = pct(p, "overspray");
        let drops = pct(p, "droplets");
        let seed = ctx.seed;
        // Drips: in chosen columns the paint runs down from the lower edge of a blot.
        let mut drip = vec![0.0f32; wu * hu];
        if p.flag("drips") {
            let dw = (side / 400.0).max(1.0) as usize;
            for x in (0..wu).step_by(dw) {
                if hash2(x as u32 / dw as u32, 7, seed) > 0.05 {
                    continue;
                }
                let mut remain = 0.0f32;
                let mut lv = 0.0;
                for y in 0..hu {
                    let v = level[y * wu + x];
                    if v > 0.0 {
                        remain = side * (0.03 + 0.15 * hash2(x as u32, y as u32 / 40, seed ^ 0xD));
                        lv = v;
                    } else if remain > 0.0 {
                        remain -= 1.0;
                        for k in 0..dw.min(wu - x) {
                            drip[y * wu + x + k] = lv;
                        }
                    }
                }
            }
        }
        let cols = ramp_colors(ctx.palette);
        let wall = p.text("wall").to_string();
        let ink_of = |lv: f32| ramp(&cols, 1.0 - lv / layers as f32);
        render(img, |x, y| {
            let i = y as usize * wu + x as usize;
            let (px, py) = (x as f32, y as f32);
            let mut c = wall_at(&wall, px, py, side, seed);
            // Spray mist around.
            let m = mist[i];
            if m > 0.01 {
                let grainy = hash2(x, y, seed ^ 0x51) < (m / layers as f32) * over * 1.4;
                if grainy {
                    c = mix3(c, ink_of(m.ceil().max(1.0)), 0.55);
                }
            }
            let lv = level[i].max(drip[i]);
            if lv > 0.0 {
                c = ink_of(lv);
                c = c.map(|v| v * (0.94 + 0.06 * hash2(x, y, seed ^ 0x77)));
            }
            // Droplets near the blot edges.
            if drops > 0.0 && level[i] == 0.0 && m > 0.05 {
                let cell = (side / 250.0).max(1.5);
                let (cx, cy) = ((px / cell) as u32, (py / cell) as u32);
                if hash2(cx, cy, seed ^ 0xD20) < drops * 0.05 * (m / layers as f32) {
                    c = ink_of(m.ceil().max(1.0));
                }
            }
            c
        })
    }
}

// ---------- Japanese woodblock ----------

pub struct Woodblock;

static WOOD_META: EffectMeta = EffectMeta {
    id: "woodblock",
    name: "Woodblock Print",
    category: Category::Print,
    description: "A Japanese woodblock print: flat colour blocks in traditional pigments, a dark key line and wood grain.",
    features: PAL,
    controls: &[
        slider("blocks", "Blocks", 2.0, 8.0, 1.0, 5.0),
        slider("keyLine", "Key Line", 0.0, 100.0, 1.0, 60.0),
        slider("woodGrain", "Wood Grain", 0.0, 100.0, 1.0, 45.0),
        slider("gradation", "Gradation", 0.0, 100.0, 1.0, 40.0),
        dropdown(
            "pigments",
            "Pigments",
            &["traditional", "palette"],
            "traditional",
        ),
    ],
};

pub(super) const PIGMENTS: [[f32; 3]; 8] = [
    c3(28, 26, 30),
    c3(32, 56, 96),
    c3(70, 110, 150),
    c3(180, 60, 40),
    c3(200, 150, 70),
    c3(120, 140, 100),
    c3(220, 190, 160),
    c3(238, 228, 205),
];

impl Effect for Woodblock {
    fn meta(&self) -> &EffectMeta {
        &WOOD_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = img.dimensions();
        let (wu, hu) = (w as usize, h as usize);
        let (wf, hf) = (w as f32, h as f32);
        let side = wf.min(hf);
        let src = Src::new(img);
        let rgb = crate::util::gaussian_rgb(&src.rgb_buf(), w, h, side / 250.0);
        let l: Vec<f32> = rgb.iter().map(|&c| luma(c)).collect();
        let edges = slope(&blur1(&l, wu, hu, side / 400.0), wu, hu, ctx.scale);
        let n = p.num("blocks").round().clamp(2.0, 8.0) as f32;
        let key = pct(p, "keyLine");
        let grain = pct(p, "woodGrain");
        let grad = pct(p, "gradation");
        let pal: Vec<[f32; 3]> = if p.text("pigments") == "palette" {
            ramp_colors(ctx.palette)
        } else {
            PIGMENTS.to_vec()
        };
        let seed = ctx.seed;
        render(img, |x, y| {
            let i = y as usize * wu + x as usize;
            // Flat colours: simplified colour → the nearest pigment.
            let c = rgb[i].map(|v| ((v * n).round() / n).clamp(0.0, 1.0));
            let mut best = pal[0];
            let mut bd = f32::MAX;
            for &q in &pal {
                let d = (q[0] - c[0]).powi(2) * 0.8
                    + (q[1] - c[1]).powi(2)
                    + (q[2] - c[2]).powi(2) * 0.7;
                if d < bd {
                    bd = d;
                    best = q;
                }
            }
            let (px, py) = (x as f32, y as f32);
            // Bokashi: a smooth darkening from the top, like the sky in a print.
            let top = (1.0 - py / hf).powi(2) * grad * 0.35;
            let mut o = best.map(|v| v * (1.0 - top));
            // Wood: grain along the board.
            let g = value_noise(px / side * 3.0, py / side * 60.0, seed ^ 0x70D) - 0.5;
            o = o.map(|v| v * (1.0 + g * grain * 0.12));
            let (gx, gy) = edges[i];
            let e = (gx * gx + gy * gy).sqrt();
            let line = smoothstep(0.05, 0.12, e) * key;
            mix3(o, c3(30, 26, 28), line)
        })
    }
}

// ---------- Risograph ----------

pub struct Riso;

static RISO_META: EffectMeta = EffectMeta {
    id: "riso-print",
    name: "Risograph",
    category: Category::Print,
    description: "A two-ink risograph print: grainy soy inks, slight misregistration and soft bleed.",
    features: PAL,
    controls: &[
        dropdown(
            "inks",
            "Inks",
            &["pink-blue", "red-teal", "orange-purple", "palette"],
            "pink-blue",
        ),
        slider("misreg", "Misregistration", 0.0, 100.0, 1.0, 35.0),
        slider("bleed", "Ink Bleed", 0.0, 100.0, 1.0, 30.0),
        slider("grain", "Grain", 0.0, 100.0, 1.0, 45.0),
        slider("dotSize", "Dot Size", 1.0, 100.0, 1.0, 25.0),
    ],
};

pub(super) fn riso_inks(name: &str, pal: &gc_palette::Palette) -> ([f32; 3], [f32; 3]) {
    match name {
        "red-teal" => (c3(232, 52, 60), c3(0, 131, 138)),
        "orange-purple" => (c3(255, 108, 47), c3(118, 91, 167)),
        "palette" => {
            let c = ramp_colors(pal);
            (c[c.len() / 2], c[0])
        }
        _ => (c3(255, 72, 176), c3(0, 120, 191)),
    }
}

impl Effect for Riso {
    fn meta(&self) -> &EffectMeta {
        &RISO_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = img.dimensions();
        let (wu, hu) = (w as usize, h as usize);
        let side = w.min(h) as f32;
        let (a, b) = riso_inks(p.text("inks"), ctx.palette);
        let src = Src::new(img);
        let buf = src.rgb_buf();
        // The density of each ink: how much light it would have to absorb.
        let absorb = |ink: [f32; 3], c: [f32; 3]| -> f32 {
            let need: f32 = (0..3).map(|k| (1.0 - c[k]) * (1.0 - ink[k])).sum();
            let can: f32 = (0..3)
                .map(|k| (1.0 - ink[k]).powi(2))
                .sum::<f32>()
                .max(1e-3);
            (need / can).clamp(0.0, 1.0)
        };
        let bleed = pct(p, "bleed") * side / 300.0;
        let da = blur1(
            &buf.iter().map(|&c| absorb(a, c)).collect::<Vec<_>>(),
            wu,
            hu,
            bleed,
        );
        let db = blur1(
            &buf.iter().map(|&c| absorb(b, c)).collect::<Vec<_>>(),
            wu,
            hu,
            bleed,
        );
        let off = pct(p, "misreg") * side / 120.0;
        let seed = ctx.seed;
        let (ox, oy) = (
            off * (hash2(1, 2, seed) - 0.5) * 2.0,
            off * (hash2(3, 4, seed) - 0.5) * 2.0,
        );
        let grain = pct(p, "grain");
        let cell = 1.0 + pct(p, "dotSize") * side / 200.0;
        let screen = |x: f32, y: f32, ang: f32, sd: u64| -> f32 {
            // A halftone screen + soy ink grain.
            let (c, s) = (ang.cos(), ang.sin());
            let (u, v) = ((x * c + y * s) / cell, (-x * s + y * c) / cell);
            let d = ((u.rem_euclid(1.0) - 0.5).powi(2) + (v.rem_euclid(1.0) - 0.5).powi(2)).sqrt()
                * 1.41;
            d * (1.0 - grain * 0.5) + hash2(x as u32, y as u32, sd) * grain * 0.5
        };
        let at = |v: &[f32], x: f32, y: f32| {
            let xi = (x as i64).clamp(0, wu as i64 - 1) as usize;
            let yi = (y as i64).clamp(0, hu as i64 - 1) as usize;
            v[yi * wu + xi]
        };
        render(img, |x, y| {
            let (px, py) = (x as f32, y as f32);
            let ka = (at(&da, px, py) > screen(px, py, 0.26, seed ^ 1)) as u8 as f32;
            let kb =
                (at(&db, px - ox, py - oy) > screen(px - ox, py - oy, 1.31, seed ^ 2)) as u8 as f32;
            let paper = paper_at(x, y, seed, c3(246, 242, 232));
            let mut o = paper;
            for k in 0..3 {
                o[k] *= 1.0 - ka * (1.0 - a[k]) * 0.92;
                o[k] *= 1.0 - kb * (1.0 - b[k]) * 0.92;
            }
            o
        })
    }
}

// ---------- Ink wash ----------

pub struct InkWash;

static WASH_META: EffectMeta = EffectMeta {
    id: "ink-wash",
    name: "Ink Wash",
    category: Category::Print,
    description: "East Asian ink painting: soft washes of diluted ink, dry-brush outlines and rice paper.",
    features: Features::NONE,
    controls: &[
        slider("wash", "Wash", 0.0, 100.0, 1.0, 55.0),
        slider("water", "Water", 0.0, 100.0, 1.0, 50.0),
        slider("dryBrush", "Dry Brush", 0.0, 100.0, 1.0, 45.0),
        slider("contrast", "Contrast", 0.0, 100.0, 1.0, 60.0),
    ],
};

impl Effect for InkWash {
    fn meta(&self) -> &EffectMeta {
        &WASH_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = img.dimensions();
        let (wu, hu) = (w as usize, h as usize);
        let side = w.min(h) as f32;
        let src = Src::new(img);
        let l0 = luma_of(&src);
        let water = pct(p, "water");
        let soft = blur1(&l0, wu, hu, side / 300.0 + water * side / 50.0);
        let fine = blur1(&l0, wu, hu, side / 500.0);
        let wide = blur1(&l0, wu, hu, side / 120.0);
        let (wash, dry, k) = (pct(p, "wash"), pct(p, "dryBrush"), pct(p, "contrast"));
        let grad = slope(&fine, wu, hu, ctx.scale);
        let seed = ctx.seed;
        render(img, |x, y| {
            let i = y as usize * wu + x as usize;
            let (px, py) = (x as f32, y as f32);
            // Wash: three tones of diluted ink with soft borders.
            let t = contrast(soft[i], k);
            let tone = smoothstep(0.62, 0.48, t) * 0.35 + smoothstep(0.4, 0.25, t) * 0.4;
            let bloom = (fbm(px / side * 8.0, py / side * 8.0, seed ^ 0xA1, 3) - 0.5) * water * 0.2;
            let mut ink = (tone + bloom).clamp(0.0, 1.0) * wash;
            // The outline is a difference of Gaussians; a dry brush breaks the line along the stroke.
            let dog = (wide[i] - fine[i]).max(0.0) * 14.0;
            let (gx, gy) = grad[i];
            let ang = gy.atan2(gx) + std::f32::consts::FRAC_PI_2;
            let (c, s) = (ang.cos(), ang.sin());
            let along = value_noise(
                (px * c + py * s) / 30.0,
                (-px * s + py * c) / 1.5,
                seed ^ 0xD7,
            );
            let broken = smoothstep(dry * 0.6, dry * 0.6 + 0.15, along);
            ink = ink.max(smoothstep(0.08, 0.3, dog) * (1.0 - dry * (1.0 - broken)));
            let paper = paper_at(x, y, seed, c3(240, 234, 220));
            mix3(paper, c3(20, 20, 24), ink.clamp(0.0, 1.0))
        })
    }
}

// ---------- Guilloché ----------

pub struct Guilloche;

static GUILLOCHE_META: EffectMeta = EffectMeta {
    id: "guilloche",
    name: "Guilloche",
    category: Category::Print,
    description: "Security-print line work like on banknotes: interlaced rosettes or waves that thicken with the picture.",
    features: PAL,
    controls: &[
        dropdown("mode", "Mode", &["rosette", "waves"], "rosette"),
        slider("density", "Line Density", 1.0, 100.0, 1.0, 50.0),
        slider("loops", "Loops", 2.0, 30.0, 1.0, 9.0),
        slider("amplitude", "Amplitude", 0.0, 100.0, 1.0, 50.0),
        slider("influence", "Image Influence", 0.0, 100.0, 1.0, 65.0),
    ],
};

impl Effect for Guilloche {
    fn meta(&self) -> &EffectMeta {
        &GUILLOCHE_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = img.dimensions();
        let (wu, hu) = (w as usize, h as usize);
        let (wf, hf) = (w as f32, h as f32);
        let side = wf.min(hf);
        let src = Src::new(img);
        let l = blur1(&luma_of(&src), wu, hu, side / 400.0);
        let spacing = side / (20.0 + 1.6 * p.num("density") as f32);
        let loops = p.num("loops").round() as f32;
        let amp = pct(p, "amplitude") * spacing * 4.0;
        let infl = pct(p, "influence");
        let rosette = p.text("mode") == "rosette";
        let cols = ramp_colors(ctx.palette);
        let (paper, ink_a, ink_b) = (
            cols[cols.len() - 1],
            cols[0],
            cols[(cols.len() / 3).min(cols.len() - 1)],
        );
        let (cx, cy) = (wf * 0.5, hf * 0.5);
        let fam = |u: f32, dark: f32| -> f32 {
            let s = (u / spacing).fract();
            let d = (s - 0.5).abs() * 2.0;
            let wdt = 0.12 + dark * 0.75 * infl + (1.0 - infl) * 0.25;
            smoothstep(1.0 - wdt - 0.12, 1.0 - wdt + 0.04, d)
        };
        render(img, |x, y| {
            let i = y as usize * wu + x as usize;
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let dark = 1.0 - l[i];
            let (u1, u2) = if rosette {
                let (dx, dy) = (px - cx, py - cy);
                let r = (dx * dx + dy * dy).sqrt();
                let th = dy.atan2(dx);
                (
                    r + amp * (loops * th).sin(),
                    r + amp * (loops * th + std::f32::consts::PI).sin() + spacing * 0.5,
                )
            } else {
                let k = loops * TAU / wf;
                (
                    py + amp * (px * k).sin(),
                    py + amp * (px * k * 0.5 + 1.7).sin() + spacing * 0.5,
                )
            };
            let a = fam(u1, dark);
            let b = fam(u2, dark);
            let o = mix3(paper, ink_a, a);
            mix3(o, ink_b, b * 0.85)
        })
    }
}

// ---------- Photocopy with fused toner ----------

pub struct XeroxMelt;

static XEROX_META: EffectMeta = EffectMeta {
    id: "xerox-melt",
    name: "Xerox Melt",
    category: Category::Print,
    description: "A copy of a copy: harsh toner, roller streaks, and dark areas melting down the page.",
    features: Features::NONE,
    controls: &[
        slider("threshold", "Threshold", 0.0, 100.0, 1.0, 50.0),
        slider("melt", "Melt", 0.0, 100.0, 1.0, 45.0),
        slider("streaks", "Streaks", 0.0, 100.0, 1.0, 40.0),
        slider("generations", "Generations", 1.0, 6.0, 1.0, 2.0),
    ],
};

impl Effect for XeroxMelt {
    fn meta(&self) -> &EffectMeta {
        &XEROX_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = img.dimensions();
        let (wu, hu) = (w as usize, h as usize);
        let side = w.min(h) as f32;
        let src = Src::new(img);
        let thr = 0.35 + pct(p, "threshold") * 0.3;
        let gens = p.num("generations").round().clamp(1.0, 6.0) as usize;
        // Each generation: blur → hard threshold (detail gets lost).
        let mut d: Vec<f32> = luma_of(&src).into_iter().map(|l| 1.0 - l).collect();
        for _ in 0..gens {
            d = blur1(&d, wu, hu, side / 700.0 + 0.6);
            d.iter_mut()
                .for_each(|v| *v = smoothstep(1.0 - thr - 0.08, 1.0 - thr + 0.08, *v));
        }
        // Toner runs down: a "memory" of darkness that fades with distance.
        let melt = pct(p, "melt");
        let decay = (-1.0 / (1.0 + melt * side / 25.0)).exp();
        let mut run = d.clone();
        let seed = ctx.seed;
        for x in 0..wu {
            let wob = 0.6 + 0.8 * hash2(x as u32 / 3, 0, seed ^ 0x3E);
            let k = decay.powf(1.0 / wob);
            let mut acc = 0.0f32;
            for y in 0..hu {
                let i = y * wu + x;
                acc = (acc * k).max(d[i]);
                run[i] = acc;
            }
        }
        let streaks = pct(p, "streaks");
        render(img, |x, y| {
            let i = y as usize * wu + x as usize;
            let melted = d[i].max(run[i] * melt * 0.9);
            let col = hash2(x, 1, seed ^ 0x57) < streaks * 0.03;
            let streak = if col { 0.35 * streaks } else { 0.0 };
            let noise = (hash2(x, y, seed ^ 0x99) - 0.5) * 0.15;
            let t = (melted + streak + noise * melted).clamp(0.0, 1.0);
            mix3(c3(236, 236, 230), c3(16, 16, 18), t)
        })
    }
}

// ---------- Carbon copy ----------

pub struct CarbonCopy;

static CARBON_META: EffectMeta = EffectMeta {
    id: "carbon-copy",
    name: "Carbon Copy",
    category: Category::Print,
    description: "A manifold carbon copy: waxy blue or purple pigment pressed through thin paper, with a faint ghost.",
    features: Features::NONE,
    controls: &[
        slider("pressure", "Pressure", 0.0, 100.0, 1.0, 55.0),
        slider("smudge", "Smudge", 0.0, 100.0, 1.0, 25.0),
        slider("ghost", "Ghost", 0.0, 100.0, 1.0, 30.0),
        dropdown("ink", "Ink", &["blue", "purple", "black"], "blue"),
    ],
};

pub(super) fn carbon_ink(name: &str) -> [f32; 3] {
    match name {
        "purple" => c3(92, 50, 140),
        "black" => c3(30, 30, 34),
        _ => c3(36, 60, 150),
    }
}

impl Effect for CarbonCopy {
    fn meta(&self) -> &EffectMeta {
        &CARBON_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = img.dimensions();
        let (wu, hu) = (w as usize, h as usize);
        let side = w.min(h) as f32;
        let src = Src::new(img);
        let l = blur1(
            &luma_of(&src),
            wu,
            hu,
            pct(p, "smudge") * side / 200.0 + 0.5,
        );
        let pressure = pct(p, "pressure");
        let ghost = pct(p, "ghost");
        let ink = carbon_ink(p.text("ink"));
        let seed = ctx.seed;
        let off = side / 90.0;
        let at = |x: f32, y: f32| {
            let xi = (x as i64).clamp(0, wu as i64 - 1) as usize;
            let yi = (y as i64).clamp(0, hu as i64 - 1) as usize;
            l[yi * wu + xi]
        };
        render(img, |x, y| {
            let (px, py) = (x as f32, y as f32);
            let dark = (1.0 - at(px, py)).powf(1.4);
            // The wax pigment lies unevenly: paper fibres and pressure blots.
            let fib = value_noise(px / 14.0, py / 1.5, seed ^ 0xCA) * 0.6
                + value_noise(px / 1.5, py / 14.0, seed ^ 0xCB) * 0.4;
            let press = fbm(px / side * 6.0, py / side * 6.0, seed ^ 0xCC, 3);
            let cov = (dark * (0.4 + pressure) * (0.6 + 0.6 * press) - (fib - 0.5) * 0.35)
                .clamp(0.0, 1.0);
            let g = (1.0 - at(px - off, py - off * 0.4)).powf(1.4) * ghost * 0.3;
            let paper = paper_at(x, y, seed, c3(238, 236, 228));
            mix3(paper, ink, cov.max(g))
        })
    }
}

// ---------- Lithographic stone ----------

pub struct Lithograph;

static LITHO_META: EffectMeta = EffectMeta {
    id: "lithograph",
    name: "Lithograph",
    category: Category::Print,
    description: "Greasy crayon on a grained stone: tones break into a fine, clustered tooth.",
    features: PAL,
    controls: &[
        slider("grit", "Grit", 0.0, 100.0, 1.0, 50.0),
        slider("crayon", "Crayon", 0.0, 100.0, 1.0, 50.0),
        slider("contrast", "Contrast", 0.0, 100.0, 1.0, 55.0),
        dropdown("ink", "Ink", &["black", "palette"], "black"),
    ],
};

impl Effect for Lithograph {
    fn meta(&self) -> &EffectMeta {
        &LITHO_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = img.dimensions();
        let (wu, hu) = (w as usize, h as usize);
        let side = w.min(h) as f32;
        let src = Src::new(img);
        let l = blur1(&luma_of(&src), wu, hu, side / 600.0);
        let (grit, crayon, k) = (pct(p, "grit"), pct(p, "crayon"), pct(p, "contrast"));
        let (ink, paper) = if p.text("ink") == "palette" {
            let c = ramp_colors(ctx.palette);
            (c[0], c[c.len() - 1])
        } else {
            (c3(24, 22, 26), c3(236, 230, 214))
        };
        let seed = ctx.seed;
        let gs = ctx.px(1.0) + grit * side / 400.0;
        render(img, |x, y| {
            let i = y as usize * wu + x as usize;
            let (px, py) = (x as f32, y as f32);
            let dark = 1.0 - contrast(l[i], k);
            // Stone grain: clustered "teeth" + fine noise.
            let tooth =
                value_noise(px / gs, py / gs, seed ^ 0x11) * 0.65 + hash2(x, y, seed ^ 0x12) * 0.35;
            let stroke = value_noise(px / (gs * 6.0), py / (gs * 1.5), seed ^ 0x13);
            let t = tooth * (1.0 - crayon * 0.35) + stroke * crayon * 0.35;
            let cov = smoothstep(t - 0.04, t + 0.04, dark);
            mix3(paper, ink, cov)
        })
    }
}

// ---------- Impressionist strokes ----------

pub struct Impressionist;

static IMPRESS_META: EffectMeta = EffectMeta {
    id: "impressionist",
    name: "Impressionist",
    category: Category::Print,
    description: "Paints the picture in short directional brush strokes with lively, broken colour.",
    features: Features::NONE,
    controls: &[
        slider("brush", "Brush Size", 1.0, 100.0, 1.0, 35.0).within(0.0, 10000.0),
        slider("length", "Stroke Length", 0.0, 100.0, 1.0, 50.0).within(-100.0, 800.0),
        slider("jitter", "Colour Jitter", 0.0, 100.0, 1.0, 40.0),
        slider("follow", "Follow Form", 0.0, 100.0, 1.0, 70.0),
    ],
};

impl Effect for Impressionist {
    fn meta(&self) -> &EffectMeta {
        &IMPRESS_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = img.dimensions();
        let (wu, hu) = (w as usize, h as usize);
        let side = w.min(h) as f32;
        let src = Src::new(img);
        let r = 1.0 + pct(p, "brush") * side / 60.0;
        let base = crate::util::gaussian_rgb(&src.rgb_buf(), w, h, r * 0.6);
        let l: Vec<f32> = base.iter().map(|&c| luma(c)).collect();
        let grad = gradient(&blur1(&l, wu, hu, r), wu, hu);
        let len = r * (1.0 + pct(p, "length") * 5.0);
        let jitter = pct(p, "jitter");
        let follow = pct(p, "follow");
        let (seed, k) = (ctx.seed, ctx.scale);
        let mut out = base.clone();
        // Strokes on a grid with step ~r in a random (deterministic) order.
        let step = (r * 0.9).max(1.0);
        let (gw, gh) = (
            (w as f32 / step).ceil() as u32,
            (h as f32 / step).ceil() as u32,
        );
        let mut cells: Vec<(u32, u32)> =
            (0..gh).flat_map(|y| (0..gw).map(move |x| (x, y))).collect();
        cells.sort_by_key(|&(x, y)| (hash2(x, y, seed ^ 0x5) * 1e6) as u32);
        // The strokes first (cheap), then they are painted band by band in parallel:
        // each band takes every stroke that reaches it in the same order, so the overlaps
        // come out exactly as when painting the whole picture in one pass.
        struct Stroke {
            cxi: u32,
            cyi: u32,
            col: [f32; 3],
            seg: (f32, f32, f32, f32),
            ll: f32,
            rr: f32,
            bx: (usize, usize),
            by: (usize, usize),
        }
        let mut strokes = Vec::with_capacity(cells.len());
        for (cxi, cyi) in cells {
            let x = (cxi as f32 + hash2(cxi, cyi, seed ^ 1)) * step;
            let y = (cyi as f32 + hash2(cxi, cyi, seed ^ 2)) * step;
            let (xi, yi) = ((x as usize).min(wu - 1), (y as usize).min(hu - 1));
            let i = yi * wu + xi;
            let mut col = base[i];
            let j = |k: u32| (hash2(cxi, cyi, seed ^ (10 + k as u64)) - 0.5) * jitter * 0.25;
            col = [col[0] + j(0), col[1] + j(1), col[2] + j(2)];
            let (gx, gy) = grad[i];
            let rand_a = hash2(cxi, cyi, seed ^ 3) * TAU;
            let edge_a = gy.atan2(gx) + std::f32::consts::FRAC_PI_2;
            let strong = ((gx * gx + gy * gy).sqrt() * 40.0).min(1.0) * follow;
            let a = if strong > 0.05 {
                edge_a
            } else {
                rand_a * 0.15 + 0.6
            };
            let a = a + (hash2(cxi, cyi, seed ^ 4) - 0.5) * (1.0 - strong) * 0.8;
            let ln = len * (0.6 + 0.6 * hash2(cxi, cyi, seed ^ 6));
            let (dx, dy) = (a.cos() * ln * 0.5, a.sin() * ln * 0.5);
            let (x0, y0, x1, y1) = (x - dx, y - dy, x + dx, y + dy);
            let rr = r * (0.7 + 0.4 * hash2(cxi, cyi, seed ^ 7));
            let bx0 = (x0.min(x1) - rr).floor().max(0.0) as usize;
            let by0 = (y0.min(y1) - rr).floor().max(0.0) as usize;
            let bx1 = ((x0.max(x1) + rr).ceil() as usize).min(wu - 1);
            let by1 = ((y0.max(y1) + rr).ceil() as usize).min(hu - 1);
            strokes.push(Stroke {
                cxi,
                cyi,
                col,
                seg: (x0, y0, x1, y1),
                ll: (dx * dx + dy * dy).max(1e-6) * 4.0,
                rr,
                bx: (bx0, bx1),
                by: (by0, by1),
            });
        }
        const BAND: usize = 32;
        out.par_chunks_mut(wu * BAND)
            .enumerate()
            .for_each(|(band, rows)| {
                let top = band * BAND;
                let bottom = top + rows.len() / wu - 1;
                for s in &strokes {
                    if s.by.1 < top || s.by.0 > bottom {
                        continue;
                    }
                    let (x0, y0, x1, y1) = s.seg;
                    let ll = s.ll;
                    for yy in s.by.0.max(top)..=s.by.1.min(bottom) {
                        for xx in s.bx.0..=s.bx.1 {
                            let (px, py) = (xx as f32 + 0.5, yy as f32 + 0.5);
                            let t = (((px - x0) * (x1 - x0) + (py - y0) * (y1 - y0)) / ll)
                                .clamp(0.0, 1.0);
                            let (qx, qy) = (x0 + (x1 - x0) * t - px, y0 + (y1 - y0) * t - py);
                            let d = (qx * qx + qy * qy).sqrt();
                            let rt = s.rr * (0.55 + 0.45 * (std::f32::consts::PI * t).sin());
                            let a = (rt - d + 0.5).clamp(0.0, 1.0);
                            if a > 0.0 {
                                // Bristles: strips along the stroke.
                                let bristle = 0.9
                                    + 0.1 * hash2((d * 3.0 / k) as u32, s.cxi ^ s.cyi, seed ^ 8);
                                let o = &mut rows[(yy - top) * wu + xx];
                                *o = mix3(*o, s.col.map(|v| v * bristle), a * 0.9);
                            }
                        }
                    }
                }
            });
        render(img, |x, y| out[y as usize * wu + x as usize])
    }
}

// ---------- Smudge ----------

pub struct Smudge;

static SMUDGE_META: EffectMeta = EffectMeta {
    id: "smudge",
    name: "Smudge",
    category: Category::Print,
    description: "Smears the paint along the forms, as if dragged by a wet brush, leaving bristle streaks.",
    features: Features::NONE,
    controls: &[
        slider("brush", "Brush Size", 1.0, 60.0, 1.0, 6.0).px(),
        slider("length", "Stroke Length", 2.0, 200.0, 1.0, 40.0)
            .within(1.0, 800.0)
            .px(),
        slider("sharpness", "Sharpness", 0.0, 100.0, 1.0, 40.0),
        slider("bristles", "Bristles", 0.0, 100.0, 1.0, 35.0),
        dropdown("direction", "Direction", &["flow", "angle"], "flow"),
        dial("angle", "Angle", 45.0),
    ],
};

/// The stroke direction at each pixel (a unit vector, either way along it): along the
/// forms (the edge tangent of the smoothed structure tensor) or at one angle. Where there
/// is no form, the flow leans to `angle`.
fn smudge_flow(
    base: &[[f32; 3]],
    w: usize,
    h: usize,
    brush: f32,
    angle: f32,
    flow: bool,
) -> Vec<(f32, f32)> {
    // Screen y points down; the dial turns counter-clockwise.
    let (fx, fy) = (angle.cos(), -angle.sin());
    if !flow {
        return vec![(fx, fy); w * h];
    }
    let l: Vec<f32> = base.iter().map(|&c| luma(c)).collect();
    let g = gradient(&l, w, h);
    let sigma = brush.max(1.0) * 1.5;
    let jxx = blur1(
        &g.iter().map(|d| d.0 * d.0).collect::<Vec<_>>(),
        w,
        h,
        sigma,
    );
    let jyy = blur1(
        &g.iter().map(|d| d.1 * d.1).collect::<Vec<_>>(),
        w,
        h,
        sigma,
    );
    let jxy = blur1(
        &g.iter().map(|d| d.0 * d.1).collect::<Vec<_>>(),
        w,
        h,
        sigma,
    );
    // A faint tensor across the preferred direction: it wins only where the picture is flat.
    const EPS: f32 = 4e-5;
    let (nx, ny) = (-fy, fx);
    (0..w * h)
        .into_par_iter()
        .map(|i| {
            let (a, b, c) = (
                jxx[i] + EPS * nx * nx,
                jyy[i] + EPS * ny * ny,
                jxy[i] + EPS * nx * ny,
            );
            // The stroke follows the eigenvector of the smaller eigenvalue (across the
            // gradient). Only `sqrt` here: the same bits on every system.
            let l = 0.5 * (a + b) - (0.25 * (a - b) * (a - b) + c * c).sqrt();
            let (u, v) = ((c, l - a), (l - b, c));
            let (ex, ey) = if u.0 * u.0 + u.1 * u.1 >= v.0 * v.0 + v.1 * v.1 {
                u
            } else {
                v
            };
            let n = (ex * ex + ey * ey).sqrt();
            if n > 1e-12 {
                (ex / n, ey / n)
            } else {
                (fx, fy)
            }
        })
        .collect()
}

impl Effect for Smudge {
    fn meta(&self) -> &EffectMeta {
        &SMUDGE_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = img.dimensions();
        let (wu, hu) = (w as usize, h as usize);
        let brush = (p.num("brush") as f32).max(0.5);
        let len = (p.num("length") as f32).max(1.0);
        let rgb = Src::new(img).rgb_buf();
        // Wet paint: the colours soften a little under the brush before they are dragged.
        let base = if brush * 0.3 >= 0.5 {
            crate::util::gaussian_rgb(&rgb, w, h, brush * 0.3)
        } else {
            rgb
        };
        let angle = (p.num("angle") as f32).to_radians();
        let dir = smudge_flow(&base, wu, hu, brush, angle, p.text("direction") != "angle");
        // Bristles: fine noise smeared along the same paths turns into streaks.
        let noise: Vec<f32> = (0..wu * hu)
            .map(|i| hash2((i % wu) as u32, (i / wu) as u32, ctx.seed ^ 0x5D))
            .collect();
        let noise = blur1(&noise, wu, hu, (brush * 0.2).max(0.6));
        let paint = Src::from_rgb(wu, hu, base);
        let steps = (len / 2.0).ceil().clamp(1.0, 96.0) as usize;
        let dt = len / 2.0 / steps as f32;
        let smeared: Vec<([f32; 3], f32)> = (0..wu * hu)
            .into_par_iter()
            .map(|i| {
                let (x, y) = ((i % wu) as f32 + 0.5, (i / wu) as f32 + 0.5);
                let c0 = paint.sample(x, y);
                let (mut acc, mut ns, mut sum) = ([c0[0], c0[1], c0[2]], noise[i], 1.0f32);
                for sign in [1.0f32, -1.0] {
                    let (mut px, mut py) = (x, y);
                    let (mut vx, mut vy) = (dir[i].0 * sign, dir[i].1 * sign);
                    for k in 1..=steps {
                        px += vx * dt;
                        py += vy * dt;
                        if px < 0.0 || py < 0.0 || px >= w as f32 || py >= h as f32 {
                            break;
                        }
                        let j = py as usize * wu + px as usize;
                        let (mut dx, mut dy) = dir[j];
                        if dx * vx + dy * vy < 0.0 {
                            (dx, dy) = (-dx, -dy);
                        }
                        (vx, vy) = (dx, dy);
                        // The paint thins out towards the stroke ends.
                        let wt = 1.0 - k as f32 / (steps + 1) as f32;
                        let c = paint.sample(px, py);
                        for ch in 0..3 {
                            acc[ch] += c[ch] * wt;
                        }
                        ns += noise[j] * wt;
                        sum += wt;
                    }
                }
                (acc.map(|v| v / sum), ns / sum)
            })
            .collect();
        // Streak contrast normalised, so "Bristles" looks the same at any stroke length.
        let n = smeared.len() as f32;
        let mean = smeared.iter().map(|s| s.1).sum::<f32>() / n;
        let sd = (smeared.iter().map(|s| (s.1 - mean).powi(2)).sum::<f32>() / n)
            .sqrt()
            .max(1e-6);
        let col: Vec<[f32; 3]> = smeared.iter().map(|s| s.0).collect();
        let sharp = pct(p, "sharpness") * 1.5;
        let soft = if sharp > 0.0 {
            crate::util::gaussian_rgb(&col, w, h, 1.5)
        } else {
            col.clone()
        };
        let bristles = pct(p, "bristles") * 0.18;
        render(img, |x, y| {
            let i = y as usize * wu + x as usize;
            let z = ((smeared[i].1 - mean) / sd).clamp(-2.5, 2.5);
            let k = 1.0 + bristles * z;
            let (c, s) = (col[i], soft[i]);
            [0, 1, 2].map(|ch| (c[ch] + (c[ch] - s[ch]) * sharp) * k)
        })
    }
}

// ---------- Embossing ----------

pub struct Emboss;

static EMBOSS_META: EffectMeta = EffectMeta {
    id: "emboss",
    name: "Emboss",
    category: Category::Print,
    description: "Presses the picture into a surface: raised or engraved relief, or polished metal.",
    features: Features::NONE,
    controls: &[
        dropdown("mode", "Mode", &["emboss", "engrave", "metal"], "emboss"),
        slider("depth", "Depth", 0.0, 100.0, 1.0, 60.0),
        dial("light", "Light Angle", 135.0),
        toggle("keepColour", "Keep Colour", false),
    ],
};

impl Effect for Emboss {
    fn meta(&self) -> &EffectMeta {
        &EMBOSS_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = img.dimensions();
        let (wu, hu) = (w as usize, h as usize);
        let side = w.min(h) as f32;
        let src = Src::new(img);
        let l = blur1(&luma_of(&src), wu, hu, side / 700.0 + ctx.px(0.5));
        let grad = slope(&l, wu, hu, ctx.scale);
        let mode = p.text("mode");
        let sign = if mode == "engrave" { -1.0 } else { 1.0 };
        let depth = pct(p, "depth") * 6.0;
        let la = (p.num("light") as f32).to_radians();
        let (lx, ly) = (la.cos(), -la.sin());
        let keep = p.flag("keepColour");
        render(img, |x, y| {
            let i = y as usize * wu + x as usize;
            let (gx, gy) = grad[i];
            let s = -(gx * lx + gy * ly) * depth * sign;
            match mode {
                "metal" => {
                    // Polished metal: reflection bands by slope.
                    let v = (0.5 + s).clamp(0.0, 1.0);
                    let band = 0.5 + 0.5 * (v * 9.0).sin();
                    let m = 0.25 + 0.55 * v + 0.2 * band;
                    [m * 0.95, m * 0.97, m]
                }
                _ => {
                    if keep {
                        let c = src.at(x as i32, y as i32);
                        [c[0] + s, c[1] + s, c[2] + s]
                    } else {
                        [0.5 + s; 3]
                    }
                }
            }
        })
    }
}

// ---------- Outlines ----------

pub struct EdgeLines;

static EDGE_META: EffectMeta = EffectMeta {
    id: "edge-lines",
    name: "Edge Lines",
    category: Category::Print,
    description: "Traces the edges of the picture as clean lines, like an ink outline drawing.",
    features: PAL,
    controls: &[
        slider("threshold", "Threshold", 0.0, 100.0, 1.0, 35.0),
        slider("thickness", "Thickness", 1.0, 100.0, 1.0, 25.0),
        slider("detail", "Detail", 0.0, 100.0, 1.0, 50.0),
        dropdown(
            "color",
            "Color",
            &["black", "white", "palette", "image"],
            "black",
        ),
        dropdown(
            "background",
            "Background",
            &["white", "black", "photo"],
            "white",
        ),
    ],
};

impl Effect for EdgeLines {
    fn meta(&self) -> &EffectMeta {
        &EDGE_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = img.dimensions();
        let (wu, hu) = (w as usize, h as usize);
        let side = w.min(h) as f32;
        let src = Src::new(img);
        let detail = pct(p, "detail");
        let l = blur1(&luma_of(&src), wu, hu, side / 300.0 * (1.2 - detail));
        let mag: Vec<f32> = slope(&l, wu, hu, ctx.scale)
            .into_iter()
            .map(|(gx, gy)| (gx * gx + gy * gy).sqrt())
            .collect();
        // Thickness: blur the outline strength and threshold it — the line widens evenly.
        let thick = pct(p, "thickness") * side / 250.0;
        let m = blur1(&mag, wu, hu, thick);
        let mut sorted: Vec<f32> = m.iter().step_by(5).copied().collect();
        sorted.sort_by(f32::total_cmp);
        let top = sorted[sorted.len() * 99 / 100].max(1e-4);
        let thr = 0.05 + pct(p, "threshold") * 0.5;
        let cols = ramp_colors(ctx.palette);
        let mode = p.text("color");
        let bg = p.text("background");
        render(img, |x, y| {
            let i = y as usize * wu + x as usize;
            let s = src.at(x as i32, y as i32);
            let photo = [s[0], s[1], s[2]];
            let base = match bg {
                "black" => [0.0; 3],
                "photo" => photo,
                _ => [1.0; 3],
            };
            let v = m[i] / top;
            let a = smoothstep(thr, thr + 0.12, v);
            let ink = match mode {
                "white" => [1.0; 3],
                "palette" => ramp(&cols, 1.0 - v.min(1.0)),
                "image" => photo.map(|c| c * 0.85),
                _ => [0.0; 3],
            };
            mix3(base, ink, a)
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::{Category, EffectCtx, registry};
    use gc_core::Image;
    use gc_core::params::defaults;

    #[test]
    fn print_effects_change_the_picture_and_are_deterministic() {
        let img = Image::from_fn(96, 64, |x, y| {
            let d = ((x as f32 - 48.0).powi(2) + (y as f32 - 32.0).powi(2)).sqrt();
            let v = if d < 20.0 { 40 } else { 200 };
            image::Rgba([v, (x * 2) as u8, (y * 3) as u8, 255])
        });
        let pal = gc_palette::find_builtin("Green Phosphor").unwrap().clone();
        let ctx = EffectCtx {
            palette: &pal,
            seed: 4,
            phase: 0.0,
            accel: None,
            scale: 1.0,
            objects: None,
            probe: None,
        };
        let ids: Vec<_> = registry::all()
            .iter()
            .filter(|e| e.meta().category == Category::Print)
            .collect();
        assert_eq!(ids.len(), 15);
        for e in ids {
            let id = e.meta().id;
            let out = e.apply(&img, &ctx, &defaults(e.meta().controls));
            assert_eq!(out.dimensions(), img.dimensions(), "{id}");
            assert_ne!(out.as_raw(), img.as_raw(), "{id} changes the picture");
            let again = e.apply(&img, &ctx, &defaults(e.meta().controls));
            assert_eq!(out.as_raw(), again.as_raw(), "{id} is deterministic");
            let tiny = Image::from_pixel(1, 1, image::Rgba([9, 9, 9, 255]));
            assert_eq!(
                e.apply(&tiny, &ctx, &defaults(e.meta().controls))
                    .dimensions(),
                (1, 1)
            );
        }
    }

    #[test]
    fn smudge_drags_the_paint_along_the_stroke() {
        use crate::Effect;
        let pal = gc_palette::builtin()[0].clone();
        let ctx = EffectCtx {
            palette: &pal,
            seed: 1,
            phase: 0.0,
            accel: None,
            scale: 1.0,
            objects: None,
            probe: None,
        };
        let stripes = |vertical: bool| {
            Image::from_fn(64, 64, |x, y| {
                let v = if (if vertical { x } else { y }) / 4 % 2 == 0 {
                    0
                } else {
                    255
                };
                image::Rgba([v, v, v, 255])
            })
        };
        let p = defaults(super::SMUDGE_META.controls)
            .with("direction", "angle")
            .with("angle", 0.0)
            .with("brush", 1.0)
            .with("bristles", 0.0)
            .with("sharpness", 0.0)
            .with("length", 24.0);
        // The spread of the values in the middle: stripes that survived keep it.
        let spread = |img: &Image| {
            let v: Vec<f32> = (16..48)
                .flat_map(|y| (16..48).map(move |x| (x, y)))
                .map(|(x, y)| img.get_pixel(x, y)[0] as f32)
                .collect();
            let m = v.iter().sum::<f32>() / v.len() as f32;
            (v.iter().map(|a| (a - m).powi(2)).sum::<f32>() / v.len() as f32).sqrt()
        };
        let across = super::Smudge.apply(&stripes(true), &ctx, &p);
        let along = super::Smudge.apply(&stripes(false), &ctx, &p);
        assert!(
            spread(&along) > spread(&across) * 3.0,
            "{} vs {}",
            spread(&along),
            spread(&across)
        );
    }
}
