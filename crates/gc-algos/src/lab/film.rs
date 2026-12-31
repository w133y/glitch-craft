//! Wave 1 — photo and film: 35 mm film, grain, light leak, b/w vintage, film burn,
//! toner transfer, cyanotype, thermal camera and gradient map.
use super::{
    Src, blur1, c3, contrast, gauss, luma, luma_of, mix3, pct, ramp, ramp_colors, render, screen,
    smoothstep, vignette,
};
use crate::util::{fbm, hash2, value_noise};
use crate::{Category, Effect, EffectCtx, EffectMeta, Features};
use gc_core::params::{dropdown, slider, toggle};
use gc_core::{Image, ParamMap};

fn too_small(img: &Image) -> bool {
    img.width() < 2 || img.height() < 2
}

/// Film grain: clusters of `size` px, stronger in midtones and shadows.
fn grain_at(x: u32, y: u32, size: f32, seed: u64) -> f32 {
    if size <= 1.05 {
        return gauss(x, y, seed);
    }
    let (fx, fy) = (x as f32 / size, y as f32 / size);
    let a = value_noise(fx, fy, seed) - 0.5;
    let b = value_noise(fx * 2.1 + 7.3, fy * 2.1 + 1.7, seed ^ 0x33) - 0.5;
    (a * 1.4 + b * 0.9) * 1.3 + gauss(x, y, seed ^ 0x77) * 0.25
}

// ---------- 35 mm film ----------

pub struct Film35;

static FILM35_META: EffectMeta = EffectMeta {
    id: "film-35mm",
    name: "35mm Film",
    category: Category::Film,
    description: "A colour film stock look: tinted shadows, soft contrast, grain, dust and a light leak.",
    features: Features::NONE,
    controls: &[
        dropdown(
            "shadowTone",
            "Shadow Tone",
            &["teal", "green", "warm", "neutral"],
            "teal",
        ),
        slider("contrast", "Contrast", 0.0, 100.0, 1.0, 60.0),
        slider("lift", "Lifted Shadows", 0.0, 100.0, 1.0, 35.0),
        slider("grain", "Grain", 0.0, 100.0, 1.0, 35.0),
        slider("dust", "Dust", 0.0, 100.0, 1.0, 20.0),
        slider("leak", "Light Leak", 0.0, 100.0, 1.0, 25.0),
    ],
};

/// A light leak spot near the frame edge: `(x, y, radius)` in pixels.
fn leak_spots(w: f32, h: f32, seed: u64, edge: &str, size: f32) -> Vec<(f32, f32, f32, f32)> {
    let side = w.min(h);
    let pick = |k: u32| hash2(k, 11, seed);
    let edge = match edge {
        "random" => ["left", "right", "top", "bottom", "corner"][(pick(0) * 5.0) as usize % 5],
        e => e,
    };
    (0..3)
        .map(|i| {
            let t = 0.15 + 0.7 * pick(i + 1);
            let off = side * (0.02 + 0.08 * pick(i + 10));
            let (x, y) = match edge {
                "left" => (-off, h * t),
                "right" => (w + off, h * t),
                "top" => (w * t, -off),
                "bottom" => (w * t, h + off),
                _ => (w * (0.05 * t), h * (0.05 + 0.3 * t)),
            };
            let r = side * size * (0.25 + 0.3 * pick(i + 20));
            // An ellipse along the edge: stretched.
            let along = 1.6 + pick(i + 30);
            (x, y, r, along)
        })
        .collect()
}

/// Light leak strength at a point: 0…1+.
fn leak_at(spots: &[(f32, f32, f32, f32)], x: f32, y: f32, w: f32, h: f32) -> f32 {
    spots
        .iter()
        .map(|&(sx, sy, r, along)| {
            // The stretch axis runs along the nearest edge.
            let vertical = sx <= 0.0 || sx >= w;
            let (dx, dy) = if vertical {
                ((x - sx) / r, (y - sy) / (r * along))
            } else if sy <= 0.0 || sy >= h {
                ((x - sx) / (r * along), (y - sy) / r)
            } else {
                ((x - sx) / (r * along), (y - sy) / (r * along))
            };
            (-(dx * dx + dy * dy) * 1.6).exp()
        })
        .sum()
}

