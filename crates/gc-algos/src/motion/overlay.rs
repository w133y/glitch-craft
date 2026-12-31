//! Moving overlays: digital rain, dust in the light, film, VHS, glitch bursts.
use super::{
    Src, TAU, brightest, frame_seed, luma, mix3, ramp, ramp_colors, render, rgb, rnd, smoothstep,
};
use crate::effect::{Category, Effect, EffectCtx, EffectMeta, Features};
use crate::text::{Bitmap, builtin_mono, glyph_cell};
use gc_core::params::{dropdown, slider};
use gc_core::{Image, ParamMap};
use rayon::prelude::*;

const PALETTE_ONLY: Features = Features {
    palette: true,
    depth: false,
    dpi: false,
    lum: false,
};

// ---------- Digital rain ----------

pub struct DigitalRain;

static RAIN_META: EffectMeta = EffectMeta {
    id: "digital-rain",
    name: "Digital Rain",
    category: Category::Motion,
    description: "Columns of falling characters; the picture shows through their brightness.",
    features: PALETTE_ONLY,
    controls: &[
        slider("columns", "Columns", 16.0, 320.0, 1.0, 64.0),
        slider("speed", "Speed", -5.0, 8.0, 1.0, 2.0),
        slider("density", "Density", 0.0, 100.0, 1.0, 60.0).within(0.0, 2000.0),
        slider("trail", "Trail Length", 5.0, 100.0, 1.0, 40.0),
        slider("image", "Image Influence", 0.0, 100.0, 1.0, 85.0),
        slider("fill", "Picture Fill", 0.0, 100.0, 1.0, 0.0),
        slider("contrast", "Contrast", 50.0, 300.0, 1.0, 100.0),
        slider("background", "Background Image", 0.0, 100.0, 1.0, 12.0),
        dropdown(
            "glyphs",
            "Characters",
            &["latin", "digits", "binary", "symbols", "blocks"],
            "latin",
        ),
    ],
};

fn rain_chars(set: &str) -> &'static str {
    match set {
        "digits" => "0123456789",
        "binary" => "01",
        "symbols" => "@#$%&*+=<>?/|~^:;!{}[]",
        "blocks" => "▖▗▘▙▚▛▜▝▞▟▀▄█▌▐░▒▓",
        _ => "ABCDEFGHJKLMNPQRSTUVWXYZ0123456789",
    }
}

