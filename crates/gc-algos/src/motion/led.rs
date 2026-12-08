//! Світлодіодний екран: густа сітка світних крапок (кіл, сердець, ромбів…), кожна світиться
//! кольором фото під нею; ореол світла, ледь видимі згаслі крапки й смуги розгортки.
use super::{Src, TAU, luma, mix3, ramp, ramp_colors, render, rgb, rnd, smoothstep};
use crate::effect::{Category, Effect, EffectCtx, EffectMeta, Features};
use gc_core::params::{dropdown, slider};
use gc_core::{Image, ParamMap};
use rayon::prelude::*;

pub struct LedScreen;

static LED_META: EffectMeta = EffectMeta {
    id: "led-screen",
    name: "LED Screen",
    category: Category::Motion,
    description: "A dense grid of glowing dots lit by the photo, with bloom, dim unlit dots and rolling scan bands.",
    features: Features {
        palette: true,
        depth: false,
        dpi: false,
        lum: false,
    },
    controls: &[
        slider("columns", "Columns", 24.0, 480.0, 1.0, 150.0),
        dropdown(
            "shape",
            "Shape",
            &["circle", "rounded", "square", "heart", "diamond", "plus"],
            "circle",
        ),
        slider("dot", "Dot Size", 30.0, 100.0, 1.0, 82.0),
        slider(
            "sizeByBrightness",
            "Size by Brightness",
            0.0,
            100.0,
            1.0,
            25.0,
        ),
        dropdown("color", "Color", &["image", "palette"], "image"),
        slider("contrast", "Contrast", 50.0, 300.0, 1.0, 120.0),
        slider("brightness", "Brightness", 0.0, 200.0, 1.0, 110.0),
        slider("floor", "Unlit Dots", 0.0, 60.0, 1.0, 10.0),
        slider("bloom", "Bloom", 0.0, 200.0, 1.0, 80.0),
        slider("bloomSize", "Bloom Size", 0.0, 100.0, 1.0, 35.0),
        slider("scan", "Scan Bands", 0.0, 100.0, 1.0, 30.0),
        slider("bands", "Band Count", 1.0, 12.0, 1.0, 3.0),
        slider("speed", "Speed", 1.0, 6.0, 1.0, 1.0),
        slider("flicker", "Flicker", 0.0, 100.0, 1.0, 10.0),
    ],
};

/// Відстань до одиничної фігури (вписаної в квадрат [-1, 1]²; y — вгору).
fn shape_sd(shape: &str, x: f32, y: f32) -> f32 {
    let (ax, ay) = (x.abs(), y.abs());
    let bx = |hx: f32, hy: f32| {
        let (qx, qy) = (ax - hx, ay - hy);
        (qx.max(0.0).hypot(qy.max(0.0))) + qx.max(qy).min(0.0)
    };
    match shape {
        "square" => bx(1.0, 1.0),
        "rounded" => bx(0.55, 0.55) - 0.45,
        "diamond" => (ax + ay - 1.0) * std::f32::consts::FRAC_1_SQRT_2,
        "plus" => bx(1.0, 0.34).min(bx(0.34, 1.0)),
        "heart" => {
            // Серце: кінчик унизу, дві півкулі вгорі.
            let s = 0.58;
            let (px, py) = (ax * s, (y + 0.9) * s);
            let d = if px + py > 1.0 {
                (px - 0.25).hypot(py - 0.75) - std::f32::consts::SQRT_2 / 4.0
            } else {
                let a = px.hypot(py - 1.0);
                let m = 0.5 * (px + py).max(0.0);
                let b = (px - m).hypot(py - m);
                a.min(b) * (px - py).signum()
            };
            d / s
        }
        _ => x.hypot(y) - 1.0,
    }
}

/// Розмиття Гауса по сітці клітинок (окремо по рядках і стовпцях).
fn blur_grid(v: &[[f32; 3]], w: usize, h: usize, sigma: f32) -> Vec<[f32; 3]> {
    let r = (sigma * 2.5).ceil() as i32;
    let k: Vec<f32> = (-r..=r)
        .map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp())
        .collect();
    let norm: f32 = k.iter().sum();
    let pass = |src: &[[f32; 3]], horiz: bool| -> Vec<[f32; 3]> {
        (0..w * h)
            .into_par_iter()
            .map(|i| {
                let (x, y) = ((i % w) as i32, (i / w) as i32);
                let mut s = [0.0; 3];
                for (j, kw) in k.iter().enumerate() {
                    let o = j as i32 - r;
                    let (sx, sy) = if horiz {
                        ((x + o).clamp(0, w as i32 - 1), y)
                    } else {
                        (x, (y + o).clamp(0, h as i32 - 1))
                    };
                    let c = src[sy as usize * w + sx as usize];
                    for ch in 0..3 {
                        s[ch] += c[ch] * kw;
                    }
                }
                [s[0] / norm, s[1] / norm, s[2] / norm]
            })
            .collect()
    };
    pass(&pass(v, true), false)
}