/// Light leak colours from the core to the edge.
pub(super) fn leak_color(t: f32, tone: &str) -> [f32; 3] {
    let stops: [[f32; 3]; 3] = match tone {
        "red" => [c3(255, 236, 210), c3(255, 80, 40), c3(150, 10, 20)],
        "magenta" => [c3(255, 230, 245), c3(255, 70, 160), c3(120, 20, 120)],
        "gold" => [c3(255, 250, 220), c3(255, 196, 70), c3(170, 90, 10)],
        _ => [c3(255, 244, 214), c3(255, 140, 40), c3(200, 40, 20)],
    };
    let t = t.clamp(0.0, 1.0);
    if t > 0.5 {
        mix3(stops[1], stops[0], (t - 0.5) * 2.0)
    } else {
        mix3(stops[2], stops[1], t * 2.0)
    }
}

pub(super) fn shadow_tone(name: &str) -> [f32; 3] {
    match name {
        "green" => [-0.02, 0.05, 0.0],
        "warm" => [0.06, 0.01, -0.05],
        "neutral" => [0.0, 0.0, 0.0],
        _ => [-0.05, 0.03, 0.06],
    }
}

impl Effect for Film35 {
    fn meta(&self) -> &EffectMeta {
        &FILM35_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = img.dimensions();
        let (wf, hf) = (w as f32, h as f32);
        let side = wf.min(hf);
        let src = Src::new(img);
        let tint = shadow_tone(p.text("shadowTone"));
        let (k, lift, grain, dust, leak) = (
            pct(p, "contrast"),
            pct(p, "lift"),
            pct(p, "grain"),
            pct(p, "dust"),
            pct(p, "leak"),
        );
        let seed = ctx.seed;
        let spots = leak_spots(wf, hf, seed, "random", 0.9);
        let gsize = (side / 700.0).max(ctx.px(1.0));
        let speck = (side / 500.0).max(ctx.px(1.0));
        render(img, |x, y| {
            let s = src.at(x as i32, y as i32);
            let mut c = [s[0], s[1], s[2]];
            let l = luma(c);
            for ch in &mut c {
                *ch = contrast(*ch, k);
                // Lifted shadows: black becomes milky grey, highlights barely change.
                *ch = lift * 0.14 + *ch * (1.0 - lift * 0.14);
            }
            let shade = (1.0 - l).powi(2);
            for i in 0..3 {
                c[i] += tint[i] * shade * 1.6 - tint[i] * l * l * 0.5;
            }
            // Warm highlights, muted saturation.
            let m = luma(c);
            c = mix3([m; 3], c, 0.88);
            c[0] += 0.02 * l;
            c[2] -= 0.02 * l;
            let g = grain_at(x, y, gsize, seed) * grain * 0.14 * (0.4 + 2.4 * l * (1.0 - l));
            for ch in &mut c {
                *ch += g;
            }
            // Dust: rare dark and light specks.
            let (cx, cy) = ((x as f32 / speck) as u32, (y as f32 / speck) as u32);
            let r = hash2(cx, cy, seed ^ 0xD057);
            if r < dust * 0.004 {
                let dark = hash2(cx, cy, seed ^ 0xD058) < 0.7;
                let v = if dark { 0.08 } else { 0.95 };
                c = mix3(c, [v; 3], 0.85);
            }
            if leak > 0.0 {
                let f = leak_at(&spots, x as f32 + 0.5, y as f32 + 0.5, wf, hf) * leak;
                if f > 0.003 {
                    c = screen(c, leak_color(f, "warm").map(|v| v * f.min(1.0)));
                }
            }
            c
        })
    }
}