impl Effect for DigitalRain {
    fn meta(&self) -> &EffectMeta {
        &RAIN_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let (w, h) = img.dimensions();
        if w < 4 || h < 4 {
            return img.clone();
        }
        let cols = (p.num("columns").round() as u32).clamp(4, w.max(4));
        let cw = w as f32 / cols as f32;
        let chh = cw * 1.55;
        let rows = (h as f32 / chh).ceil() as u32;
        let (gw, gh) = (cw.round().max(3.0) as u32, chh.round().max(5.0) as u32);
        let font = builtin_mono();
        let chars: Vec<char> = rain_chars(p.text("glyphs")).chars().collect();
        let glyphs: Vec<Bitmap> = chars.iter().map(|&c| glyph_cell(font, c, gw, gh)).collect();
        let src = Src::new(img);
        // The average brightness of the cells.
        let cell_l: Vec<f32> = (0..cols * rows)
            .into_par_iter()
            .map(|i| {
                let (c, r) = (i % cols, i / cols);
                let (x0, y0) = (c as f32 * cw, r as f32 * chh);
                let mut s = 0.0;
                for k in 0..4 {
                    let (fx, fy) = ((k % 2) as f32 * 0.5 + 0.25, (k / 2) as f32 * 0.5 + 0.25);
                    s += luma(rgb(src.sample(x0 + fx * cw, y0 + fy * chh)));
                }
                s / 4.0
            })
            .collect();
        let speed = crate::motion::speed_of(p);
        let density = (p.num("density") / 100.0) as f32;
        let trail = (rows as f32 * (p.num("trail") / 100.0) as f32 * 0.7).max(2.0);
        let infl = (p.num("image") / 100.0) as f32;
        let fill = (p.num("fill") / 100.0) as f32;
        let contrast = (p.num("contrast") / 100.0) as f32;
        let bg = (p.num("background") / 100.0) as f32;
        let len = rows as f32 + trail;
        let seed = ctx.seed;
        let phase = ctx.phase;
        // The drops of each column: (offset, speed multiplier).
        let drops: Vec<Vec<(f32, f32)>> = (0..cols)
            .map(|c| {
                let n = 1 + (density * 2.99) as u32;
                (0..n)
                    .filter(|&d| d == 0 && rnd(c, 99, seed) < 0.35 + 0.65 * density || d > 0)
                    .map(|d| {
                        let off = rnd(c, d * 2, seed) * len;
                        let mult = 1.0 + (rnd(c, d * 2 + 1, seed) > 0.6) as u32 as f32;
                        (off, mult)
                    })
                    .collect()
            })
            .collect();
        let pal = ramp_colors(ctx.palette);
        let head = brightest(ctx.palette);
        let changes = (12.0 * speed) as u32;
        render(img, |x, y| {
            let c = ((x as f32 / cw) as u32).min(cols - 1);
            let r = ((y as f32 / chh) as u32).min(rows - 1);
            let lum = ((cell_l[(r * cols + c) as usize] - 0.5) * contrast + 0.5).clamp(0.0, 1.0);
            let mut t: f32 = 0.0;
            let mut is_head = false;
            for &(off, mult) in &drops[c as usize] {
                let hy = (off + phase * speed * mult * len).rem_euclid(len);
                let d = hy - r as f32;
                if (0.0..trail).contains(&d) {
                    t = t.max((1.0 - d / trail).powf(1.6));
                    is_head |= d < 1.0;
                }
            }
            let base = infl * lum.powf(1.2) * 0.55;
            let lit = t * (1.0 - infl + infl * (0.3 + 0.7 * lum));
            // Fill: symbols everywhere, brightness from the photo, and the rain lights up the columns.
            let filled = lum * (0.3 + 0.95 * t);
            let i = base.max(lit) * (1.0 - fill) + filled * fill;
            let flick = rnd(c, r, seed ^ 0xF1);
            let rate = if is_head {
                changes * 2
            } else if flick < 0.15 {
                changes
            } else {
                changes / 4
            }
            .max(1);
            let step = ((phase * rate as f32 + flick * rate as f32) as u32) % rate;
            let g = &glyphs
                [(rnd(c * 131 + step, r, seed) * glyphs.len() as f32) as usize % glyphs.len()];
            let (u, v) = (
                (x as f32 - c as f32 * cw) * gw as f32 / cw,
                (y as f32 - r as f32 * chh) * gh as f32 / chh,
            );
            let cov = g.sample(u + 0.5, v + 0.5);
            let under = rgb(src.at(x as i32, y as i32));
            let back = [under[0] * bg, under[1] * bg, under[2] * bg];
            let mut col = ramp(&pal, 0.2 + 0.8 * i.min(1.0));
            if is_head {
                col = mix3(col, mix3(head, [1.0; 3], 0.6), 0.75);
            }
            let k = cov * smoothstep(0.0, 0.2, i) * if is_head { 1.3 } else { 1.0 };
            [
                back[0] + col[0] * k,
                back[1] + col[1] * k,
                back[2] + col[2] * k,
            ]
        })
    }
}

// ---------- Dust in the light ----------

pub struct FloatingDust;

static DUST_META: EffectMeta = EffectMeta {
    id: "floating-dust",
    name: "Floating Dust",
    category: Category::Motion,
    description: "Soft glowing specks drift through the frame with depth and twinkle (bokeh).",
    features: PALETTE_ONLY,
    controls: &[
        slider("amount", "Amount", 10.0, 800.0, 1.0, 180.0).within(0.0, 20000.0),
        slider("size", "Size", 1.0, 100.0, 1.0, 40.0),
        slider("softness", "Softness", 0.0, 100.0, 1.0, 60.0),
        slider("speed", "Speed", -5.0, 6.0, 1.0, 1.0),
        dropdown(
            "direction",
            "Direction",
            &["up", "down", "left", "right", "float"],
            "up",
        ),
        slider("twinkle", "Twinkle", 0.0, 100.0, 1.0, 50.0),
        slider("depth", "Depth", 0.0, 100.0, 1.0, 60.0),
        slider("brightness", "Brightness", 0.0, 200.0, 1.0, 100.0),
    ],
};

/// A particle: centre, radius, brightness.
struct Speck {
    x: f32,
    y: f32,
    r: f32,
    b: f32,
}