impl Effect for LedScreen {
    fn meta(&self) -> &EffectMeta {
        &LED_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let (w, h) = img.dimensions();
        if w < 4 || h < 4 {
            return img.clone();
        }
        let cols = (p.num("columns").round() as u32).clamp(4, (w / 2).max(4));
        let cs = w as f32 / cols as f32;
        let rows = ((h as f32 / cs).ceil() as u32).max(1);
        let (gw, gh) = (cols as usize, rows as usize);
        let shape = p.text("shape");
        let dot = (p.num("dot") / 100.0) as f32;
        let sbb = (p.num("sizeByBrightness") / 100.0) as f32;
        let palette_mode = p.text("color") == "palette";
        let contrast = (p.num("contrast") / 100.0) as f32;
        let gain = (p.num("brightness") / 100.0) as f32;
        let floor = (p.num("floor") / 100.0) as f32;
        let bloom = (p.num("bloom") / 100.0) as f32;
        let sigma = 0.6 + (p.num("bloomSize") / 100.0) as f32 * 7.0;
        let scan = (p.num("scan") / 100.0) as f32;
        let bands = p.num("bands").round().max(1.0) as f32;
        let speed = p.num("speed").round().max(1.0) as f32;
        let flick = (p.num("flicker") / 100.0) as f32;
        let pal = ramp_colors(ctx.palette);
        let src = Src::new(img);
        // Колір і яскравість кожної крапки.
        let cells: Vec<([f32; 3], f32)> = (0..gw * gh)
            .into_par_iter()
            .map(|i| {
                let (c, r) = ((i % gw) as f32, (i / gw) as f32);
                let mut s = [0.0; 3];
                for k in 0..4 {
                    let (fx, fy) = ((k % 2) as f32 * 0.5 + 0.25, (k / 2) as f32 * 0.5 + 0.25);
                    let v = rgb(src.sample((c + fx) * cs, (r + fy) * cs));
                    for ch in 0..3 {
                        s[ch] += v[ch] / 4.0;
                    }
                }
                let l = luma(s);
                let lc = ((l - 0.5) * contrast + 0.5).clamp(0.0, 1.0);
                let col = if palette_mode {
                    ramp(&pal, lc)
                } else {
                    let k = if l > 1e-4 { lc / l } else { 0.0 };
                    [s[0] * k, s[1] * k, s[2] * k]
                };
                (col.map(|v| (v * gain).min(1.5)), lc)
            })
            .collect();
        let glow_src: Vec<[f32; 3]> = cells
            .iter()
            .map(|(c, l)| c.map(|v| v * smoothstep(0.15, 0.9, *l)))
            .collect();
        let glow = if bloom > 0.0 {
            blur_grid(&glow_src, gw, gh, sigma)
        } else {
            vec![[0.0; 3]; gw * gh]
        };
        let tint = if palette_mode {
            let t = ramp(&pal, 0.6);
            let l = luma(t).max(1e-3);
            t.map(|v| v / l * 0.5)
        } else {
            [0.5; 3]
        };
        let phase = ctx.phase;
        let fl = 1.0 - flick * 0.3 * rnd((phase * 4096.0) as u32, 7, ctx.seed);
        let aa = 1.2 / cs;
        let glow_at = |x: f32, y: f32| {
            let (gx, gy) = ((x / cs - 0.5).max(0.0), (y / cs - 0.5).max(0.0));
            let (x0, y0) = ((gx as usize).min(gw - 1), (gy as usize).min(gh - 1));
            let (x1, y1) = ((x0 + 1).min(gw - 1), (y0 + 1).min(gh - 1));
            let (fx, fy) = (gx - x0 as f32, gy - y0 as f32);
            let top = mix3(glow[y0 * gw + x0], glow[y0 * gw + x1], fx);
            let bot = mix3(glow[y1 * gw + x0], glow[y1 * gw + x1], fx);
            mix3(top, bot, fy)
        };
        render(img, |x, y| {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let (c, r) = (
                ((fx / cs) as usize).min(gw - 1),
                ((fy / cs) as usize).min(gh - 1),
            );
            let (col, l) = cells[r * gw + c];
            let u = (fx / cs - c as f32) * 2.0 - 1.0;
            let v = 1.0 - (fy / cs - r as f32) * 2.0;
            let rr = (dot * (1.0 - sbb + sbb * l.sqrt())).max(0.05);
            let d = shape_sd(shape, u / rr, v / rr) * rr;
            let cov = smoothstep(aa, -aa, d);
            let core = 0.78 + 0.35 * (-d / rr).clamp(0.0, 1.0);
            let band = 0.5 + 0.5 * (TAU * (bands * fy / h as f32 - speed * phase)).cos();
            let sc = (1.0 + scan * (1.2 * band.powi(6) - 0.3)) * fl;
            let lit = col.map(|v| v * core * sc);
            let unlit = tint.map(|t| t * floor * 0.35);
            let g = glow_at(fx, fy);
            [0, 1, 2].map(|i| lit[i].max(unlit[i]) * cov + g[i] * bloom * fl)
        })
    }
}