// ---------- Film grain ----------

pub struct FilmGrain;

static GRAIN_META: EffectMeta = EffectMeta {
    id: "film-grain",
    name: "Film Grain",
    category: Category::Film,
    description: "Photographic grain that follows the brightness and builds up in the shadows.",
    features: Features::NONE,
    controls: &[
        slider("amount", "Amount", 0.0, 100.0, 1.0, 50.0),
        slider("size", "Size", 1.0, 100.0, 1.0, 20.0),
        slider("shadows", "Shadow Grain", 0.0, 100.0, 1.0, 60.0),
        toggle("colour", "Colour Grain", false),
    ],
};

impl Effect for FilmGrain {
    fn meta(&self) -> &EffectMeta {
        &GRAIN_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let src = Src::new(img);
        let amount = pct(p, "amount");
        let shadows = pct(p, "shadows");
        let side = img.width().min(img.height()) as f32;
        let size = ctx.px(1.0) + pct(p, "size") * 4.0 * (side / 800.0).max(ctx.px(0.5));
        let colour = p.flag("colour");
        let seed = ctx.seed;
        render(img, |x, y| {
            let s = src.at(x as i32, y as i32);
            let c = [s[0], s[1], s[2]];
            let l = luma(c);
            // Midtones are the grainiest; "developed" grain also shows in the shadows.
            let mid = 4.0 * l * (1.0 - l);
            let wgt = mid * (1.0 - shadows) + ((1.0 - l).powf(0.6) * 1.2) * shadows;
            let k = amount * 0.22 * (0.15 + wgt);
            if colour {
                let g = [
                    grain_at(x, y, size, seed),
                    grain_at(x, y, size, seed ^ 0x1111),
                    grain_at(x, y, size, seed ^ 0x2222),
                ];
                [c[0] + g[0] * k, c[1] + g[1] * k, c[2] + g[2] * k]
            } else {
                let g = grain_at(x, y, size, seed) * k;
                [c[0] + g, c[1] + g, c[2] + g]
            }
        })
    }
}

// ---------- Light leak ----------

pub struct LightLeak;

static LEAK_META: EffectMeta = EffectMeta {
    id: "light-leak",
    name: "Light Leak",
    category: Category::Film,
    description: "Warm light that slipped into the camera: glowing streaks from the edge of the frame.",
    features: Features::NONE,
    controls: &[
        slider("strength", "Strength", 0.0, 100.0, 1.0, 65.0),
        slider("size", "Size", 1.0, 100.0, 1.0, 50.0),
        dropdown(
            "edge",
            "Edge",
            &["random", "left", "right", "top", "bottom", "corner"],
            "random",
        ),
        dropdown(
            "color",
            "Color",
            &["warm", "red", "magenta", "gold"],
            "warm",
        ),
        slider("burn", "Burn-out", 0.0, 100.0, 1.0, 30.0),
    ],
};

impl Effect for LightLeak {
    fn meta(&self) -> &EffectMeta {
        &LEAK_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = img.dimensions();
        let (wf, hf) = (w as f32, h as f32);
        let src = Src::new(img);
        let strength = pct(p, "strength") * 1.4;
        let size = 0.3 + pct(p, "size") * 1.5;
        let burn = pct(p, "burn");
        let tone = p.text("color");
        let spots = leak_spots(wf, hf, ctx.seed, p.text("edge"), size);
        let side = wf.min(hf);
        let seed = ctx.seed;
        render(img, |x, y| {
            let s = src.at(x as i32, y as i32);
            let c = [s[0], s[1], s[2]];
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            // A wavy light edge, like a real light leak.
            let wob = 0.75 + 0.5 * fbm(px / side * 4.0, py / side * 4.0, seed ^ 0x1EA4, 3);
            let f = leak_at(&spots, px, py, wf, hf) * strength * wob;
            if f < 0.002 {
                return c;
            }
            // The leak colour tints the picture (not just lightens it) — otherwise on
            // a light background it is white.
            let col = leak_color(f * 0.6, tone);
            let mut o = mix3(
                screen(c, col.map(|v| v * f.min(1.0) * 0.5)),
                col,
                (f * 0.8).min(0.85),
            );
            // Overexposure: the core burns out to white.
            let core = smoothstep(0.9, 1.8, f) * burn;
            o = mix3(o, [1.0, 0.98, 0.93], core);
            o
        })
    }
}

