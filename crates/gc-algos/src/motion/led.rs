//! Світлодіодний екран і сегментовані клітинки: густа сітка світних фігур (крапки, серця,
//! гарбузи, символи…), кожна світиться кольором фото під нею. Суміш фігур, розкладки
//! (сітка, цегла, соти), поворот і розкид, ореол, згаслі крапки, смуги розгортки й
//! анімації клітинок (мерехтіння, хвиля, брижі, пульс, обертання, перемішування).
use super::shapes::{SHAPES, SHAPES_OR_NONE, shape_sd, shape_set};
use super::{Src, TAU, luma, mix3, ramp, ramp_colors, render, rgb, rnd, smoothstep};
use crate::effect::{Category, Effect, EffectCtx, EffectMeta, Features};
use crate::text::{Bitmap, builtin_mono, glyph_cell};
use gc_core::params::{dial, dropdown, slider, text};
use gc_core::{Image, ParamMap};
use rayon::prelude::*;

pub struct LedScreen;

static LED_META: EffectMeta = EffectMeta {
    id: "led-screen",
    name: "LED Screen",
    category: Category::Motion,
    description: "A dense grid of glowing shapes lit by the photo: mix shapes, layouts, rotation and scatter, with bloom, scan bands and cell animations.",
    features: Features {
        palette: true,
        depth: false,
        dpi: false,
        lum: false,
    },
    controls: &[
        slider("columns", "Columns", 8.0, 480.0, 1.0, 150.0),
        dropdown("layout", "Layout", &["grid", "brick", "honeycomb"], "grid"),
        dropdown("shape", "Shape", SHAPES, "circle"),
        dropdown(
            "mix",
            "Mix Shapes",
            &["off", "brightness", "random", "checker", "stripes", "rings"],
            "off",
        ),
        dropdown(
            "shapeSet",
            "Shape Set",
            &[
                "custom",
                "halloween",
                "love",
                "geometric",
                "cosmic",
                "nature",
                "pixel",
            ],
            "custom",
        ),
        dropdown("shape2", "Second Shape", SHAPES_OR_NONE, "heart"),
        dropdown("shape3", "Third Shape", SHAPES_OR_NONE, "none"),
        text("symbols", "Symbols", "#@*", 32, false),
        slider("dot", "Dot Size", 20.0, 130.0, 1.0, 82.0),
        slider(
            "sizeByBrightness",
            "Size by Brightness",
            0.0,
            100.0,
            1.0,
            25.0,
        ),
        slider("threshold", "Threshold", 0.0, 100.0, 1.0, 0.0),
        dial("rotation", "Rotation", 0.0),
        slider("rotationJitter", "Random Rotation", 0.0, 100.0, 1.0, 0.0),
        slider("jitter", "Scatter", 0.0, 100.0, 1.0, 0.0),
        slider("sizeJitter", "Size Variety", 0.0, 100.0, 1.0, 0.0),
        dropdown(
            "color",
            "Color",
            &["image", "palette", "gradient", "random"],
            "image",
        ),
        slider("contrast", "Contrast", 50.0, 300.0, 1.0, 120.0),
        slider("brightness", "Brightness", 0.0, 200.0, 1.0, 110.0),
        slider("floor", "Unlit Dots", 0.0, 60.0, 1.0, 10.0),
        slider("bloom", "Bloom", 0.0, 200.0, 1.0, 80.0),
        slider("bloomSize", "Bloom Size", 0.0, 100.0, 1.0, 35.0),
        dropdown(
            "cellAnim",
            "Cell Animation",
            &[
                "none", "twinkle", "wave", "ripple", "pulse", "spin", "scramble",
            ],
            "none",
        ),
        slider("animAmount", "Animation Amount", 0.0, 100.0, 1.0, 50.0),
        slider("scan", "Scan Bands", 0.0, 100.0, 1.0, 30.0),
        slider("bands", "Band Count", 1.0, 12.0, 1.0, 3.0),
        slider("speed", "Speed", 1.0, 6.0, 1.0, 1.0),
        slider("flicker", "Flicker", 0.0, 100.0, 1.0, 10.0),
    ],
};

/// Які контроли показувати (інші не мають сенсу за поточних налаштувань).
pub fn led_control_shown(control: &str, p: &ParamMap) -> bool {
    let mixing = p.text("mix") != "off";
    let custom = p.text("shapeSet") == "custom";
    let uses_symbol = (!mixing || custom)
        && [p.text("shape"), p.text("shape2"), p.text("shape3")]
            .iter()
            .enumerate()
            .any(|(i, s)| *s == "symbol" && (i == 0 || mixing));
    match control {
        "shapeSet" => mixing,
        "shape2" | "shape3" => mixing && custom,
        "shape" => !mixing || custom,
        "symbols" => uses_symbol,
        "animAmount" => p.text("cellAnim") != "none",
        "bands" => p.num("scan") > 0.0,
        "bloomSize" => p.num("bloom") > 0.0,
        _ => true,
    }
}

