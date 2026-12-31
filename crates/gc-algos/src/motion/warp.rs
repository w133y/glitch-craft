//! Moving warps and light: camera, rain on glass, heat haze, liquid glass, iridescence.
use super::{Field, Src, TAU, luma, mix3, pfbm, render, rgb, rnd, smoothstep};
use crate::effect::{Category, Effect, EffectCtx, EffectMeta, Features};
use crate::util::{fbm, gaussian_rgb};
use gc_core::params::{dial, dropdown, slider};
use gc_core::{Image, ParamMap};

// ---------- Camera move ----------

pub struct CameraMove;

static CAMERA_META: EffectMeta = EffectMeta {
    id: "camera-move",
    name: "Camera Move",
    category: Category::Motion,
    description: "Brings a still to life with a looping camera: push-in, drift, orbit, handheld or breathing.",
    features: Features::NONE,
    controls: &[
        dropdown(
            "mode",
            "Move",
            &["push", "drift", "orbit", "handheld", "breathe"],
            "push",
        ),
        slider("amount", "Amount", 0.0, 100.0, 1.0, 40.0),
        slider("speed", "Speed", -5.0, 4.0, 1.0, 1.0),
    ],
};

impl Effect for CameraMove {
    fn meta(&self) -> &EffectMeta {
        &CAMERA_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let (w, h) = img.dimensions();
        if w < 2 || h < 2 {
            return img.clone();
        }
        let a = (p.num("amount") / 100.0) as f32;
        let k = crate::motion::speed_of(p);
        let th = TAU * ctx.phase * k;
        let wave = 0.5 - 0.5 * th.cos();
        // (scale, rotation, x offset, y offset) — the offset in frame fractions.
        let (s, rot, tx, ty) = match p.text("mode") {
            "drift" => (
                1.0 + a * 0.14,
                0.0,
                th.sin() * a * 0.05,
                (th.cos() - 1.0) * a * 0.03,
            ),
            "orbit" => (
                1.0 + a * 0.16,
                th.sin() * a * 0.035,
                th.sin() * a * 0.035,
                (1.0 - th.cos()) * a * 0.025,
            ),
            "handheld" => {
                let n = |f: f32, o: f32| (TAU * (ctx.phase * f) + o).sin();
                (
                    1.0 + a * 0.07,
                    (n(2.0, 0.3) * 0.6 + n(5.0, 1.1) * 0.4) * a * 0.006,
                    (n(1.0, 0.0) * 0.5 + n(3.0, 2.0) * 0.3 + n(7.0, 4.0) * 0.2) * a * 0.012,
                    (n(2.0, 1.7) * 0.5 + n(4.0, 0.4) * 0.3 + n(6.0, 3.3) * 0.2) * a * 0.012,
                )
            }
            "breathe" => (1.0 + a * 0.06 * wave, 0.0, 0.0, 0.0),
            _ => (1.0 + a * 0.25 * wave, 0.0, 0.0, 0.0),
        };
        let (wf, hf) = (w as f32, h as f32);
        let (cx, cy) = (wf / 2.0, hf / 2.0);
        let (sn, cs) = rot.sin_cos();
        let src = Src::new(img);
        render(img, |x, y| {
            let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
            let (rx, ry) = ((dx * cs + dy * sn) / s, (-dx * sn + dy * cs) / s);
            rgb(src.sample(cx + rx - tx * wf, cy + ry - ty * hf))
        })
    }
}

// ---------- Rain on glass ----------

pub struct RainOnGlass;

static GLASS_META: EffectMeta = EffectMeta {
    id: "rain-on-glass",
    name: "Rain on Glass",
    category: Category::Motion,
    description: "A misted window: drops act as tiny lenses and run down, clearing trails.",
    features: Features::NONE,
    controls: &[
        slider("rain", "Running Drops", 0.0, 100.0, 1.0, 60.0),
        slider("beads", "Still Drops", 0.0, 100.0, 1.0, 55.0),
        slider("size", "Drop Size", 0.0, 100.0, 1.0, 40.0),
        slider("speed", "Speed", -5.0, 6.0, 1.0, 2.0),
        slider("fog", "Fog", 0.0, 100.0, 1.0, 55.0),
        slider("refraction", "Refraction", 0.0, 100.0, 1.0, 60.0),
    ],
};

/// A drop lens at a point: (normal x, normal y, mask 0…1, distance 0…1).
fn lens(dx: f32, dy: f32, r: f32) -> Option<(f32, f32, f32, f32)> {
    let (nx, ny) = (dx / r, dy / (r * 1.15));
    let d = (nx * nx + ny * ny).sqrt();
    (d < 1.0).then(|| (nx, ny, smoothstep(1.0, 0.82, d), d))
}