// ---------- B/w vintage ----------

pub struct BwVintage;

static BW_META: EffectMeta = EffectMeta {
    id: "bw-vintage",
    name: "Vintage B&W",
    category: Category::Film,
    description: "An old black-and-white print: selenium, sepia or gold toning, faded blacks and a vignette.",
    features: Features::NONE,
    controls: &[
        dropdown(
            "toning",
            "Toning",
            &["sepia", "selenium", "gold", "neutral"],
            "sepia",
        ),
        slider("strength", "Strength", 0.0, 100.0, 1.0, 65.0),
        slider("contrast", "Contrast", 0.0, 100.0, 1.0, 60.0),
        slider("fade", "Fade", 0.0, 100.0, 1.0, 20.0),
        slider("vignette", "Vignette", 0.0, 100.0, 1.0, 45.0),
        slider("grain", "Grain", 0.0, 100.0, 1.0, 25.0),
    ],
};

/// Toning: shadows, midtones, highlights.
pub(super) fn toning(name: &str) -> [[f32; 3]; 3] {
    match name {
        "selenium" => [c3(38, 22, 34), c3(128, 112, 120), c3(240, 236, 228)],
        "gold" => [c3(16, 22, 40), c3(120, 118, 112), c3(250, 238, 210)],
        "neutral" => [c3(10, 10, 10), c3(128, 128, 128), c3(245, 245, 242)],
        _ => [c3(42, 26, 14), c3(150, 118, 84), c3(250, 238, 214)],
    }
}

fn tone3(t: &[[f32; 3]; 3], l: f32) -> [f32; 3] {
    let l = l.clamp(0.0, 1.0);
    if l < 0.5 {
        mix3(t[0], t[1], l * 2.0)
    } else {
        mix3(t[1], t[2], (l - 0.5) * 2.0)
    }
}

impl Effect for BwVintage {
    fn meta(&self) -> &EffectMeta {
        &BW_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = img.dimensions();
        let (wf, hf) = (w as f32, h as f32);
        let src = Src::new(img);
        let tones = toning(p.text("toning"));
        let gray = toning("neutral");
        let (strength, k, fade, vig, grain) = (
            pct(p, "strength"),
            pct(p, "contrast"),
            pct(p, "fade"),
            pct(p, "vignette"),
            pct(p, "grain"),
        );
        let gsize = (wf.min(hf) / 900.0).max(ctx.px(1.0));
        let seed = ctx.seed;
        render(img, |x, y| {
            let s = src.at(x as i32, y as i32);
            let mut l = contrast(luma([s[0], s[1], s[2]]), k);
            l = fade * 0.18 + l * (1.0 - fade * 0.3);
            l *= vignette(x as f32 + 0.5, y as f32 + 0.5, wf, hf, vig * 0.85);
            l += grain_at(x, y, gsize, seed) * grain * 0.12 * (0.3 + 2.0 * l * (1.0 - l));
            mix3(tone3(&gray, l), tone3(&tones, l), strength)
        })
    }
}

// ---------- Film burn ----------

pub struct FilmBurn;