/// Фігура клітинки: векторна або символ шрифту.
enum Glyph<'a> {
    Vector(&'a str),
    Symbol(usize),
}

const GLYPH_PX: u32 = 48;

/// Розкладка: зсув рядка (у клітинках) і висота рядка (у ширинах клітинки).
fn layout(name: &str) -> (f32, f32) {
    match name {
        "brick" => (0.5, 1.0),
        "honeycomb" => (0.5, 0.866),
        _ => (0.0, 1.0),
    }
}

/// Розмиття Гауса по сітці клітинок (окремо по рядках і стовпцях).
pub(crate) fn blur_grid(v: &[[f32; 3]], w: usize, h: usize, sigma: f32) -> Vec<[f32; 3]> {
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

/// Що відомо про клітинку до малювання.
#[derive(Clone, Copy)]
struct Cell {
    col: [f32; 3],
    l: f32,
    shape: u8,
    rot: f32,
    size: f32,
    dx: f32,
    dy: f32,
    gain: f32,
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
        let cols = (p.num("columns").round() as u32).clamp(2, (w / 2).max(2));
        let cs = w as f32 / cols as f32;
        let (row_off, row_k) = layout(p.text("layout"));
        let ch = cs * row_k;
        let rows = ((h as f32 / ch).ceil() as u32).max(1);
        let (gw, gh) = (cols as usize + 1, rows as usize);
        let seed = ctx.seed;
        let phase = ctx.phase;
        let speed = p.num("speed").round().max(1.0) as f32;
        // Список фігур суміші.
        let mixing = p.text("mix") != "off";
        let names: Vec<&str> = if !mixing {
            vec![p.text("shape")]
        } else if let Some(set) = shape_set(p.text("shapeSet")) {
            set.to_vec()
        } else {
            [p.text("shape"), p.text("shape2"), p.text("shape3")]
                .into_iter()
                .filter(|s| *s != "none")
                .collect()
        };
        let symbols: Vec<char> = {
            let s: Vec<char> = p
                .text("symbols")
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect();
            if s.is_empty() { vec!['#'] } else { s }
        };
        let bitmaps: Vec<Bitmap> = if names.contains(&"symbol") {
            symbols
                .iter()
                .map(|&c| glyph_cell(builtin_mono(), c, GLYPH_PX, GLYPH_PX))
                .collect()
        } else {
            Vec::new()
        };
        let n_shapes = names.len().max(1);
        let dot = (p.num("dot") / 100.0) as f32;
        let sbb = (p.num("sizeByBrightness") / 100.0) as f32;
        let thr = (p.num("threshold") / 100.0) as f32;
        let rot0 = (p.num("rotation") as f32).to_radians();
        let rot_j = (p.num("rotationJitter") / 100.0) as f32;
        let jit = (p.num("jitter") / 100.0) as f32;
        let size_j = (p.num("sizeJitter") / 100.0) as f32;
        let color_mode = p.text("color");
        let contrast = (p.num("contrast") / 100.0) as f32;
        let gain = (p.num("brightness") / 100.0) as f32;
        let floor = (p.num("floor") / 100.0) as f32;
        let bloom = (p.num("bloom") / 100.0) as f32;
        let sigma = 0.6 + (p.num("bloomSize") / 100.0) as f32 * 7.0;
        let anim = p.text("cellAnim");
        let amt = (p.num("animAmount") / 100.0) as f32;
        let scan = (p.num("scan") / 100.0) as f32;
        let bands = p.num("bands").round().max(1.0) as f32;
        let flick = (p.num("flicker") / 100.0) as f32;
        let pal = ramp_colors(ctx.palette);
        let src = Src::new(img);
        let (cx0, cy0) = (cols as f32 / 2.0, rows as f32 / 2.0 * row_k);
        let mix_mode = p.text("mix");
        let cells: Vec<Cell> = (0..gw * gh)
            .into_par_iter()
            .map(|i| {
                let (c, r) = ((i % gw) as u32, (i / gw) as u32);
                let off = if r % 2 == 1 { row_off } else { 0.0 };
                let (x0, y0) = ((c as f32 - off) * cs, r as f32 * ch);
                let mut s = [0.0; 3];
                for k in 0..4 {
                    let (fx, fy) = ((k % 2) as f32 * 0.5 + 0.25, (k / 2) as f32 * 0.5 + 0.25);
                    let v = rgb(src.sample(x0 + fx * cs, y0 + fy * ch));
                    for q in 0..3 {
                        s[q] += v[q] / 4.0;
                    }
                }
                let l0 = luma(s);
                let l = ((l0 - 0.5) * contrast + 0.5).clamp(0.0, 1.0);
                let (u, v) = (c as f32 / cols as f32, r as f32 / rows as f32);
                let col = match color_mode {
                    "palette" => ramp(&pal, l),
                    "gradient" => ramp(&pal, (u + v) * 0.5).map(|q| q * (0.25 + 0.75 * l)),
                    "random" => {
                        let k = (rnd(c, r ^ 0x51, seed) * pal.len() as f32) as usize;
                        pal[k.min(pal.len() - 1)].map(|q| q * (0.2 + 0.8 * l))
                    }
                    _ => {
                        let k = if l0 > 1e-4 { l / l0 } else { 0.0 };
                        [s[0] * k, s[1] * k, s[2] * k]
                    }
                };
                // Відстань від центру (у клітинках) — для кілець і брижів.
                let dist = ((c as f32 + 0.5 - off - cx0).powi(2)
                    + ((r as f32 + 0.5) * row_k - cy0).powi(2))
                .sqrt();
                let mut shape = match mix_mode {
                    "brightness" => (l * n_shapes as f32) as usize,
                    "random" => (rnd(c, r ^ 0x77, seed) * n_shapes as f32) as usize,
                    "checker" => (c + r) as usize,
                    "stripes" => r as usize,
                    "rings" => (dist / 3.0) as usize,
                    _ => 0,
                } % n_shapes;
                let mut rot = rot0 + rot_j * TAU * (rnd(c, r ^ 0x13, seed) - 0.5);
                let mut size = 1.0 - size_j * 0.6 * rnd(c, r ^ 0x29, seed);
                let mut g = 1.0;
                let wave = |x: f32| (TAU * x).sin();
                match anim {
                    "twinkle" => {
                        let k = 1.0 + (rnd(c, r ^ 0x3, seed) * 3.0).floor();
                        let s = 0.5 + 0.5 * wave(phase * speed * k + rnd(c, r ^ 0x4, seed));
                        g *= 1.0 - amt * (1.0 - s.powi(3));
                    }
                    "wave" => size *= 1.0 + amt * 0.45 * wave(u * 2.0 + v - phase * speed),
                    "ripple" => size *= 1.0 + amt * 0.45 * wave(dist / 8.0 - phase * speed),
                    "pulse" => {
                        size *= 1.0 + amt * 0.35 * wave(phase * speed);
                        g *= 1.0 + amt * 0.3 * wave(phase * speed);
                    }
                    "spin" => {
                        let dir = if rnd(c, r ^ 0x5, seed) < 0.5 {
                            -1.0
                        } else {
                            1.0
                        };
                        rot += dir * TAU * phase * speed * (amt * 2.0).round().max(1.0);
                    }
                    "scramble" => {
                        let step = (phase * speed * 12.0) as u32;
                        if rnd(c * 7 + step, r, seed ^ 0xABC) < amt {
                            shape =
                                (rnd(c + step * 31, r, seed) * n_shapes as f32) as usize % n_shapes;
                        }
                    }
                    _ => {}
                }
                let lit = l >= thr;
                Cell {
                    col: col.map(|q| (q * gain).min(1.5)),
                    l: if lit { l } else { 0.0 },
                    shape: shape as u8,
                    rot,
                    size: (dot * size * (1.0 - sbb + sbb * l.sqrt())).max(0.04),
                    dx: (rnd(c, r ^ 0x61, seed) - 0.5) * jit,
                    dy: (rnd(c, r ^ 0x62, seed) - 0.5) * jit,
                    gain: if lit { g } else { 0.0 },
                }
            })
            .collect();
        let glow_src: Vec<[f32; 3]> = cells
            .iter()
            .map(|c| c.col.map(|v| v * smoothstep(0.15, 0.9, c.l) * c.gain))
            .collect();
        let glow = if bloom > 0.0 {
            blur_grid(&glow_src, gw, gh, sigma)
        } else {
            vec![[0.0; 3]; gw * gh]
        };
        let tint = if color_mode == "image" {
            [0.5; 3]
        } else {
            let t = ramp(&pal, 0.6);
            let l = luma(t).max(1e-3);
            t.map(|v| v / l * 0.5)
        };
        let fl = 1.0 - flick * 0.3 * rnd((phase * 4096.0) as u32, 7, seed);
        let aa = 1.2 / cs;
        let glow_at = |x: f32, y: f32| {
            let (gx, gy) = ((x / cs - 0.5).max(0.0), (y / ch - 0.5).max(0.0));
            let (x0, y0) = ((gx as usize).min(gw - 1), (gy as usize).min(gh - 1));
            let (x1, y1) = ((x0 + 1).min(gw - 1), (y0 + 1).min(gh - 1));
            let (fx, fy) = (gx - x0 as f32, gy - y0 as f32);
            let top = mix3(glow[y0 * gw + x0], glow[y0 * gw + x1], fx);
            let bot = mix3(glow[y1 * gw + x0], glow[y1 * gw + x1], fx);
            mix3(top, bot, fy)
        };
        let glyphs: Vec<Glyph> = names
            .iter()
            .enumerate()
            .map(|(i, &n)| {
                if n == "symbol" {
                    Glyph::Symbol(i)
                } else {
                    Glyph::Vector(n)
                }
            })
            .collect();
        render(img, |x, y| {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let r = ((fy / ch) as usize).min(gh - 1);
            let off = if r % 2 == 1 { row_off } else { 0.0 };
            let c = ((fx / cs + off) as usize).min(gw - 1);
            let cell = cells[r * gw + c];
            let mut u = (fx / cs + off - c as f32) * 2.0 - 1.0 - cell.dx;
            // Одиниця по вертикалі — та сама, що й по горизонталі (півклітинки).
            let mut v = (1.0 - (fy / ch - r as f32) * 2.0) * row_k - cell.dy;
            if cell.rot != 0.0 {
                let (s, co) = cell.rot.sin_cos();
                (u, v) = (co * u + s * v, -s * u + co * v);
            }
            let rr = cell.size;
            let (cov, core) = match &glyphs[cell.shape as usize % glyphs.len()] {
                Glyph::Vector(name) => {
                    let d = shape_sd(name, u / rr, v / rr) * rr;
                    (
                        smoothstep(aa, -aa, d),
                        0.78 + 0.35 * (-d / rr).clamp(0.0, 1.0),
                    )
                }
                Glyph::Symbol(i) => {
                    let k = if bitmaps.len() > 1 {
                        (rnd(c as u32, r as u32 ^ (*i as u32 * 97), seed) * bitmaps.len() as f32)
                            as usize
                            % bitmaps.len()
                    } else {
                        0
                    };
                    let (bu, bv) = (
                        (u / rr * 0.5 + 0.5) * GLYPH_PX as f32,
                        (0.5 - v / rr * 0.5) * GLYPH_PX as f32,
                    );
                    let inside = (0.0..GLYPH_PX as f32).contains(&bu)
                        && (0.0..GLYPH_PX as f32).contains(&bv);
                    let cv = if inside {
                        bitmaps[k].sample(bu, bv)
                    } else {
                        0.0
                    };
                    (cv, 1.0)
                }
            };
            let band = 0.5 + 0.5 * (TAU * (bands * fy / h as f32 - speed * phase)).cos();
            let sc = (1.0 + scan * (1.2 * band.powi(6) - 0.3)) * fl * cell.gain;
            let lit = cell.col.map(|q| q * core * sc);
            let unlit = tint.map(|t| t * floor * 0.35);
            let g = glow_at(fx, fy);
            [0, 1, 2].map(|i| lit[i].max(unlit[i]) * cov + g[i] * bloom * fl)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(p: &ParamMap) -> Vec<&'static str> {
        LED_META
            .controls
            .iter()
            .filter(|c| led_control_shown(c.id, p))
            .map(|c| c.id)
            .collect()
    }

    #[test]
    fn controls_follow_the_shape_mix_mode() {
        let base = gc_core::params::defaults(LED_META.controls);
        let s = shown(&base);
        assert!(s.contains(&"shape") && !s.contains(&"shapeSet") && !s.contains(&"shape2"));
        assert!(!s.contains(&"symbols") && !s.contains(&"animAmount"));

        let custom = base
            .clone()
            .with("mix", "random")
            .with("shapeSet", "custom");
        let s = shown(&custom);
        assert!(s.contains(&"shapeSet") && s.contains(&"shape2") && s.contains(&"shape3"));

        let set = custom.clone().with("shapeSet", "halloween");
        let s = shown(&set);
        assert!(!s.contains(&"shape") && !s.contains(&"shape2"));

        let sym = custom.with("shape3", "symbol").with("cellAnim", "wave");
        let s = shown(&sym);
        assert!(s.contains(&"symbols") && s.contains(&"animAmount"));
        // Третя форма-символ не важлива, коли форми не змішуються.
        assert!(!shown(&base.with("shape3", "symbol")).contains(&"symbols"));
    }
}