impl Effect for FloatingDust {
    fn meta(&self) -> &EffectMeta {
        &DUST_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let (w, h) = img.dimensions();
        if w < 2 || h < 2 {
            return img.clone();
        }
        let (wf, hf) = (w as f32, h as f32);
        let side = wf.min(hf);
        let n = p.num("amount").round().max(0.0) as u32;
        let base_r = side * (0.002 + (p.num("size") / 100.0) as f32 * 0.03);
        let soft = 0.12 + 0.88 * (p.num("softness") / 100.0) as f32;
        let speed = crate::motion::speed_of(p);
        let tw = (p.num("twinkle") / 100.0) as f32;
        let depth = (p.num("depth") / 100.0) as f32;
        let bright = (p.num("brightness") / 100.0) as f32;
        let dir = p.text("direction");
        let (seed, phase) = (ctx.seed, ctx.phase);
        let specks: Vec<Speck> = (0..n)
            .filter_map(|i| {
                let om = ctx.object(i, wf, hf)?;
                let phase = ctx.object_phase(i, phase);
                let z = rnd(i, 1, seed);
                let near = 1.0 - depth * 0.85 * z;
                let r = base_r * (0.35 + 0.65 * near) * (0.6 + 0.8 * rnd(i, 2, seed));
                let (x0, y0) = (rnd(i, 3, seed) * wf, rnd(i, 4, seed) * hf);
                let k = speed * (1.0 + (near > 0.7) as u32 as f32);
                let wob_c = 1.0 + (rnd(i, 5, seed) * 2.0).floor();
                let wob = (TAU * (phase * wob_c + rnd(i, 6, seed))).sin() * side * 0.02 * near;
                let (span_x, span_y) = (wf + 4.0 * r, hf + 4.0 * r);
                let wrap = |v: f32, s: f32| v.rem_euclid(s) - 2.0 * r;
                let (x, y) = match dir {
                    "down" => (x0 + wob, wrap(y0 + phase * k * span_y, span_y)),
                    "left" => (wrap(x0 - phase * k * span_x, span_x), y0 + wob),
                    "right" => (wrap(x0 + phase * k * span_x, span_x), y0 + wob),
                    "float" => {
                        let a = TAU * (phase * wob_c + rnd(i, 7, seed));
                        let amp = side * 0.04 * near;
                        (x0 + a.cos() * amp, y0 + a.sin() * amp)
                    }
                    _ => (x0 + wob, wrap(y0 - phase * k * span_y, span_y)),
                };
                let q = 1.0 + (rnd(i, 8, seed) * 3.0).floor();
                let twinkle = 1.0 - tw * (0.5 + 0.5 * (TAU * (phase * q + rnd(i, 9, seed))).sin());
                let (x, y) = om.at((x, y));
                let r = (r * om.scale).max(0.6);
                ctx.mark(i, x, y, r);
                Some(Speck {
                    x,
                    y,
                    r,
                    b: bright * (0.35 + 0.65 * near) * twinkle,
                })
            })
            .collect();
        let tint = brightest(ctx.palette);
        let src = Src::new(img);
        // 64 px bins: each knows the particles touching it.
        let bin = 64.0f32;
        let (bw, bh) = ((wf / bin).ceil() as usize, (hf / bin).ceil() as usize);
        let mut bins: Vec<Vec<u32>> = vec![Vec::new(); bw * bh];
        for (i, s) in specks.iter().enumerate() {
            let x0 = ((s.x - s.r) / bin).floor().max(0.0) as usize;
            let x1 = ((s.x + s.r) / bin).floor().min(bw as f32 - 1.0);
            let y0 = ((s.y - s.r) / bin).floor().max(0.0) as usize;
            let y1 = ((s.y + s.r) / bin).floor().min(bh as f32 - 1.0);
            if x1 < 0.0 || y1 < 0.0 {
                continue;
            }
            for by in y0..=y1 as usize {
                for bx in x0..=x1 as usize {
                    bins[by * bw + bx].push(i as u32);
                }
            }
        }
        render(img, |x, y| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let mut acc = 0.0;
            let b = (y as usize / 64).min(bh - 1) * bw + (x as usize / 64).min(bw - 1);
            for s in bins[b].iter().map(|&i| &specks[i as usize]) {
                let (dx, dy) = (px - s.x, py - s.y);
                if dx.abs() > s.r || dy.abs() > s.r {
                    continue;
                }
                let d = (dx * dx + dy * dy).sqrt() / s.r;
                if d >= 1.0 {
                    continue;
                }
                // A bokeh disc: a soft edge and a lighter rim on large particles.
                let disk = smoothstep(1.0, 1.0 - soft, d);
                let rim = smoothstep(0.55, 0.92, d) * (1.0 - smoothstep(0.92, 1.0, d)) * 0.35;
                acc += s.b * (disk * 0.75 + rim * (s.r / (base_r + 1.0)).min(1.0));
            }
            let c = rgb(src.at(x as i32, y as i32));
            let a = acc.min(1.5);
            [
                1.0 - (1.0 - c[0]) * (1.0 - (tint[0] * a).min(1.0)),
                1.0 - (1.0 - c[1]) * (1.0 - (tint[1] * a).min(1.0)),
                1.0 - (1.0 - c[2]) * (1.0 - (tint[2] * a).min(1.0)),
            ]
        })
    }
}