static BURN_META: EffectMeta = EffectMeta {
    id: "film-burn",
    name: "Film Burn",
    category: Category::Film,
    description: "A frame melting in the projector gate: burnt holes, an orange halo and faded colour.",
    features: Features::NONE,
    controls: &[
        slider("amount", "Burn", 0.0, 100.0, 1.0, 50.0),
        slider("size", "Size", 1.0, 100.0, 1.0, 45.0),
        slider("halo", "Halo", 0.0, 100.0, 1.0, 55.0),
        slider("fade", "Fade", 0.0, 100.0, 1.0, 30.0),
    ],
};

impl Effect for FilmBurn {
    fn meta(&self) -> &EffectMeta {
        &BURN_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = img.dimensions();
        let (wf, hf) = (w as f32, h as f32);
        let side = wf.min(hf);
        let src = Src::new(img);
        let (amount, halo, fade) = (pct(p, "amount"), pct(p, "halo"), pct(p, "fade"));
        let size = side * (0.15 + pct(p, "size") * 0.6);
        let seed = ctx.seed;
        // Hot spots: one or two near the edge, one anywhere.
        let centres: Vec<(f32, f32)> = (0..3)
            .map(|i| {
                let (a, b) = (hash2(i, 1, seed), hash2(i, 2, seed));
                match i {
                    0 => (wf * (0.1 + 0.8 * a), hf * if b < 0.5 { 0.0 } else { 1.0 }),
                    1 => (wf * if a < 0.5 { 0.0 } else { 1.0 }, hf * (0.1 + 0.8 * b)),
                    _ => (wf * (0.2 + 0.6 * a), hf * (0.2 + 0.6 * b)),
                }
            })
            .collect();
        let thresh = 1.0 - amount * 0.9;
        render(img, |x, y| {
            let s = src.at(x as i32, y as i32);
            let mut c = [s[0], s[1], s[2]];
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let near = centres
                .iter()
                .enumerate()
                .map(|(i, &(cx, cy))| {
                    let d = ((px - cx).powi(2) + (py - cy).powi(2)).sqrt();
                    (1.0 - d / size) * if i == 2 { 0.75 } else { 1.0 }
                })
                .fold(f32::MIN, f32::max);
            let n = fbm(px / side * 5.0, py / side * 5.0, seed ^ 0xB0B, 4) - 0.5;
            let b = near + n * 0.7;
            // Fading: warmer and paler.
            let m = luma(c);
            c = mix3(c, [m * 1.05 + 0.04, m * 0.95 + 0.02, m * 0.8], fade * 0.6);
            let t = b - thresh;
            if amount <= 0.0 {
                return c;
            }
            if t > 0.07 {
                // A burnt hole: the projector lamp's light.
                let k = smoothstep(0.07, 0.3, t);
                return mix3(c3(255, 200, 90), c3(255, 252, 238), k);
            }
            if t > 0.0 {
                // A glowing edge.
                return mix3(c3(120, 20, 5), c3(255, 140, 30), t / 0.07);
            }
            // A charred band and an orange halo.
            let char_k = smoothstep(-0.06, 0.0, t);
            c = mix3(c, mix3(c, c3(40, 18, 8), 0.85), char_k);
            let glow = (t / (0.25 + 0.2 * halo)).exp() * halo;
            screen(c, c3(255, 110, 20).map(|v| v * glow * 0.9))
        })
    }
}

// ---------- Toner transfer ----------

pub struct TonerTransfer;

static TONER_META: EffectMeta = EffectMeta {
    id: "toner-transfer",
    name: "Toner Transfer",
    category: Category::Film,
    description: "A photocopy pressed onto paper: hard toner, speckles and gaps where it did not transfer.",
    features: Features::NONE,
    controls: &[
        slider("threshold", "Threshold", 0.0, 100.0, 1.0, 50.0),
        slider("density", "Density", 0.0, 100.0, 1.0, 55.0),
        slider("speckle", "Speckle", 0.0, 100.0, 1.0, 35.0),
        slider("gaps", "Transfer Gaps", 0.0, 100.0, 1.0, 35.0),
        dropdown("paper", "Paper", &["cream", "white", "grey"], "cream"),
    ],
};