impl Effect for RainOnGlass {
    fn meta(&self) -> &EffectMeta {
        &GLASS_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let (w, h) = img.dimensions();
        if w < 4 || h < 4 {
            return img.clone();
        }
        let (wf, hf) = (w as f32, h as f32);
        let side = wf.min(hf);
        let v = |k: &str| (p.num(k) / 100.0) as f32;
        let (rain, beads, size, fog, refr) =
            (v("rain"), v("beads"), v("size"), v("fog"), v("refraction"));
        let speed = crate::motion::speed_of(p);
        // A drop never gets smaller than a dot, whatever the size asks for.
        let g = side * (0.035 + size * 0.07).max(0.005);
        let cols = (wf / g).ceil() as u32;
        let seed = ctx.seed;
        let phase = ctx.phase;
        let src = Src::new(img);
        let sigma = fog * side * 0.012;
        let fogged = if sigma > 0.3 {
            let b = gaussian_rgb(&src.rgb_buf(), w, h, sigma);
            Src::from_rgb(w as usize, h as usize, b)
        } else {
            Src::new(img)
        };
        let per_col = 1 + (rain * 2.5) as u32;
        let span = hf + 3.0 * g;
        // The running drops of each column: (x, y, radius).
        let drops: Vec<Vec<(f32, f32, f32)>> = (0..cols)
            .map(|c| {
                (0..per_col)
                    .filter(|&d| rain > 0.0 && rnd(c, d + 50, seed) < 0.3 + 0.7 * rain)
                    .map(|d| {
                        let sp = if speed >= 1.0 {
                            (1 + (rnd(c, d + 60, seed) * speed) as u32) as f32
                        } else {
                            speed
                        };
                        let y =
                            (rnd(c, d + 70, seed) + phase * sp).rem_euclid(1.0) * span - 1.5 * g;
                        let x = (c as f32 + 0.5) * g
                            + (y * 0.02 + rnd(c, d, seed) * 6.0).sin() * g * 0.1;
                        let r = g * (0.18 + 0.14 * rnd(c, d + 80, seed));
                        (x, y, r)
                    })
                    .collect()
            })
            .collect();
        let bg = g * 0.45;
        let k = refr * 2.2;
        render(img, |x, y| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let c = ((px / g) as u32).min(cols - 1) as usize;
            let mut best: Option<(f32, f32, f32, f32, f32)> = None;
            let mut trail = 0.0f32;
            for &(dx, dy, r) in &drops[c] {
                if let Some((nx, ny, m, d)) = lens(px - dx, py - dy, r) {
                    best = Some((nx, ny, m, d, r));
                }
                // A trail above a drop: a cleaner band with tiny droplets.
                let above = dy - py;
                if above > 0.0 && above < g * 4.0 && (px - dx).abs() < r * 0.45 {
                    trail = trail.max(1.0 - above / (g * 4.0));
                }
            }
            if best.is_none() {
                let (bx, by) = ((px / bg) as u32, (py / bg) as u32);
                let on = if trail > 0.0 {
                    rnd(bx, by, seed ^ 0x7A11) < 0.25
                } else {
                    rnd(bx, by, seed ^ 0xBEAD) < beads * 0.7
                };
                if on {
                    let cx = (bx as f32 + 0.2 + 0.6 * rnd(bx, by, seed ^ 1)) * bg;
                    let cy = (by as f32 + 0.2 + 0.6 * rnd(bx, by, seed ^ 2)) * bg;
                    let r = bg
                        * (0.08 + 0.22 * rnd(bx, by, seed ^ 3))
                        * if trail > 0.0 { 0.6 } else { 1.0 };
                    if let Some((nx, ny, m, d)) = lens(px - cx, py - cy, r) {
                        best = Some((nx, ny, m, d, r));
                    }
                }
            }
            let back = rgb(fogged.sample(px, py));
            let clear = rgb(src.sample(px, py));
            let base = mix3(
                mix3(back, [0.85, 0.88, 0.92], fog * 0.12),
                clear,
                trail * 0.75,
            );
            match best {
                Some((nx, ny, m, d, r)) => {
                    // The lens flips and magnifies what is behind the glass.
                    let inside = rgb(src.sample(px - nx * r * k, py - ny * r * k));
                    let spec = smoothstep(0.55, 0.95, -(nx * 0.55 + ny * 0.65)) * 0.45;
                    let rim = smoothstep(0.7, 1.0, d) * 0.3;
                    let mut o = mix3(base, inside, m);
                    for ch in &mut o {
                        *ch = *ch * (1.0 - rim) + spec;
                    }
                    o
                }
                None => base,
            }
        })
    }
}