// ---------- Film ----------

pub struct FilmProjector;

static FILM_META: EffectMeta = EffectMeta {
    id: "film-projector",
    name: "Film Projector",
    category: Category::Motion,
    description: "Living film: grain, flicker, gate weave, dust, scratches and a drifting light leak.",
    features: Features::NONE,
    controls: &[
        slider("grain", "Grain", 0.0, 100.0, 1.0, 35.0),
        slider("flicker", "Flicker", 0.0, 100.0, 1.0, 30.0),
        slider("weave", "Gate Weave", 0.0, 100.0, 1.0, 30.0),
        slider("dust", "Dust", 0.0, 100.0, 1.0, 35.0).within(0.0, 2000.0),
        slider("scratches", "Scratches", 0.0, 100.0, 1.0, 25.0),
        slider("leak", "Light Leak", 0.0, 100.0, 1.0, 35.0),
        slider("fade", "Fade", 0.0, 100.0, 1.0, 25.0),
        slider("vignette", "Vignette", 0.0, 100.0, 1.0, 40.0),
    ],
};

impl Effect for FilmProjector {
    fn meta(&self) -> &EffectMeta {
        &FILM_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let (w, h) = img.dimensions();
        if w < 2 || h < 2 {
            return img.clone();
        }
        let (wf, hf) = (w as f32, h as f32);
        let side = wf.min(hf);
        let v = |k: &str| (p.num(k) / 100.0) as f32;
        let (grain, flicker, weave, dust) = (v("grain"), v("flicker"), v("weave"), v("dust"));
        let (scratch, leak, fade, vig) = (v("scratches"), v("leak"), v("fade"), v("vignette"));
        let phase = ctx.phase;
        let fs = frame_seed(ctx.seed, phase);
        let (dx, dy) = (
            (rnd(0, 1, fs) - 0.5) * weave * side * 0.008,
            (rnd(0, 2, fs) - 0.5) * weave * side * 0.012,
        );
        let gain = 1.0 + (rnd(0, 3, fs) - 0.5) * flicker * 0.3;
        // Light leak: a spot slowly circling near the top right corner.
        let a = TAU * phase;
        let (lx, ly) = (wf * (0.88 + 0.12 * a.cos()), hf * (0.18 + 0.22 * a.sin()));
        let lr = side * 0.65;
        let li = leak * (0.65 + 0.35 * (TAU * phase * 2.0).sin());
        // Dust: this frame's specks.
        let nd = (dust * 70.0) as u32;
        let specks: Vec<(f32, f32, f32, f32)> = (0..nd)
            .map(|i| {
                let r = side * (0.0015 + 0.004 * rnd(i, 13, fs).powi(3));
                let tone = if rnd(i, 14, fs) < 0.7 { -0.8 } else { 0.9 };
                (rnd(i, 11, fs) * wf, rnd(i, 12, fs) * hf, r, tone)
            })
            .collect();
        // Scratches last several frames (6 groups per cycle).
        let group = (phase * 6.0) as u32;
        let ns = (scratch * 4.0).round() as u32;
        let scratches: Vec<(f32, f32)> = (0..ns)
            .map(|i| {
                let gs = ctx.seed ^ ((group as u64 + 1) * 7777);
                let x = rnd(i, 21, gs) * wf + (rnd(i, 22, fs) - 0.5) * 2.0;
                (x, 0.15 + 0.3 * rnd(i, 23, gs))
            })
            .collect();
        let src = Src::new(img);
        render(img, |x, y| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let mut c = rgb(src.sample(px + dx, py + dy));
            for ch in &mut c {
                *ch *= gain;
            }
            // Fading: lifted shadows, a warm tone.
            c = [
                c[0] * (1.0 - fade * 0.12) + fade * 0.07,
                c[1] * (1.0 - fade * 0.15) + fade * 0.05,
                c[2] * (1.0 - fade * 0.22) + fade * 0.03,
            ];
            let l = luma(c);
            let g = (rnd(x, y, fs) + rnd(x + 7919, y, fs) - 1.0) * grain * 0.22;
            let gw = 0.4 + 0.6 * (1.0 - (2.0 * l - 1.0).abs());
            for ch in &mut c {
                *ch += g * gw;
            }
            let ld = ((px - lx).powi(2) + (py - ly).powi(2)).sqrt() / lr;
            let lk = li * (1.0 - smoothstep(0.0, 1.0, ld));
            let warm = mix3(
                [1.0, 0.42, 0.12],
                [1.0, 0.2, 0.45],
                0.5 + 0.5 * (a * 2.0).cos(),
            );
            for i in 0..3 {
                c[i] = 1.0 - (1.0 - c[i]) * (1.0 - warm[i] * lk);
            }
            for &(sx, sy, r, tone) in &specks {
                let d = ((px - sx).powi(2) + (py - sy).powi(2)).sqrt();
                if d < r {
                    let k = 1.0 - smoothstep(r * 0.5, r, d);
                    for ch in &mut c {
                        *ch = if tone < 0.0 {
                            *ch * (1.0 + tone * k)
                        } else {
                            *ch + (1.0 - *ch) * tone * k
                        };
                    }
                }
            }
            for &(sx, op) in &scratches {
                let d = (px - sx).abs();
                if d < 1.5 {
                    let k = op * (1.0 - d / 1.5);
                    for ch in &mut c {
                        *ch += (1.0 - *ch) * k;
                    }
                }
            }
            let (u, vv) = (px / wf - 0.5, py / hf - 0.5);
            let r = (u * u + vv * vv).sqrt() * 1.6;
            let vk = 1.0 - vig * 0.65 * smoothstep(0.45, 1.15, r);
            [c[0] * vk, c[1] * vk, c[2] * vk]
        })
    }
}