pub(super) fn toner_paper(name: &str) -> [f32; 3] {
    match name {
        "white" => c3(250, 250, 248),
        "grey" => c3(214, 212, 206),
        _ => c3(242, 234, 214),
    }
}

impl Effect for TonerTransfer {
    fn meta(&self) -> &EffectMeta {
        &TONER_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = img.dimensions();
        let (wu, hu) = (w as usize, h as usize);
        let side = w.min(h) as f32;
        let src = Src::new(img);
        let l = blur1(&luma_of(&src), wu, hu, side / 900.0);
        let (thr, density, speckle, gaps) = (
            pct(p, "threshold"),
            pct(p, "density"),
            pct(p, "speckle"),
            pct(p, "gaps"),
        );
        let paper = toner_paper(p.text("paper"));
        let ink = c3(22, 20, 22);
        let seed = ctx.seed;
        let dot = (side / 600.0).max(ctx.px(1.0));
        render(img, |x, y| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let v = l[y as usize * wu + x as usize];
            // The threshold trembles in bands — the roller presses unevenly.
            let streak = fbm(px / side * 1.5, py / side * 24.0, seed ^ 0x7013, 3) - 0.5;
            let edge = (thr - 0.5) * 0.6 + 0.5 + streak * 0.12;
            let mut cover = 1.0 - smoothstep(edge - 0.03, edge + 0.03, v);
            cover *= 0.75 + density * 0.25;
            // Gaps: the toner did not transfer.
            let gap = fbm(px / side * 6.0, py / side * 3.0, seed ^ 0x6A9, 4);
            cover *= 1.0 - smoothstep(0.62 - gaps * 0.2, 0.7 - gaps * 0.2, gap) * gaps;
            // Toner specks on clean paper.
            let (cx, cy) = ((px / dot) as u32, (py / dot) as u32);
            if hash2(cx, cy, seed ^ 0x5EC) < speckle * speckle * 0.03 {
                cover = cover.max(0.85);
            }
            let fibre = (gauss(x, y, seed ^ 0xF1B) * 0.02).clamp(-0.03, 0.03);
            let base = paper.map(|c| c + fibre);
            mix3(base, ink, cover.clamp(0.0, 1.0))
        })
    }
}

// ---------- Cyanotype ----------

pub struct Cyanotype;

static CYANO_META: EffectMeta = EffectMeta {
    id: "cyanotype",
    name: "Cyanotype",
    category: Category::Film,
    description: "A sun print in Prussian blue with brushed emulsion edges and soft detail.",
    features: Features::NONE,
    controls: &[
        slider("depth", "Blue Depth", 0.0, 100.0, 1.0, 65.0),
        slider("smudge", "Smudge", 0.0, 100.0, 1.0, 20.0),
        slider("edge", "Brushed Edge", 0.0, 100.0, 1.0, 45.0),
        toggle("negative", "Negative", false),
    ],
};

impl Effect for Cyanotype {
    fn meta(&self) -> &EffectMeta {
        &CYANO_META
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
        let l = blur1(&luma_of(&src), wu, hu, pct(p, "smudge") * side / 150.0);
        let depth = pct(p, "depth");
        let edge = pct(p, "edge");
        let neg = p.flag("negative");
        let deep = mix3(c3(40, 80, 140), c3(4, 26, 78), depth);
        let mid = c3(36, 98, 160);
        let paper = c3(236, 238, 230);
        let seed = ctx.seed;
        render(img, |x, y| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let mut v = l[y as usize * wu + x as usize];
            if neg {
                v = 1.0 - v;
            }
            v = contrast(v, 0.62);
            let c = if v < 0.55 {
                mix3(deep, mid, v / 0.55)
            } else {
                mix3(mid, paper, smoothstep(0.55, 1.0, v))
            };
            // Brushed emulsion: a ragged edge and horizontal strokes.
            let m = edge * 0.12 * side;
            let d = px.min(wf - px).min(py.min(hf - py));
            let brush = fbm(px / side * 2.0, py / side * 30.0, seed ^ 0xB1, 3) - 0.5;
            let tear = fbm(px / side * 9.0, py / side * 9.0, seed ^ 0xB2, 4) - 0.5;
            let inside = smoothstep(0.0, m * 0.35 + 1.0, d - m * 0.6 + (brush + tear) * m * 1.2);
            let streak = 1.0 + brush * 0.12 * edge;
            mix3(paper, c.map(|k| (k * streak).min(1.0)), inside)
        })
    }
}