// ---------- Heat haze ----------

pub struct HeatHaze;

static HAZE_META: EffectMeta = EffectMeta {
    id: "heat-haze",
    name: "Heat Haze",
    category: Category::Motion,
    description: "Rising hot air and vapour: the picture shimmers and splits into colour fringes.",
    features: Features::NONE,
    controls: &[
        slider("strength", "Strength", 0.0, 100.0, 1.0, 40.0),
        slider("scale", "Scale", 1.0, 100.0, 1.0, 40.0),
        slider("speed", "Speed", -5.0, 6.0, 1.0, 2.0),
        slider("chroma", "Colour Split", 0.0, 100.0, 1.0, 30.0),
        slider("vapor", "Vapour", 0.0, 100.0, 1.0, 25.0),
        slider("bottom", "From Bottom", 0.0, 100.0, 1.0, 50.0),
    ],
};

impl Effect for HeatHaze {
    fn meta(&self) -> &EffectMeta {
        &HAZE_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let (w, h) = img.dimensions();
        if w < 2 || h < 2 {
            return img.clone();
        }
        let (wf, hf) = (w as f32, h as f32);
        let side = wf.min(hf);
        let v = |k: &str| (p.num(k) / 100.0) as f32;
        let (strength, chroma, vapor, bottom) =
            (v("strength"), v("chroma"), v("vapor"), v("bottom"));
        let cell = side * (0.02 + v("scale") * 0.15);
        let period = (hf / cell).ceil() as u32 + 2;
        let speed = crate::motion::speed_of(p);
        let lift = ctx.phase * speed * period as f32;
        let seed = ctx.seed;
        let amp = strength * cell * 0.9;
        let field = Field::<3>::new(w, h, (cell / 6.0).max(2.0), |x, y| {
            let (nx, ny) = (x / cell, y / cell + lift);
            let dx = pfbm(nx, ny, period, seed, 3) - 0.5;
            let dy = pfbm(nx + 17.3, ny, period, seed ^ 0x55, 3) - 0.5;
            let wisp = pfbm(nx * 0.7 + 3.1, ny * 0.7, period, seed ^ 0x99, 4);
            [dx, dy, wisp]
        });
        let src = Src::new(img);
        let split = chroma * 0.7;
        render(img, |x, y| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let f = field.at(px, py);
            let wgt = 1.0 - bottom + bottom * (py / hf).powf(1.3);
            let (dx, dy) = (f[0] * amp * wgt, f[1] * amp * 0.6 * wgt);
            let r = src.sample(px + dx * (1.0 + split), py + dy)[0];
            let g = src.sample(px + dx, py + dy)[1];
            let b = src.sample(px + dx * (1.0 - split), py + dy)[2];
            let mist = smoothstep(0.52, 0.82, f[2]) * vapor * wgt * 0.65;
            [
                r + (1.0 - r) * mist,
                g + (1.0 - g) * mist,
                b + (1.0 - b) * mist,
            ]
        })
    }
}

// ---------- Liquid glass ----------

pub struct LiquidGlass;

static LIQUID_META: EffectMeta = EffectMeta {
    id: "liquid-glass",
    name: "Liquid Glass",
    category: Category::Motion,
    description: "The picture flows like molten glass, with an oily iridescent sheen.",
    features: Features::NONE,
    controls: &[
        slider("strength", "Strength", 0.0, 100.0, 1.0, 60.0),
        slider("scale", "Scale", 1.0, 100.0, 1.0, 35.0),
        slider("speed", "Speed", -5.0, 4.0, 1.0, 1.0),
        slider("iridescence", "Iridescence", 0.0, 100.0, 1.0, 35.0),
        slider("chroma", "Colour Split", 0.0, 100.0, 1.0, 30.0),
    ],
};