// ---------- VHS tracking ----------

pub struct VhsTracking;

static VHS_META: EffectMeta = EffectMeta {
    id: "vhs-tracking",
    name: "VHS Tracking",
    category: Category::Motion,
    description: "Tape playback: a rolling tracking band, line jitter, colour bleed and head noise.",
    features: Features::NONE,
    controls: &[
        slider("tracking", "Tracking", 0.0, 100.0, 1.0, 45.0),
        slider("jitter", "Line Jitter", 0.0, 100.0, 1.0, 30.0),
        slider("bleed", "Colour Bleed", 0.0, 100.0, 1.0, 50.0),
        slider("noise", "Noise", 0.0, 100.0, 1.0, 30.0),
        slider("scanlines", "Scanlines", 0.0, 100.0, 1.0, 30.0),
        slider("speed", "Roll Speed", -5.0, 4.0, 1.0, 1.0),
    ],
};

impl Effect for VhsTracking {
    fn meta(&self) -> &EffectMeta {
        &VHS_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let (w, h) = img.dimensions();
        if w < 2 || h < 2 {
            return img.clone();
        }
        let (wf, hf) = (w as f32, h as f32);
        let v = |k: &str| (p.num(k) / 100.0) as f32;
        let (track, jit, bleed, noise, scan) = (
            v("tracking"),
            v("jitter"),
            v("bleed"),
            v("noise"),
            v("scanlines"),
        );
        let speed = crate::motion::speed_of(p);
        let phase = ctx.phase;
        let fs = frame_seed(ctx.seed, phase);
        let band_y = ((phase * speed + 0.3).rem_euclid(1.0) * 1.3 - 0.15) * hf;
        let band_h = hf * 0.09;
        let line = (hf / 360.0).max(2.0);
        // Each row's offset: jitter + the tracking band + head-switching noise at the bottom.
        let shift: Vec<f32> = (0..h)
            .map(|y| {
                let yf = y as f32;
                let mut s = (rnd(y, 1, fs) - 0.5) * jit * wf * 0.006;
                let bd = (yf - band_y).abs() / band_h;
                if bd < 1.0 {
                    let k = 1.0 - bd * bd;
                    s += (rnd(y / 3, 2, fs) - 0.3) * track * wf * 0.06 * k;
                }
                if yf > hf * 0.965 {
                    s += track * wf * 0.03 * (1.0 + rnd(y, 3, fs));
                }
                s
            })
            .collect();
        let src = Src::new(img);
        let spread = bleed * wf * 0.006 + 1.0;
        render(img, |x, y| {
            let yf = y as f32 + 0.5;
            let sx = x as f32 + 0.5 - shift[y as usize];
            let c = rgb(src.sample(sx, yf));
            let yv = luma(c);
            // Colour (I, Q) blurred horizontally and shifted to the right.
            let (mut ci, mut cq) = (0.0, 0.0);
            for k in 0..5 {
                let o = rgb(src.sample(sx - spread * (k as f32 * 0.5 + 0.5), yf));
                ci += 0.596 * o[0] - 0.274 * o[1] - 0.322 * o[2];
                cq += 0.211 * o[0] - 0.523 * o[1] + 0.312 * o[2];
            }
            let (ci, cq) = (ci / 5.0 * 1.15, cq / 5.0 * 1.15);
            let mut o = [
                yv + 0.956 * ci + 0.621 * cq,
                yv - 0.272 * ci - 0.647 * cq,
                yv - 1.106 * ci + 1.703 * cq,
            ];
            let bd = (yf - band_y).abs() / band_h;
            let n = (rnd(x, y, fs) - 0.5) * noise * 0.18;
            let streak = if bd < 1.0 && rnd(x / 4, y, fs ^ 5) > 1.0 - noise * 0.08 {
                0.7
            } else {
                0.0
            };
            let sl = if (yf / line) as u32 % 2 == 1 {
                1.0 - scan * 0.28
            } else {
                1.0
            };
            for ch in &mut o {
                *ch = (*ch + n + streak) * sl;
            }
            o
        })
    }
}