// ---------- Thermal camera ----------

pub struct Thermal;

static THERMAL_META: EffectMeta = EffectMeta {
    id: "thermal",
    name: "Thermal Camera",
    category: Category::Film,
    description: "A heat camera view: brightness becomes temperature in iron, rainbow or white-hot colours.",
    features: Features {
        palette: true,
        depth: false,
        dpi: false,
        lum: false,
    },
    controls: &[
        dropdown(
            "heat",
            "Heat Palette",
            &["ironbow", "rainbow", "white-hot", "black-hot", "palette"],
            "ironbow",
        ),
        slider("contrast", "Contrast", 0.0, 100.0, 1.0, 55.0),
        slider("softness", "Softness", 0.0, 100.0, 1.0, 30.0),
        slider("noise", "Noise", 0.0, 100.0, 1.0, 20.0),
        toggle("crosshair", "Crosshair", true),
    ],
};

pub(super) fn heat_ramp(name: &str, pal: &gc_palette::Palette) -> Vec<[f32; 3]> {
    match name {
        "rainbow" => vec![
            c3(10, 0, 40),
            c3(30, 30, 200),
            c3(0, 190, 220),
            c3(40, 220, 60),
            c3(250, 230, 30),
            c3(250, 90, 20),
            c3(255, 255, 255),
        ],
        "white-hot" => vec![c3(8, 8, 8), c3(255, 255, 255)],
        "black-hot" => vec![c3(255, 255, 255), c3(8, 8, 8)],
        "palette" => ramp_colors(pal),
        _ => vec![
            c3(0, 0, 12),
            c3(40, 0, 100),
            c3(140, 10, 140),
            c3(220, 50, 60),
            c3(250, 140, 0),
            c3(255, 220, 60),
            c3(255, 255, 230),
        ],
    }
}

impl Effect for Thermal {
    fn meta(&self) -> &EffectMeta {
        &THERMAL_META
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
        let l = blur1(
            &luma_of(&src),
            wu,
            hu,
            0.5 + pct(p, "softness") * side / 60.0,
        );
        // Auto range by the 2nd and 98th percentiles — like a real camera.
        let mut sorted: Vec<f32> = l.iter().step_by(7).copied().collect();
        sorted.sort_by(f32::total_cmp);
        let lo = sorted[sorted.len() / 50];
        let hi = sorted[sorted.len() * 49 / 50].max(lo + 1e-3);
        let cols = heat_ramp(p.text("heat"), ctx.palette);
        let k = pct(p, "contrast");
        let noise = pct(p, "noise");
        let cross = p.flag("crosshair");
        let seed = ctx.seed;
        let (cx, cy) = (wf * 0.5, hf * 0.5);
        let arm = side * 0.05;
        let thick = (side / 400.0).max(ctx.px(1.0));
        render(img, |x, y| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let mut t = (l[y as usize * wu + x as usize] - lo) / (hi - lo);
            t = contrast(t, k);
            // Sensor noise: per pixel and column bands.
            t +=
                gauss(x, y, seed) * noise * 0.05 + (hash2(x, 0, seed ^ 0xC01) - 0.5) * noise * 0.03;
            let mut c = ramp(&cols, t);
            if cross {
                let (dx, dy) = ((px - cx).abs(), (py - cy).abs());
                let line = (dx < thick && dy > arm * 0.3 && dy < arm)
                    || (dy < thick && dx > arm * 0.3 && dx < arm);
                if line {
                    c = [1.0; 3];
                }
            }
            c
        })
    }
}