impl Effect for LiquidGlass {
    fn meta(&self) -> &EffectMeta {
        &LIQUID_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let (w, h) = img.dimensions();
        if w < 2 || h < 2 {
            return img.clone();
        }
        let side = (w.min(h)) as f32;
        let v = |k: &str| (p.num(k) / 100.0) as f32;
        let (strength, irid, chroma) = (v("strength"), v("iridescence"), v("chroma"));
        let cell = side * (0.05 + v("scale") * 0.4);
        let th = TAU * ctx.phase * crate::motion::speed_of(p);
        let (o1, o2) = ((th.cos(), th.sin()), ((th + 2.1).cos(), (th + 2.1).sin()));
        let seed = ctx.seed;
        // A double warp of noise space; the motion is a circle in noise space, so the cycle closes.
        let field = Field::<3>::new(w, h, (cell / 10.0).max(2.0), |x, y| {
            let (px, py) = (x / cell, y / cell);
            let q = (
                fbm(px + o1.0 * 0.9, py + o1.1 * 0.9, seed, 4),
                fbm(px + 5.2 + o1.0 * 0.9, py + 1.3 + o1.1 * 0.9, seed ^ 3, 4),
            );
            let r = (
                fbm(
                    px + 3.0 * q.0 + 1.7 + o2.0 * 0.6,
                    py + 3.0 * q.1 + 9.2 + o2.1 * 0.6,
                    seed ^ 5,
                    4,
                ),
                fbm(
                    px + 3.0 * q.0 + 8.3 - o2.0 * 0.6,
                    py + 3.0 * q.1 + 2.8 - o2.1 * 0.6,
                    seed ^ 7,
                    4,
                ),
            );
            [r.0 - 0.5, r.1 - 0.5, q.0 + q.1]
        });
        let amp = strength * cell * 0.7;
        let split = chroma * 0.35;
        let src = Src::new(img);
        render(img, |x, y| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let f = field.at(px, py);
            let (dx, dy) = (f[0] * amp, f[1] * amp);
            let mut c = [
                src.sample(px + dx * (1.0 + split), py + dy * (1.0 + split))[0],
                src.sample(px + dx, py + dy)[1],
                src.sample(px + dx * (1.0 - split), py + dy * (1.0 - split))[2],
            ];
            if irid > 0.0 {
                let hue = f[2] * 1.4 + luma(c) * 0.6;
                let film = [
                    0.5 + 0.5 * (TAU * hue).cos(),
                    0.5 + 0.5 * (TAU * (hue + 0.33)).cos(),
                    0.5 + 0.5 * (TAU * (hue + 0.67)).cos(),
                ];
                let edge = (f[0].abs() + f[1].abs()).min(1.0);
                let k = irid * (0.25 + 0.75 * smoothstep(0.25, 0.9, luma(c))) * (0.4 + edge);
                for i in 0..3 {
                    let screen = 1.0 - (1.0 - c[i]) * (1.0 - film[i]);
                    c[i] += (screen - c[i]) * k * 0.6;
                }
            }
            c
        })
    }
}

// ---------- Iridescence ----------

pub struct IridescentSheen;

static SHEEN_META: EffectMeta = EffectMeta {
    id: "iridescent-sheen",
    name: "Iridescent Sheen",
    category: Category::Motion,
    description: "Holographic foil: rainbow interference bands sweep across the highlights.",
    features: Features::NONE,
    controls: &[
        slider("strength", "Strength", 0.0, 100.0, 1.0, 55.0),
        slider("bands", "Bands", 1.0, 20.0, 1.0, 4.0),
        dial("angle", "Angle", 35.0),
        slider("speed", "Speed", -5.0, 4.0, 1.0, 1.0),
        slider("highlights", "Highlights Only", 0.0, 100.0, 1.0, 50.0),
    ],
};

impl Effect for IridescentSheen {
    fn meta(&self) -> &EffectMeta {
        &SHEEN_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let (w, h) = img.dimensions();
        if w < 2 || h < 2 {
            return img.clone();
        }
        let side = w.min(h) as f32;
        let strength = (p.num("strength") / 100.0) as f32;
        let bands = p.num("bands") as f32;
        let a = (p.num("angle") as f32).to_radians();
        let (ax, ay) = (a.cos(), a.sin());
        let shift = ctx.phase * crate::motion::speed_of(p);
        let thr = 1.0 - (p.num("highlights") / 100.0) as f32;
        let seed = ctx.seed;
        let src = Src::new(img);
        render(img, |x, y| {
            let c = rgb(src.at(x as i32, y as i32));
            let l = luma(c);
            let (u, v) = (x as f32 / side, y as f32 / side);
            let wob = fbm(u * 3.0, v * 3.0, seed, 3) * 0.35;
            let hue = (u * ax + v * ay) * bands * 0.5 + l * bands * 0.35 + wob - shift;
            let film = [
                0.5 + 0.5 * (TAU * hue).cos(),
                0.5 + 0.5 * (TAU * (hue + 0.33)).cos(),
                0.5 + 0.5 * (TAU * (hue + 0.67)).cos(),
            ];
            let mask = if thr <= 0.0 {
                1.0
            } else {
                smoothstep(thr - 0.3, thr + 0.2, l)
            };
            let k = strength * mask;
            let mut o = c;
            for i in 0..3 {
                let soft = if c[i] < 0.5 {
                    2.0 * c[i] * film[i]
                } else {
                    1.0 - 2.0 * (1.0 - c[i]) * (1.0 - film[i])
                };
                o[i] = c[i] + (soft - c[i]) * k + film[i] * k * 0.12;
            }
            o
        })
    }
}