// ---------- Glitch bursts ----------

pub struct GlitchBursts;

static BURST_META: EffectMeta = EffectMeta {
    id: "glitch-bursts",
    name: "Glitch Bursts",
    category: Category::Motion,
    description: "Clean picture with sudden bursts of slice shifts, RGB split and broken blocks.",
    features: Features::NONE,
    controls: &[
        slider("frequency", "Frequency", 0.0, 100.0, 1.0, 35.0),
        slider("intensity", "Intensity", 0.0, 100.0, 1.0, 60.0),
        slider("slices", "Slices", 2.0, 60.0, 1.0, 18.0),
        slider("split", "RGB Split", 0.0, 100.0, 1.0, 50.0),
    ],
};

impl Effect for GlitchBursts {
    fn meta(&self) -> &EffectMeta {
        &BURST_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let (w, h) = img.dimensions();
        if w < 2 || h < 2 {
            return img.clone();
        }
        let wf = w as f32;
        let fs = frame_seed(ctx.seed, ctx.phase);
        let freq = (p.num("frequency") / 100.0) as f32;
        // Frame 0 is always clean: the layer's static look without animation.
        if ctx.phase == 0.0 || rnd(0, 0, fs) >= freq {
            return img.clone();
        }
        let s = (p.num("intensity") / 100.0) as f32 * (0.4 + 0.6 * rnd(0, 1, fs));
        let n = (p.num("slices").round() as u32).max(2);
        let split = (p.num("split") / 100.0) as f32 * s * wf * 0.02;
        // Band bounds and their offsets.
        let mut cuts: Vec<f32> = (0..n - 1).map(|i| rnd(i, 2, fs)).collect();
        cuts.sort_by(f32::total_cmp);
        let shifts: Vec<f32> = (0..n)
            .map(|i| {
                if rnd(i, 3, fs) < 0.45 {
                    0.0
                } else {
                    (rnd(i, 4, fs) - 0.5) * s * wf * 0.25
                }
            })
            .collect();
        let block = (wf / 40.0).max(4.0);
        let src = Src::new(img);
        let hf = h as f32;
        render(img, |x, y| {
            let fy = y as f32 / hf;
            let band = cuts.partition_point(|&c| c < fy);
            let mut sx = x as f32 + 0.5 - shifts[band];
            let mut sy = y as f32 + 0.5;
            let (bx, by) = ((x as f32 / block) as u32, (y as f32 / block) as u32);
            if rnd(bx, by, fs ^ 0xB10C) < s * 0.04 {
                sx += (rnd(bx, by, fs ^ 1) - 0.5) * block * 8.0;
                sy += (rnd(bx, by, fs ^ 2) - 0.5) * block * 2.0;
            }
            let r = src.sample(sx + split, sy)[0];
            let g = src.sample(sx, sy)[1];
            let b = src.sample(sx - split, sy)[2];
            [r, g, b]
        })
    }
}