// ---------- Gradient map ----------

pub struct GradientMap;

static GMAP_META: EffectMeta = EffectMeta {
    id: "gradient-map",
    name: "Gradient Map",
    category: Category::Film,
    description: "Repaints the picture by brightness with the colours of the palette, darkest to lightest.",
    features: Features {
        palette: true,
        depth: false,
        dpi: false,
        lum: true,
    },
    controls: &[
        slider("contrast", "Contrast", 0.0, 100.0, 1.0, 50.0),
        slider("shift", "Shift", -100.0, 100.0, 1.0, 0.0),
        toggle("reverse", "Reverse", false),
        slider("mix", "Mix", 0.0, 100.0, 1.0, 100.0),
    ],
};

impl Effect for GradientMap {
    fn meta(&self) -> &EffectMeta {
        &GMAP_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let cols = ramp_colors(ctx.palette);
        let k = pct(p, "contrast");
        let shift = pct(p, "shift") * 0.5;
        let rev = p.flag("reverse");
        let mix = pct(p, "mix");
        let src = Src::new(img);
        render(img, |x, y| {
            let s = src.at(x as i32, y as i32);
            let c = [s[0], s[1], s[2]];
            let mut t = contrast(luma(c), k) + shift;
            if rev {
                t = 1.0 - t;
            }
            mix3(c, ramp(&cols, t), mix)
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::{EffectCtx, registry};
    use gc_core::Image;
    use gc_core::params::defaults;

    fn photo(w: u32, h: u32) -> Image {
        Image::from_fn(w, h, |x, y| {
            let fx = x as f32 / w as f32;
            let fy = y as f32 / h as f32;
            image::Rgba([(255.0 * fx) as u8, (200.0 * fy) as u8, 90, 255])
        })
    }

    #[test]
    fn film_effects_change_the_picture_and_keep_alpha() {
        let img = photo(96, 64);
        let pal = gc_palette::find_builtin("Green Phosphor").unwrap().clone();
        let ctx = EffectCtx {
            palette: &pal,
            seed: 3,
            phase: 0.0,
            accel: None,
            scale: 1.0,
            objects: None,
            probe: None,
        };
        for id in [
            "film-35mm",
            "film-grain",
            "light-leak",
            "bw-vintage",
            "film-burn",
            "toner-transfer",
            "cyanotype",
            "thermal",
            "gradient-map",
        ] {
            let e = registry::get(id).unwrap_or_else(|| panic!("{id} registered"));
            let out = e.apply(&img, &ctx, &defaults(e.meta().controls));
            assert_eq!(out.dimensions(), img.dimensions(), "{id}");
            assert_ne!(out.as_raw(), img.as_raw(), "{id} changes the picture");
            assert!(out.pixels().all(|p| p[3] == 255), "{id} keeps alpha");
            // Determinism.
            let again = e.apply(&img, &ctx, &defaults(e.meta().controls));
            assert_eq!(out.as_raw(), again.as_raw(), "{id} is deterministic");
        }
    }

    #[test]
    fn tiny_images_pass_through() {
        let img = photo(1, 1);
        let pal = gc_palette::find_builtin("Green Phosphor").unwrap().clone();
        let ctx = EffectCtx {
            palette: &pal,
            seed: 3,
            phase: 0.0,
            accel: None,
            scale: 1.0,
            objects: None,
            probe: None,
        };
        for e in registry::all()
            .iter()
            .filter(|e| e.meta().category == crate::Category::Film)
        {
            let out = e.apply(&img, &ctx, &defaults(e.meta().controls));
            assert_eq!(out.dimensions(), (1, 1));
        }
    }
}
