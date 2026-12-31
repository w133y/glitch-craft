//! Wave 6 — generators: Truchet tiles, Penrose mosaic, isometric cubes,
//! Chladni figures, phyllotaxis, light ribbons, particle flow, liquid onyx,
//! leaf venation, holographic grid, light spots through leaves, and paper.
//! Sizes are relative to the shorter side of the frame.
use super::{
    Rng, Src, TAU, blur1, gauss, gradient, hex_center, luma, luma_of, mix3, pct, ramp, ramp_colors,
    render, sample1, screen, smoothstep, stamp_segment, thin_film,
};
use crate::motion::{Field, speed_of};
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

#[inline]
fn rgb3(c: [f32; 4]) -> [f32; 3] {
    [c[0], c[1], c[2]]
}

/// Colour of tone `t` (0 — dark, 1 — light) by colour source.
#[inline]
fn tone(mode: &str, pal: &[[f32; 3]], photo: [f32; 3], t: f32) -> [f32; 3] {
    match mode {
        "photo" => mix3(
            photo.map(|c| c * 0.15),
            photo.map(|c| (c * 1.15 + 0.06).min(1.0)),
            t,
        ),
        "mono" => [t, t, t],
        _ => ramp(pal, t),
    }
}

/// Generator background.
#[inline]
fn backdrop(name: &str, photo: [f32; 3]) -> [f32; 3] {
    match name {
        "dark" => photo.map(|c| c * 0.12 + 0.01),
        "dimmed" => photo.map(|c| c * 0.3),
        "black" => [0.0; 3],
        "light" => [0.95, 0.94, 0.9],
        _ => photo,
    }
}

// ---------- Truchet tiles ----------

pub struct Truchet;

static TRUCHET_META: EffectMeta = EffectMeta {
    id: "truchet-tiles",
    name: "Truchet Tiles",
    category: Category::Generate,
    description: "A grid of tiles with arcs, diagonals or triangles; their turns follow the photo's brightness into flowing mazes.",
    features: PAL,
    controls: &[
        dropdown(
            "style",
            "Style",
            &["arcs", "diagonals", "triangles"],
            "arcs",
        ),
        slider("size", "Tile Size", 0.0, 100.0, 1.0, 30.0),
        slider("width", "Line Width", 0.0, 100.0, 1.0, 30.0),
        slider("influence", "Photo Influence", 0.0, 100.0, 1.0, 60.0),
        toggle("fill", "Two-Tone Fill", true),
        dropdown("color", "Color", &["photo", "palette", "mono"], "photo"),
        slider("mix", "Mix", 0.0, 100.0, 1.0, 100.0),
    ],
};

impl Effect for Truchet {
    fn meta(&self) -> &EffectMeta {
        &TRUCHET_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let side = img.width().min(img.height()) as f32;
        let size = side * (0.02 + 0.15 * pct(p, "size"));
        let lw = 0.03 + 0.3 * pct(p, "width");
        let infl = pct(p, "influence");
        let fill = p.flag("fill");
        let style = p.text("style");
        let mode = p.text("color");
        let mix = pct(p, "mix");
        let pal = ramp_colors(ctx.palette);
        let src = Src::new(img);
        let seed = ctx.seed;
        let aa = 1.0 / size;
        let base = render(img, |x, y| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let (gx, gy) = ((px / size).floor(), (py / size).floor());
            let (mut u, v) = (px / size - gx, py / size - gy);
            let (hx, hy) = (gx as i32 as u32, gy as i32 as u32);
            let lum = luma(rgb3(src.sample((gx + 0.5) * size, (gy + 0.5) * size)));
            let o = lum * infl + hash2(hx, hy, seed) * (1.0 - infl) > 0.5;
            if o {
                u = 1.0 - u;
            }
            let (dist, region) = match style {
                "diagonals" => ((u - v).abs() * std::f32::consts::FRAC_1_SQRT_2, u > v),
                "triangles" => (f32::MAX, u > v),
                _ => {
                    let d0 = u.hypot(v);
                    let d1 = (1.0 - u).hypot(1.0 - v);
                    ((d0 - 0.5).abs().min((d1 - 0.5).abs()), d0 < 0.5 || d1 < 0.5)
                }
            };
            let parity = (gx as i64 + gy as i64).rem_euclid(2) == 1;
            let line = 1.0 - smoothstep(lw * 0.5 - aa, lw * 0.5 + aa, dist);
            let t = if fill {
                if region ^ parity ^ o { 0.75 } else { 0.3 }
            } else {
                0.12
            };
            let t = t + (0.95 - t) * line;
            let ph = rgb3(src.at(x as i32, y as i32));
            mix3(ph, tone(mode, &pal, ph, t), mix)
        });
        crate::pieces::finish(img, base, ctx, |x, y| {
            let (gx, gy) = ((x as f32 + 0.5) / size, (y as f32 + 0.5) / size);
            Some(crate::pieces::pack(gx as i64, gy as i64, 0))
        })
    }
}

// ---------- Penrose mosaic ----------

pub struct Penrose;

static PENROSE_META: EffectMeta = EffectMeta {
    id: "penrose-mosaic",
    name: "Penrose Mosaic",
    category: Category::Generate,
    description: "A never-repeating tiling of thick and thin rhombi, coloured from the photo like a stone mosaic.",
    features: PAL,
    controls: &[
        slider("size", "Tile Size", 0.0, 100.0, 1.0, 30.0),
        slider("width", "Line Width", 0.0, 100.0, 1.0, 25.0),
        slider("variation", "Variation", 0.0, 100.0, 1.0, 30.0),
        dial("rotation", "Rotation", 0.0),
        dropdown("color", "Color", &["photo", "palette", "mono"], "photo"),
        slider("mix", "Mix", 0.0, 100.0, 1.0, 100.0),
    ],
};

#[derive(Clone, Copy)]
struct Tri {
    thick: bool,
    a: (f64, f64),
    b: (f64, f64),
    c: (f64, f64),
}

fn lerp2(p: (f64, f64), q: (f64, f64), t: f64) -> (f64, f64) {
    (p.0 + (q.0 - p.0) * t, p.1 + (q.1 - p.1) * t)
}

fn seg_dist(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (vx, vy) = (b.0 - a.0, b.1 - a.1);
    let (qx, qy) = (p.0 - a.0, p.1 - a.1);
    let t = ((qx * vx + qy * vy) / (vx * vx + vy * vy).max(1e-9)).clamp(0.0, 1.0);
    (qx - vx * t).hypot(qy - vy * t)
}

impl Effect for Penrose {
    fn meta(&self) -> &EffectMeta {
        &PENROSE_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = (img.width() as usize, img.height() as usize);
        let (wf, hf) = (w as f64, h as f64);
        let side = wf.min(hf);
        let phi = (1.0 + 5f64.sqrt()) / 2.0;
        let (cx, cy) = (wf / 2.0, hf / 2.0);
        let r = (wf.hypot(hf) / 2.0) * 1.1;
        let rot = p.num("rotation").to_radians();
        let mut tris: Vec<Tri> = (0..10)
            .map(|i| {
                let a1 = (2.0 * i as f64 - 1.0) * std::f64::consts::PI / 10.0 + rot;
                let a2 = (2.0 * i as f64 + 1.0) * std::f64::consts::PI / 10.0 + rot;
                let mut b = (cx + r * a1.cos(), cy + r * a1.sin());
                let mut c = (cx + r * a2.cos(), cy + r * a2.sin());
                if i % 2 == 0 {
                    std::mem::swap(&mut b, &mut c);
                }
                Tri {
                    thick: false,
                    a: (cx, cy),
                    b,
                    c,
                }
            })
            .collect();
        let target = side * (0.02 + 0.15 * pct(p, "size") as f64);
        let n = ((r / target).ln() / phi.ln()).ceil().clamp(1.0, 14.0) as usize;
        let inside = |t: &Tri| {
            let xs = [t.a.0, t.b.0, t.c.0];
            let ys = [t.a.1, t.b.1, t.c.1];
            let m = 2.0;
            xs.iter().cloned().fold(f64::MIN, f64::max) >= -m
                && xs.iter().cloned().fold(f64::MAX, f64::min) <= wf + m
                && ys.iter().cloned().fold(f64::MIN, f64::max) >= -m
                && ys.iter().cloned().fold(f64::MAX, f64::min) <= hf + m
        };
        for _ in 0..n {
            let mut next = Vec::with_capacity(tris.len() * 3);
            for t in &tris {
                if !t.thick {
                    let p = lerp2(t.a, t.b, 1.0 / phi);
                    next.push(Tri {
                        thick: false,
                        a: t.c,
                        b: p,
                        c: t.b,
                    });
                    next.push(Tri {
                        thick: true,
                        a: p,
                        b: t.c,
                        c: t.a,
                    });
                } else {
                    let q = lerp2(t.b, t.a, 1.0 / phi);
                    let rr = lerp2(t.b, t.c, 1.0 / phi);
                    next.push(Tri {
                        thick: true,
                        a: rr,
                        b: t.c,
                        c: t.a,
                    });
                    next.push(Tri {
                        thick: true,
                        a: q,
                        b: rr,
                        c: t.b,
                    });
                    next.push(Tri {
                        thick: false,
                        a: rr,
                        b: q,
                        c: t.a,
                    });
                }
            }
            next.retain(|t| inside(t));
            tris = next;
        }
        // Raster: rhomb colour (by the centre — the middle of base BC) and distance to the edges.
        let src = Src::new(img);
        let mode = p.text("color");
        let pal = ramp_colors(ctx.palette);
        let var = pct(p, "variation");
        let seed = ctx.seed;
        let mut col = vec![[0.0f32; 3]; w * h];
        let mut edge = vec![f32::MAX; w * h];
        // Which rhomb covers each pixel (only while taken apart or looked up).
        let track = crate::pieces::active(ctx);
        let mut tile = if track {
            vec![u32::MAX; w * h]
        } else {
            Vec::new()
        };
        let lw = side as f32 * (0.0005 + 0.006 * pct(p, "width"));
        for t in &tris {
            let f = |q: (f64, f64)| (q.0 as f32, q.1 as f32);
            let (a, b, c) = (f(t.a), f(t.b), f(t.c));
            let m = ((b.0 + c.0) * 0.5, (b.1 + c.1) * 0.5);
            // The tile key is taken in 1× pixels so a larger render keeps the same colours.
            let kq = 4.0 / ctx.scale;
            let key = hash2((m.0 * kq) as i32 as u32, (m.1 * kq) as i32 as u32, seed);
            let id = crate::pieces::pack((m.0 * kq) as i64, (m.1 * kq) as i64, 0);
            let ph = rgb3(src.sample(m.0, m.1));
            let base = if t.thick { 0.72 } else { 0.38 };
            let tt = (base + (key - 0.5) * var * 0.5).clamp(0.0, 1.0);
            let c0 = match mode {
                "photo" => ph.map(|v| (v * (0.8 + (key - 0.5) * var * 0.6)).min(1.0)),
                _ => tone(mode, &pal, ph, tt),
            };
            let x0 = (a.0.min(b.0).min(c.0).floor().max(0.0)) as usize;
            let x1 = (a.0.max(b.0).max(c.0).ceil().max(0.0) as usize).min(w);
            let y0 = (a.1.min(b.1).min(c.1).floor().max(0.0)) as usize;
            let y1 = (a.1.max(b.1).max(c.1).ceil().max(0.0) as usize).min(h);
            let cross = |p: (f32, f32), q: (f32, f32), r: (f32, f32)| {
                (q.0 - p.0) * (r.1 - p.1) - (q.1 - p.1) * (r.0 - p.0)
            };
            let area = cross(a, b, c);
            if area.abs() < 1e-6 {
                continue;
            }
            for y in y0..y1 {
                for x in x0..x1 {
                    let q = (x as f32 + 0.5, y as f32 + 0.5);
                    let (w0, w1, w2) = (cross(b, c, q), cross(c, a, q), cross(a, b, q));
                    let ins = if area > 0.0 {
                        w0 >= -1e-3 && w1 >= -1e-3 && w2 >= -1e-3
                    } else {
                        w0 <= 1e-3 && w1 <= 1e-3 && w2 <= 1e-3
                    };
                    let i = y * w + x;
                    let d = seg_dist(q, c, a).min(seg_dist(q, a, b));
                    if d < edge[i] {
                        edge[i] = d;
                    }
                    if ins {
                        col[i] = c0;
                        if track {
                            tile[i] = id;
                        }
                    }
                }
            }
        }
        let grout = tone(mode, &pal, [0.1; 3], 0.06);
        let mix = pct(p, "mix");
        let base = render(img, |x, y| {
            let i = y as usize * w + x as usize;
            let l = 1.0 - smoothstep(lw * 0.5, lw * 0.5 + 1.0, edge[i]);
            let c = mix3(col[i], grout, l);
            mix3(rgb3(src.at(x as i32, y as i32)), c, mix)
        });
        crate::pieces::finish(img, base, ctx, |x, y| {
            let t = tile[y as usize * w + x as usize];
            (t != u32::MAX).then_some(t)
        })
    }
}

// ---------- Isometric cubes ----------

pub struct IsoCubes;

static CUBES_META: EffectMeta = EffectMeta {
    id: "isometric-cubes",
    name: "Isometric Cubes",
    category: Category::Generate,
    description: "Tumbling-block cubes in isometric view with lit, mid and shadow faces; some can flip into hollow corners.",
    features: PAL,
    controls: &[
        slider("size", "Cube Size", 0.0, 100.0, 1.0, 30.0),
        slider("depth", "Shading", 0.0, 100.0, 1.0, 60.0),
        slider("outline", "Outline", 0.0, 100.0, 1.0, 20.0),
        slider("flip", "Flip", 0.0, 100.0, 1.0, 0.0),
        slider("gaps", "Gaps", 0.0, 100.0, 1.0, 0.0),
        dropdown("color", "Color", &["photo", "palette", "mono"], "photo"),
        slider("mix", "Mix", 0.0, 100.0, 1.0, 100.0),
    ],
};

impl Effect for IsoCubes {
    fn meta(&self) -> &EffectMeta {
        &CUBES_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let side = img.width().min(img.height()) as f32;
        let a = side * (0.03 + 0.2 * pct(p, "size"));
        let depth = pct(p, "depth");
        let ow = a * 0.03 * pct(p, "outline");
        let flip = pct(p, "flip");
        let gaps = pct(p, "gaps");
        let mode = p.text("color");
        let mix = pct(p, "mix");
        let pal = ramp_colors(ctx.palette);
        let src = Src::new(img);
        let seed = ctx.seed;
        let s3 = 3f32.sqrt() * 0.5;
        let base = render(img, |x, y| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let ph = rgb3(src.at(x as i32, y as i32));
            let (cx, cy, row, col, e) = hex_center(px, py, a);
            let (hx, hy) = (col as i32 as u32, row as i32 as u32);
            if hash2(hx, hy, seed ^ 0x6A) < gaps {
                return mix3(ph, tone(mode, &pal, ph.map(|c| c * 0.3), 0.04), mix);
            }
            let inv = hash2(hx, hy, seed ^ 0x1F) < flip;
            let (dx, dy) = (px - cx, py - cy);
            let ang = dy.atan2(dx).to_degrees();
            // Edges from the central vertex: a convex cube — up-left, up-right, down;
            // a concave corner — the opposite.
            let (spokes, face): ([(f32, f32); 3], usize) = if !inv {
                let f = if (-150.0..-30.0).contains(&ang) {
                    0
                } else if (-30.0..90.0).contains(&ang) {
                    2
                } else {
                    1
                };
                ([(-s3, -0.5), (s3, -0.5), (0.0, 1.0)], f)
            } else {
                let f = if (30.0..150.0).contains(&ang) {
                    0
                } else if (-90.0..30.0).contains(&ang) {
                    2
                } else {
                    1
                };
                ([(-s3, 0.5), (s3, 0.5), (0.0, -1.0)], f)
            };
            let shade = [
                0.62 + 0.33 * depth,
                0.62 - 0.05 * depth,
                0.62 - 0.42 * depth,
            ][face];
            let base = match mode {
                "photo" => rgb3(src.sample(cx, cy)),
                _ => tone(mode, &pal, ph, 0.35 + 0.5 * hash2(hx, hy, seed)),
            };
            let mut c = base.map(|v| (v * shade * 1.25).min(1.0));
            if ow > 0.0 {
                let mut d = e * 0.5;
                for (sx, sy) in spokes {
                    if dx * sx + dy * sy > 0.0 {
                        d = d.min((dx * sy - dy * sx).abs());
                    }
                }
                let l = 1.0 - smoothstep(ow * 0.5, ow * 0.5 + 1.0, d);
                c = mix3(c, base.map(|v| v * 0.15), l);
            }
            mix3(ph, c, mix)
        });
        crate::pieces::finish(img, base, ctx, |x, y| {
            let (_, _, row, col, _) = hex_center(x as f32 + 0.5, y as f32 + 0.5, a);
            let (hx, hy) = (col as i32 as u32, row as i32 as u32);
            (hash2(hx, hy, seed ^ 0x6A) >= gaps).then_some(crate::pieces::pack(col, row, 0))
        })
    }
}

// ---------- Chladni figures ----------

pub struct Chladni;

static CHLADNI_META: EffectMeta = EffectMeta {
    id: "chladni-figures",
    name: "Chladni Figures",
    category: Category::Generate,
    description: "Sand gathers on the still lines of a vibrating plate, drawing symmetric nodal figures for two mode numbers.",
    features: PAL,
    controls: &[
        slider("n", "Mode N", 1.0, 12.0, 1.0, 3.0),
        slider("m", "Mode M", 1.0, 12.0, 1.0, 5.0),
        dropdown("symmetry", "Symmetry", &["minus", "plus"], "minus"),
        slider("width", "Line Width", 0.0, 100.0, 1.0, 30.0),
        slider("sand", "Sand", 0.0, 100.0, 1.0, 60.0),
        dropdown("color", "Color", &["palette", "photo", "mono"], "mono"),
        slider("mix", "Mix", 0.0, 100.0, 1.0, 100.0),
    ],
};

impl Effect for Chladni {
    fn meta(&self) -> &EffectMeta {
        &CHLADNI_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (wf, hf) = (img.width() as f32, img.height() as f32);
        let side = wf.min(hf);
        let (n, m) = (p.num("n") as f32, p.num("m") as f32);
        let sign = if p.text("symmetry") == "plus" {
            1.0
        } else {
            -1.0
        };
        let lw = 0.01 + 0.1 * pct(p, "width");
        let sand = pct(p, "sand");
        let mode = p.text("color");
        let mix = pct(p, "mix");
        let pal = ramp_colors(ctx.palette);
        let src = Src::new(img);
        let seed = ctx.seed;
        let pi = std::f32::consts::PI;
        render(img, |x, y| {
            let u = (x as f32 + 0.5 - (wf - side) * 0.5) / side;
            let v = (y as f32 + 0.5 - (hf - side) * 0.5) / side;
            let f = (n * pi * u).cos() * (m * pi * v).cos()
                + sign * (m * pi * u).cos() * (n * pi * v).cos();
            let s = (-(f / lw).powi(2)).exp();
            let grain = if hash2(x, y, seed) < s * (0.3 + sand * 0.7) {
                0.6 + 0.4 * hash2(x, y, seed ^ 5)
            } else {
                0.0
            };
            let k = (s * (1.0 - sand * 0.6)).max(grain);
            let ph = rgb3(src.at(x as i32, y as i32));
            let plate = 0.08 + 0.05 * gauss(x, y, seed ^ 9);
            mix3(ph, tone(mode, &pal, ph, plate + (0.95 - plate) * k), mix)
        })
    }
}

// ---------- Phyllotaxis ----------

pub struct Phyllotaxis;

static PHYLLO_META: EffectMeta = EffectMeta {
    id: "phyllotaxis",
    name: "Phyllotaxis",
    category: Category::Generate,
    description: "Seeds packed like a sunflower head: each one turned by the golden angle, coloured from the photo or palette.",
    features: PAL,
    controls: &[
        slider("count", "Count", 0.0, 100.0, 1.0, 45.0).within(0.0, 5000.0),
        slider("angle", "Divergence Angle", 130.0, 145.0, 0.01, 137.51),
        slider("dot", "Dot Size", 0.0, 100.0, 1.0, 70.0).within(0.0, 1000.0),
        slider("spread", "Spread", 0.0, 100.0, 1.0, 70.0),
        dropdown("shape", "Shape", &["dots", "petals", "squares"], "dots"),
        dropdown("color", "Color", &["photo", "palette", "mono"], "photo"),
        dropdown(
            "background",
            "Background",
            &["dark", "photo", "light"],
            "dark",
        ),
    ],
};

impl Effect for Phyllotaxis {
    fn meta(&self) -> &EffectMeta {
        &PHYLLO_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = (img.width() as usize, img.height() as usize);
        let (wf, hf) = (w as f32, h as f32);
        let src = Src::new(img);
        let n = (100.0 + pct(p, "count").powf(1.5) * 4900.0) as usize;
        let ang = (p.num("angle") as f32).to_radians();
        let reach = (0.25 + 0.75 * pct(p, "spread")) * 0.5 * wf.hypot(hf);
        let c = reach / (n as f32).sqrt();
        let dot = 0.15 + 0.85 * pct(p, "dot");
        let shape = p.text("shape");
        let mode = p.text("color");
        let pal = ramp_colors(ctx.palette);
        let bg = p.text("background");
        let mut buf: Vec<[f32; 3]> = (0..w * h)
            .map(|i| backdrop(bg, rgb3(src.at((i % w) as i32, (i / w) as i32))))
            .collect();
        let track = crate::pieces::active(ctx);
        let mut owner = if track {
            vec![u32::MAX; w * h]
        } else {
            Vec::new()
        };
        let (cx, cy) = (wf / 2.0, hf / 2.0);
        // From outer to inner — the centre lands on top.
        for i in (0..n).rev() {
            let r = c * (i as f32 + 0.5).sqrt();
            let th = i as f32 * ang;
            let (dx, dy) = (th.cos(), th.sin());
            let (ox, oy) = (cx + dx * r, cy + dy * r);
            let k = (i as f32 / n as f32).sqrt();
            let rad = c * 0.88 * dot * (0.6 + 0.4 * k);
            let ext = rad * if shape == "petals" { 1.8 } else { 1.5 };
            if ox + ext < 0.0 || oy + ext < 0.0 || ox - ext > wf || oy - ext > hf {
                continue;
            }
            let ph = rgb3(src.sample(ox, oy));
            let col = match mode {
                "photo" => ph,
                _ => tone(mode, &pal, ph, 0.25 + 0.7 * (1.0 - k)),
            };
            let x0 = (ox - ext).floor().max(0.0) as usize;
            let x1 = ((ox + ext).ceil().max(0.0) as usize).min(w);
            let y0 = (oy - ext).floor().max(0.0) as usize;
            let y1 = ((oy + ext).ceil().max(0.0) as usize).min(h);
            for y in y0..y1 {
                for x in x0..x1 {
                    let (qx, qy) = (x as f32 + 0.5 - ox, y as f32 + 0.5 - oy);
                    // Coordinates along the radius and across it.
                    let (ra, ta) = (qx * dx + qy * dy, -qx * dy + qy * dx);
                    let d = match shape {
                        "petals" => ((ra / 1.7).powi(2) + ta * ta).sqrt(),
                        "squares" => ra.abs().max(ta.abs()) * 1.12,
                        _ => ra.hypot(ta),
                    };
                    let a = 1.0 - smoothstep(rad - 0.8, rad + 0.4, d);
                    if a > 0.0 {
                        // Light volume: lighter towards the seed centre.
                        let lit = 1.0 + 0.18 * (1.0 - d / rad).max(0.0);
                        let o = &mut buf[y * w + x];
                        *o = mix3(*o, col.map(|v| (v * lit).min(1.0)), a);
                        if track && a > 0.5 {
                            owner[y * w + x] = i as u32;
                        }
                    }
                }
            }
        }
        let base = render(img, |x, y| buf[y as usize * w + x as usize]);
        // Each seed can be taken apart; where one left, the background shows.
        crate::pieces::finish_with(
            base,
            ctx,
            |x, y| {
                let o = owner[y as usize * w + x as usize];
                (o != u32::MAX).then_some(o)
            },
            |x, y| {
                let s = src.at(x as i32, y as i32);
                crate::pieces::rgba(backdrop(bg, rgb3(s)), img.get_pixel(x, y)[3])
            },
        )
    }
}

// ---------- Light ribbons ----------

pub struct LightRibbons;

static RIBBONS_META: EffectMeta = EffectMeta {
    id: "light-ribbons",
    name: "Light Ribbons",
    category: Category::Generate,
    description: "Glowing silk ribbons wave and twist across the frame, catching light where they turn edge-on.",
    features: PAL,
    controls: &[
        slider("ribbons", "Ribbons", 1.0, 8.0, 1.0, 3.0),
        slider("width", "Width", 0.0, 100.0, 1.0, 40.0),
        slider("waviness", "Waviness", 0.0, 100.0, 1.0, 50.0),
        slider("glow", "Glow", 0.0, 100.0, 1.0, 50.0),
        dropdown(
            "color",
            "Color",
            &["rainbow", "palette", "photo"],
            "rainbow",
        ),
        dropdown(
            "background",
            "Background",
            &["dimmed", "black", "photo"],
            "dimmed",
        ),
        slider("speed", "Speed", -5.0, 6.0, 1.0, 1.0),
    ],
};

impl Effect for LightRibbons {
    fn meta(&self) -> &EffectMeta {
        &RIBBONS_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (wf, hf) = (img.width() as f32, img.height() as f32);
        let side = wf.min(hf);
        let src = Src::new(img);
        let nr = p.num("ribbons").clamp(1.0, 8.0) as u32;
        let width = side * (0.01 + 0.08 * pct(p, "width"));
        let wav = pct(p, "waviness");
        let glow = pct(p, "glow");
        let t = TAU * ctx.phase * speed_of(p);
        let seed = ctx.seed;
        let mode = p.text("color");
        let bg = p.text("background");
        let pal = ramp_colors(ctx.palette);
        // (base, amplitude, frequencies ×3, phases ×3, colour shift).
        let rib: Vec<[f32; 9]> = (0..nr)
            .map(|k| {
                let r = |c| crate::motion::rnd(k, c, seed);
                [
                    hf * (0.2 + 0.6 * r(0)),
                    hf * 0.2 * (0.2 + wav) * (0.5 + r(1)),
                    TAU * (0.6 + 1.4 * r(2)) / wf,
                    TAU * (1.5 + 2.0 * r(3)) / wf,
                    TAU * (0.8 + 1.6 * r(4)) / wf,
                    r(5) * TAU,
                    r(6) * TAU,
                    r(7) * TAU,
                    r(8),
                ]
            })
            .collect();
        render(img, |x, y| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let ph = rgb3(src.at(x as i32, y as i32));
            let mut add = [0.0f32; 3];
            for q in &rib {
                let yc = q[0]
                    + q[1] * (px * q[2] + q[5] + t).sin()
                    + q[1] * 0.4 * (px * q[3] + q[6] - 2.0 * t).sin();
                let tw = (px * q[4] + q[7] + t).sin();
                let half = width * (0.12 + 0.88 * tw.abs());
                let d = (py - yc).abs();
                let inside = 1.0 - smoothstep(half - 0.8, half + 0.8, d);
                let e = (d / half).min(1.0);
                // Edge-on to the viewer — a bright stripe; face-on — softer with a sheen near the edges.
                let bright = 0.35 + 0.65 * (1.0 - tw.abs()).powi(2) + 0.35 * e.powi(4);
                let g = (-(d - half).max(0.0) / (side * (0.005 + 0.04 * glow))).exp() * glow * 0.45;
                let u = (px / wf + q[8]).fract();
                let col = match mode {
                    "palette" => ramp(&pal, 0.35 + 0.65 * (0.5 + 0.5 * (u * TAU).sin())),
                    "photo" => {
                        let s = rgb3(src.sample(px, yc));
                        s.map(|c| (c * 1.3 + 0.1).min(1.0))
                    }
                    _ => thin_film(u * 0.9 + 0.1).map(|c| c * 0.8 + 0.2),
                };
                for j in 0..3 {
                    add[j] += col[j] * (inside * bright + g);
                }
            }
            screen(backdrop(bg, ph), add.map(|v| v.min(1.0)))
        })
    }
}

// ---------- Particle flow ----------

pub struct ParticleFlow;

static FLOW_META: EffectMeta = EffectMeta {
    id: "particle-flow",
    name: "Particle Flow",
    category: Category::Generate,
    description: "Thousands of particles trace a swirling flow field that can follow the photo's contours; dashes run along the lines.",
    features: PAL,
    controls: &[
        slider("particles", "Particles", 0.0, 100.0, 1.0, 50.0).within(0.0, 400.0),
        slider("length", "Length", 0.0, 100.0, 1.0, 50.0).within(0.0, 600.0),
        slider("scale", "Scale", 0.0, 100.0, 1.0, 40.0),
        slider("follow", "Follow Photo", 0.0, 100.0, 1.0, 30.0),
        slider("width", "Line Width", 0.0, 100.0, 1.0, 20.0).within(0.0, 400.0),
        dropdown("color", "Color", &["photo", "palette", "mono"], "photo"),
        dropdown(
            "background",
            "Background",
            &["dark", "photo", "light"],
            "dark",
        ),
        slider("speed", "Speed", -5.0, 6.0, 1.0, 1.0),
    ],
};

/// A segment of colour `paint` = [r, g, b, alpha].
struct Seg {
    a: (f32, f32),
    b: (f32, f32),
    paint: [f32; 4],
}

/// The rows a segment of radius `r` touches.
fn seg_rows(sg: &Seg, h: usize, r: f32) -> (usize, usize) {
    let y0 = (sg.a.1.min(sg.b.1) - r - 1.0).max(0.0) as usize;
    let y1 = ((sg.a.1.max(sg.b.1) + r + 1.0).max(0.0) as usize).min(h - 1);
    (y0, y1)
}

/// The part of a segment in rows `row0…` of the accumulation buffer (rgb·a, a); `acc` holds
/// those rows only.
fn stamp_rows(acc: &mut [[f32; 4]], w: usize, h: usize, row0: usize, sg: &Seg, r: f32) {
    let (a, b) = (sg.a, sg.b);
    let (col, alpha) = ([sg.paint[0], sg.paint[1], sg.paint[2]], sg.paint[3]);
    let x0 = (a.0.min(b.0) - r - 1.0).max(0.0) as usize;
    let x1 = ((a.0.max(b.0) + r + 1.0).max(0.0) as usize).min(w - 1);
    let (y0, y1) = seg_rows(sg, h, r);
    let row1 = row0 + acc.len() / w;
    for y in y0.max(row0)..=y1.min(row1.saturating_sub(1)) {
        for x in x0..=x1 {
            let d = seg_dist((x as f32 + 0.5, y as f32 + 0.5), a, b);
            let v = (1.0 - smoothstep(r * 0.3, r, d)) * alpha;
            if v > 0.0 {
                let o = &mut acc[(y - row0) * w + x];
                o[0] += col[0] * v;
                o[1] += col[1] * v;
                o[2] += col[2] * v;
                o[3] += v;
            }
        }
    }
}

/// All segments, in order, into the accumulation buffer. Bands of rows run in parallel, each
/// taking the segments that reach it in their order: every pixel adds up the same numbers in
/// the same order as one segment after another would.
fn stamp_all(acc: &mut [[f32; 4]], w: usize, h: usize, segs: &[Seg], r: f32) {
    const BAND: usize = 16;
    let mut buckets: Vec<Vec<u32>> = vec![Vec::new(); h.div_ceil(BAND)];
    for (k, sg) in segs.iter().enumerate() {
        let (y0, y1) = seg_rows(sg, h, r);
        for b in &mut buckets[y0 / BAND..=y1 / BAND] {
            b.push(k as u32);
        }
    }
    acc.par_chunks_mut(BAND * w)
        .zip(buckets.par_iter())
        .enumerate()
        .for_each(|(bi, (rows, idx))| {
            for &k in idx {
                stamp_rows(rows, w, h, bi * BAND, &segs[k as usize], r);
            }
        });
}

impl Effect for ParticleFlow {
    fn meta(&self) -> &EffectMeta {
        &FLOW_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = (img.width() as usize, img.height() as usize);
        let (wf, hf) = (w as f32, h as f32);
        let side = wf.min(hf);
        let src = Src::new(img);
        let seed = ctx.seed;
        let sc = 1.0 + 6.0 * pct(p, "scale");
        let follow = pct(p, "follow");
        let l = blur1(&luma_of(&src), w, h, side * 0.01);
        let g = gradient(&l, w, h);
        let gmax = g.iter().map(|&(a, b)| a.hypot(b)).fold(1e-4f32, f32::max);
        let field = Field::<2>::new(w as u32, h as u32, (side / 120.0).max(1.0), |x, y| {
            // Noise curl: divergence-free swirls.
            let e = 0.01;
            let (u, v) = (x / side * sc, y / side * sc);
            let n = |a: f32, b: f32| fbm(a, b, seed, 3);
            let (mut vx, mut vy) = (
                (n(u, v + e) - n(u, v - e)) / (2.0 * e),
                -(n(u + e, v) - n(u - e, v)) / (2.0 * e),
            );
            let m = vx.hypot(vy).max(1e-5);
            vx /= m;
            vy /= m;
            if follow > 0.0 {
                // Along the photo contours: perpendicular to the gradient.
                let (xi, yi) = ((x as usize).min(w - 1), (y as usize).min(h - 1));
                let (gx, gy) = g[yi * w + xi];
                let k = (gx.hypot(gy) / gmax).sqrt() * follow;
                let gm = gx.hypot(gy).max(1e-6);
                vx = vx * (1.0 - k) + (-gy / gm) * k;
                vy = vy * (1.0 - k) + (gx / gm) * k;
            }
            [vx, vy]
        });
        let n = (200.0 + pct(p, "particles").powf(1.3) * 5000.0) as usize;
        let steps = (10.0 + pct(p, "length") * 190.0) as usize;
        let st = side * 0.003;
        let r = (side * (0.0006 + 0.004 * pct(p, "width")) + ctx.px(0.5)).max(ctx.px(0.1));
        let t = ctx.phase * speed_of(p);
        let mode = p.text("color");
        let pal = ramp_colors(ctx.palette);
        let mut rng = Rng::new(seed ^ 0xF10);
        let mut segs = Vec::with_capacity(n * steps);
        for i in 0..n {
            let (mut x, mut y) = (rng.f() * wf, rng.f() * hf);
            let ph = rgb3(src.sample(x, y));
            let col = match mode {
                "photo" => ph.map(|c| (c * 1.2 + 0.05).min(1.0)),
                _ => tone(mode, &pal, ph, 0.45 + 0.55 * hash2(i as u32, 1, seed)),
            };
            let off = rng.f();
            for s in 0..steps {
                let [vx, vy] = field.at(x, y);
                let (nx, ny) = (x + vx * st, y + vy * st);
                if nx < 0.0 || ny < 0.0 || nx >= wf || ny >= hf {
                    break;
                }
                // Dashes running along the line; a whole number of periods per loop.
                let dash = 0.5 + 0.5 * (TAU * (s as f32 / 14.0 + off - t)).cos();
                let fade = (1.0 - s as f32 / steps as f32).sqrt();
                let alpha = (0.2 + 0.8 * dash) * fade * 0.6;
                segs.push(Seg {
                    a: (x, y),
                    b: (nx, ny),
                    paint: [col[0], col[1], col[2], alpha],
                });
                (x, y) = (nx, ny);
            }
        }
        let mut acc = vec![[0.0f32; 4]; w * h];
        stamp_all(&mut acc, w, h, &segs, r);
        let bg = p.text("background");
        render(img, |x, y| {
            let i = y as usize * w + x as usize;
            let a = acc[i];
            let base = backdrop(bg, rgb3(src.at(x as i32, y as i32)));
            if a[3] <= 0.0 {
                return base;
            }
            let c = [a[0] / a[3], a[1] / a[3], a[2] / a[3]];
            mix3(base, c, a[3].min(1.0))
        })
    }
}

// ---------- Liquid onyx ----------

pub struct LiquidOnyx;

static ONYX_META: EffectMeta = EffectMeta {
    id: "liquid-onyx",
    name: "Liquid Onyx",
    category: Category::Generate,
    description: "Polished banded stone: onyx, agate or malachite layers swirl through a warped field and slowly flow.",
    features: PAL,
    controls: &[
        dropdown(
            "stone",
            "Stone",
            &["onyx", "agate", "malachite", "palette"],
            "onyx",
        ),
        slider("bands", "Bands", 0.0, 100.0, 1.0, 50.0),
        slider("warp", "Warp", 0.0, 100.0, 1.0, 50.0),
        slider("scale", "Scale", 0.0, 100.0, 1.0, 40.0),
        slider("sharpness", "Sharpness", 0.0, 100.0, 1.0, 50.0),
        slider("influence", "Photo Influence", 0.0, 100.0, 1.0, 30.0),
        slider("mix", "Mix", 0.0, 100.0, 1.0, 100.0),
        slider("speed", "Speed", -5.0, 6.0, 1.0, 1.0),
    ],
};

pub(super) fn stones(name: &str, pal: &gc_palette::Palette) -> Vec<[f32; 3]> {
    match name {
        "agate" => vec![
            [0.3, 0.1, 0.05],
            [0.8, 0.4, 0.12],
            [0.95, 0.88, 0.74],
            [0.55, 0.62, 0.72],
        ],
        "malachite" => vec![[0.01, 0.15, 0.09], [0.05, 0.42, 0.24], [0.4, 0.82, 0.58]],
        "palette" => ramp_colors(pal),
        _ => vec![[0.03, 0.03, 0.035], [0.3, 0.3, 0.31], [0.93, 0.92, 0.9]],
    }
}

impl Effect for LiquidOnyx {
    fn meta(&self) -> &EffectMeta {
        &ONYX_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = (img.width() as usize, img.height() as usize);
        let side = w.min(h) as f32;
        let src = Src::new(img);
        let lum = blur1(&luma_of(&src), w, h, side * 0.02);
        let sc = 1.0 + 5.0 * pct(p, "scale");
        let warp = 0.5 + 4.0 * pct(p, "warp");
        let infl = pct(p, "influence");
        let a = TAU * ctx.phase * speed_of(p);
        // Moving in a circle through noise space — the loop closes.
        let (ox, oy) = (a.cos() * 0.6, a.sin() * 0.6);
        let seed = ctx.seed;
        let field = Field::<1>::new(w as u32, h as u32, (side / 400.0).max(1.0), |x, y| {
            let (u, v) = (x / side * sc, y / side * sc);
            let q1 = fbm(u + ox, v + oy, seed, 4);
            let q2 = fbm(u + 5.2 - oy * 0.5, v + 1.3 + ox * 0.5, seed ^ 1, 4);
            let r1 = fbm(u + warp * q1 + 1.7, v + warp * q2 + 9.2, seed ^ 2, 4);
            let l = sample1(&lum, w, h, x, y);
            [r1 + (l - 0.5) * infl * 0.6]
        });
        let bands = 2.0 + 14.0 * pct(p, "bands");
        let sh = 0.5 * (1.0 - pct(p, "sharpness")) + 0.02;
        let stones: Vec<[f32; 3]> = stones(p.text("stone"), ctx.palette);
        let mix = pct(p, "mix");
        render(img, |x, y| {
            let v = field.at(x as f32 + 0.5, y as f32 + 0.5)[0];
            let s = v * bands;
            let band = 0.5 + 0.5 * (s * TAU).sin();
            let b = smoothstep(0.5 - sh, 0.5 + sh, band);
            let layer = (s * 0.5).rem_euclid(1.0);
            let t = (b * 0.75 + layer * 0.25).clamp(0.0, 1.0);
            let mut c = ramp(&stones, t);
            // Polish: a soft sheen on top.
            let gl = 0.06 * (1.0 - y as f32 / h as f32);
            c = c.map(|k| (k + gl).min(1.0));
            mix3(rgb3(src.at(x as i32, y as i32)), c, mix)
        })
    }
}

// ---------- Leaf venation ----------

pub struct Venation;

static VEIN_META: EffectMeta = EffectMeta {
    id: "venation",
    name: "Leaf Venation",
    category: Category::Generate,
    description: "Veins grow toward scattered growth hormones and thicken toward the stem, like a real leaf or a river delta.",
    features: PAL,
    controls: &[
        dropdown("shape", "Shape", &["leaf", "frame", "circle"], "leaf"),
        slider("density", "Density", 0.0, 100.0, 1.0, 50.0).within(0.0, 800.0),
        slider("time", "Time", 0.0, 100.0, 1.0, 70.0).within(0.0, 1000.0),
        slider("thickness", "Thickness", 0.0, 100.0, 1.0, 40.0),
        slider("influence", "Photo Influence", 0.0, 100.0, 1.0, 40.0),
        dropdown("color", "Color", &["palette", "photo", "mono"], "palette"),
        dropdown(
            "background",
            "Background",
            &["dark", "photo", "light"],
            "dark",
        ),
    ],
};

impl Effect for Venation {
    fn meta(&self) -> &EffectMeta {
        &VEIN_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = (img.width() as usize, img.height() as usize);
        let (wf, hf) = (w as f32, h as f32);
        let side = wf.min(hf);
        let src = Src::new(img);
        let lum = blur1(&luma_of(&src), w, h, side * 0.01);
        let shape = p.text("shape");
        let (cx, cy) = (wf / 2.0, hf / 2.0);
        // The leaf blade: tip at the top, stalk at the bottom.
        let (lw, lh) = (side * 0.36, hf * 0.46);
        let inside = |x: f32, y: f32| -> bool {
            match shape {
                "frame" => x > 2.0 && y > 2.0 && x < wf - 2.0 && y < hf - 2.0,
                "circle" => (x - cx).hypot(y - cy) < side * 0.46,
                _ => {
                    let v = (y - cy) / lh;
                    if v.abs() >= 1.0 {
                        return false;
                    }
                    let half = lw * (1.0 - v * v).powf(0.8) * (1.0 + 0.25 * v);
                    (x - cx).abs() < half
                }
            }
        };
        let root = match shape {
            "frame" => (cx, hf - 2.0),
            "circle" => (cx, cy),
            _ => (cx, cy + lh * 0.98),
        };
        let infl = pct(p, "influence");
        let mut rng = Rng::new(ctx.seed ^ 0x7E1);
        let ns = (300.0 + pct(p, "density") * 2700.0) as usize;
        let mut sources: Vec<(f32, f32)> = Vec::with_capacity(ns);
        let mut tries = 0;
        while sources.len() < ns && tries < ns * 40 {
            tries += 1;
            let (x, y) = (rng.f() * wf, rng.f() * hf);
            if !inside(x, y) {
                continue;
            }
            let l = lum[(y as usize).min(h - 1) * w + (x as usize).min(w - 1)];
            if rng.f() < 1.0 - infl + infl * l {
                sources.push((x, y));
            }
        }
        let dk = side * 0.012;
        let di = side * 0.09;
        let step = side * 0.006;
        let (gw, gh) = ((wf / di).ceil() as usize + 1, (hf / di).ceil() as usize + 1);
        let cell = |q: (f32, f32)| {
            ((q.1 / di).clamp(0.0, (gh - 1) as f32) as usize) * gw
                + (q.0 / di).clamp(0.0, (gw - 1) as f32) as usize
        };
        let mut nodes: Vec<(f32, f32)> = vec![root];
        let mut parent: Vec<usize> = vec![usize::MAX];
        let mut grid: Vec<Vec<u32>> = vec![Vec::new(); gw * gh];
        grid[cell(root)].push(0);
        let iters = (20.0 + pct(p, "time") * 420.0) as usize;
        let mut grown = false;
        for _ in 0..iters {
            if sources.is_empty() || nodes.len() > 30000 {
                break;
            }
            // The nearest node for each source (within the influence radius).
            let near: Vec<Option<(u32, f32)>> = sources
                .par_iter()
                .map(|&s| {
                    let (gx, gy) = ((s.0 / di) as i64, (s.1 / di) as i64);
                    let mut best: Option<(u32, f32)> = None;
                    for yy in gy - 1..=gy + 1 {
                        for xx in gx - 1..=gx + 1 {
                            if xx < 0 || yy < 0 || xx >= gw as i64 || yy >= gh as i64 {
                                continue;
                            }
                            for &j in &grid[yy as usize * gw + xx as usize] {
                                let q = nodes[j as usize];
                                let d = (q.0 - s.0).hypot(q.1 - s.1);
                                if d < di && best.is_none_or(|b| d < b.1) {
                                    best = Some((j, d));
                                }
                            }
                        }
                    }
                    best
                })
                .collect();
            let mut pull: std::collections::HashMap<u32, (f32, f32)> =
                std::collections::HashMap::new();
            let mut keep = Vec::with_capacity(sources.len());
            for (s, nb) in sources.iter().zip(&near) {
                match nb {
                    Some((_, d)) if *d < dk => {}
                    Some((j, d)) => {
                        let q = nodes[*j as usize];
                        let e = pull.entry(*j).or_insert((0.0, 0.0));
                        e.0 += (s.0 - q.0) / d;
                        e.1 += (s.1 - q.1) / d;
                        keep.push(*s);
                    }
                    None => keep.push(*s),
                }
            }
            sources = keep;
            if pull.is_empty() && !grown {
                // Nothing attracts: the root is still far — grow towards the nearest source.
                if let Some(&s) = sources.iter().min_by(|a, b| {
                    let da = (a.0 - root.0).hypot(a.1 - root.1);
                    let db = (b.0 - root.0).hypot(b.1 - root.1);
                    da.total_cmp(&db)
                }) {
                    let last = nodes.len() - 1;
                    let q = nodes[last];
                    let d = (s.0 - q.0).hypot(s.1 - q.1).max(1e-3);
                    let nq = (q.0 + (s.0 - q.0) / d * step, q.1 + (s.1 - q.1) / d * step);
                    grid[cell(nq)].push(nodes.len() as u32);
                    nodes.push(nq);
                    parent.push(last);
                    continue;
                }
                break;
            }
            if pull.is_empty() {
                break;
            }
            grown = true;
            let mut keys: Vec<u32> = pull.keys().copied().collect();
            keys.sort_unstable();
            for j in keys {
                let (sx, sy) = pull[&j];
                let m = sx.hypot(sy);
                if m < 1e-4 {
                    continue;
                }
                let q = nodes[j as usize];
                let nq = (q.0 + sx / m * step, q.1 + sy / m * step);
                grid[cell(nq)].push(nodes.len() as u32);
                nodes.push(nq);
                parent.push(j as usize);
            }
        }
        // Pipe model: thickness grows with the number of tips below the node.
        let mut cnt = vec![1.0f32; nodes.len()];
        for i in (1..nodes.len()).rev() {
            let pi = parent[i];
            cnt[pi] += cnt[i];
        }
        let r0 = side * 0.0005 * (0.4 + 1.6 * pct(p, "thickness")) + ctx.px(0.35);
        let mut cov = vec![0.0f32; w * h];
        for i in 1..nodes.len() {
            let r = (r0 * cnt[i].powf(0.42)).min(side * 0.02);
            stamp_segment(&mut cov, w, h, nodes[parent[i]], nodes[i], r, 1.0);
        }
        let mode = p.text("color");
        let bg = p.text("background");
        let pal = ramp_colors(ctx.palette);
        let leaf = shape == "leaf";
        render(img, |x, y| {
            let i = y as usize * w + x as usize;
            let ph = rgb3(src.at(x as i32, y as i32));
            let mut base = backdrop(bg, ph);
            if leaf && inside(x as f32 + 0.5, y as f32 + 0.5) {
                base = mix3(base, tone(mode, &pal, ph, 0.3), 0.55);
            }
            mix3(base, tone(mode, &pal, ph, 0.92), cov[i].min(1.0))
        })
    }
}

// ---------- Holographic grid ----------

pub struct HoloGrid;

static HOLO_META: EffectMeta = EffectMeta {
    id: "holographic-grid",
    name: "Holographic Grid",
    category: Category::Generate,
    description: "A glowing perspective grid rolls toward you under the horizon, with iridescent lines and a hologram sheen above.",
    features: Features::NONE,
    controls: &[
        slider("horizon", "Horizon", 0.0, 100.0, 1.0, 50.0),
        slider("density", "Grid Density", 0.0, 100.0, 1.0, 45.0),
        slider("glow", "Glow", 0.0, 100.0, 1.0, 50.0),
        slider("iridescence", "Iridescence", 0.0, 100.0, 1.0, 60.0),
        dropdown("background", "Background", &["photo", "dark"], "photo"),
        slider("speed", "Speed", -5.0, 6.0, 1.0, 1.0),
    ],
};

impl Effect for HoloGrid {
    fn meta(&self) -> &EffectMeta {
        &HOLO_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (wf, hf) = (img.width() as f32, img.height() as f32);
        let side = wf.min(hf);
        let src = Src::new(img);
        let yh = hf * (0.2 + 0.6 * pct(p, "horizon"));
        let foc = side * 0.8;
        let cell = 0.25 + 1.5 * (1.0 - pct(p, "density"));
        let glow = pct(p, "glow");
        let iri = pct(p, "iridescence");
        let t = ctx.phase * speed_of(p);
        let wob = (TAU * t).sin() * 0.2;
        let dark = p.text("background") == "dark";
        let lw = side * 0.0012 * (1.0 + glow);
        let base = [0.2, 0.9, 1.0];
        let alt = [1.0, 0.25, 0.85];
        render(img, |x, y| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let ph = rgb3(src.at(x as i32, y as i32));
            let horizon_glow = (-(py - yh).abs() / (side * 0.012)).exp() * (0.4 + glow * 0.6);
            if py <= yh {
                let mut c = if dark {
                    mix3([0.05, 0.0, 0.12], [0.0, 0.0, 0.02], py / yh)
                } else {
                    ph
                };
                // Hologram film: rainbow bands and lines.
                let sheen = thin_film(px / wf * 1.2 + py / hf * 0.7 + wob);
                c = screen(c, sheen.map(|k| k * iri * 0.22));
                let scan = 0.5 + 0.5 * (py * TAU / (side / 180.0).max(ctx.px(2.0))).cos();
                c = c.map(|k| k * (1.0 - 0.12 * scan));
                return screen(c, alt.map(|k| k * horizon_glow));
            }
            let dy = py - yh;
            let z = foc / dy;
            let xw = (px - wf * 0.5) * z / foc;
            let gx = xw / cell;
            let gz = z / cell + t;
            let fx = (gx - gx.round()).abs();
            let fz = (gz - gz.round()).abs();
            // Line width in grid units — constant on screen.
            let wx = lw * z / foc / cell;
            let wz = lw * z * z / foc / cell;
            let lx = 1.0 - smoothstep(wx * 0.5, wx * 1.5 + 1e-4, fx);
            let lz = 1.0 - smoothstep(wz * 0.5, wz * 1.5 + 1e-4, fz);
            let gl_x = (-fx / (wx * (2.0 + 8.0 * glow) + 1e-4)).exp();
            let gl_z = (-fz / (wz * (2.0 + 8.0 * glow) + 1e-4)).exp();
            let line = lx.max(lz);
            let halo = gl_x.max(gl_z) * glow * 0.6;
            let fade = smoothstep(0.0, hf * 0.3, dy);
            let ir = thin_film(z * 0.06 + gx * 0.04 + wob);
            let col = mix3(mix3(base, alt, (z * 0.03).fract()), ir, iri);
            let floor = mix3([0.01, 0.0, 0.03], ph.map(|k| k * 0.12), 0.5);
            let refl = rgb3(src.sample(px, (2.0 * yh - py).max(0.5)));
            let mut c = mix3(floor, refl.map(|k| k * 0.18), 1.0 - fade);
            c = screen(c, col.map(|k| k * (line + halo) * (0.25 + 0.75 * fade)));
            screen(c, alt.map(|k| k * horizon_glow))
        })
    }
}

// ---------- Light through leaves ----------

pub struct DappledLight;

static DAPPLED_META: EffectMeta = EffectMeta {
    id: "dappled-light",
    name: "Dappled Light",
    category: Category::Generate,
    description: "Sun through a leafy canopy: soft round light spots and shade drift gently over the photo.",
    features: Features::NONE,
    controls: &[
        slider("amount", "Light Spots", 0.0, 100.0, 1.0, 45.0),
        slider("size", "Spot Size", 0.0, 100.0, 1.0, 40.0),
        slider("softness", "Softness", 0.0, 100.0, 1.0, 50.0),
        slider("shadow", "Shadow", 0.0, 100.0, 1.0, 60.0),
        slider("warmth", "Warmth", 0.0, 100.0, 1.0, 50.0),
        slider("elongation", "Elongation", 0.0, 100.0, 1.0, 30.0),
        dial("angle", "Angle", 30.0),
        slider("sway", "Sway", 0.0, 100.0, 1.0, 40.0),
        slider("speed", "Speed", -5.0, 6.0, 1.0, 1.0),
    ],
};

impl Effect for DappledLight {
    fn meta(&self) -> &EffectMeta {
        &DAPPLED_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let side = img.width().min(img.height()) as f32;
        let src = Src::new(img);
        let cell = side * (0.03 + 0.12 * pct(p, "size"));
        let amount = pct(p, "amount");
        let soft = pct(p, "softness");
        let shadow = pct(p, "shadow");
        let warmth = pct(p, "warmth");
        let el = 1.0 + 1.5 * pct(p, "elongation");
        let a = (p.num("angle") as f32).to_radians();
        let (ca, sa) = (a.cos(), a.sin());
        let sway = pct(p, "sway");
        let t = ctx.phase * speed_of(p);
        let seed = ctx.seed;
        let warm = mix3([1.0, 1.0, 1.0], [1.0, 0.82, 0.55], warmth);
        let (wx, wy) = ((TAU * t).sin() * 0.06 * sway, (TAU * t).cos() * 0.06 * sway);
        render(img, |x, y| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let ph = rgb3(src.at(x as i32, y as i32));
            // The crown: large shadows swaying slightly.
            let canopy = smoothstep(
                0.35,
                0.65,
                fbm(px / side * 3.0 + wx, py / side * 3.0 + wy, seed ^ 0xC0, 4),
            );
            let (gx, gy) = ((px / cell).floor() as i64, (py / cell).floor() as i64);
            let mut light = 0.0f32;
            for yy in gy - 1..=gy + 1 {
                for xx in gx - 1..=gx + 1 {
                    let (hx, hy) = (xx as u32, yy as u32);
                    if hash2(hx, hy, seed) > amount {
                        continue;
                    }
                    let ph2 = TAU * (t + hash2(hx, hy, seed ^ 4));
                    let ox = (xx as f32 + 0.5 + 0.8 * (hash2(hx, hy, seed ^ 1) - 0.5)) * cell
                        + ph2.cos() * cell * 0.12 * sway;
                    let oy = (yy as f32 + 0.5 + 0.8 * (hash2(hx, hy, seed ^ 2) - 0.5)) * cell
                        + ph2.sin() * cell * 0.12 * sway;
                    let r = cell * (0.15 + 0.3 * hash2(hx, hy, seed ^ 3));
                    let (dx, dy) = (px - ox, py - oy);
                    let (u, v) = (dx * ca + dy * sa, -dx * sa + dy * ca);
                    let e = ((u / (r * el)).powi(2) + (v / r).powi(2)).sqrt();
                    let k = 1.0 - smoothstep(1.0 - soft * 0.95 - 0.05, 1.0, e);
                    light = light.max(k * (0.35 + 0.65 * hash2(hx, hy, seed ^ 5)));
                }
            }
            // Spots only in the gaps of the crown.
            light *= 1.0 - smoothstep(0.2, 0.8, canopy);
            let shade = shadow * (0.45 + 0.4 * canopy) * (1.0 - light * 0.9);
            let c = ph.map(|k| k * (1.0 - shade));
            screen(c, warm.map(|k| k * light * 0.5))
        })
    }
}

// ---------- Paper ----------

pub struct ProceduralPaper;

static PAPER_META: EffectMeta = EffectMeta {
    id: "procedural-paper",
    name: "Procedural Paper",
    category: Category::Generate,
    description: "Makes a sheet of paper from scratch: fibres, mottling, laid lines, folds, foxing and deckled edges; the photo can be printed on it.",
    features: Features::NONE,
    controls: &[
        dropdown(
            "tone",
            "Paper",
            &["cream", "white", "kraft", "grey", "black"],
            "cream",
        ),
        slider("fibres", "Fibres", 0.0, 100.0, 1.0, 50.0).within(0.0, 2000.0),
        slider("mottling", "Mottling", 0.0, 100.0, 1.0, 40.0),
        slider("grain", "Grain", 0.0, 100.0, 1.0, 40.0),
        slider("laid", "Laid Lines", 0.0, 100.0, 1.0, 0.0),
        slider("folds", "Folds", 0.0, 6.0, 1.0, 2.0),
        slider("foxing", "Foxing", 0.0, 100.0, 1.0, 25.0),
        slider("deckle", "Deckle Edge", 0.0, 100.0, 1.0, 0.0),
        slider("photo", "Photo", 0.0, 100.0, 1.0, 0.0),
    ],
};

pub(super) fn paper_tone(name: &str) -> [f32; 3] {
    match name {
        "white" => [0.97, 0.97, 0.955],
        "kraft" => [0.72, 0.56, 0.38],
        "grey" => [0.62, 0.62, 0.61],
        "black" => [0.09, 0.09, 0.1],
        _ => [0.95, 0.91, 0.82],
    }
}

impl Effect for ProceduralPaper {
    fn meta(&self) -> &EffectMeta {
        &PAPER_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = (img.width() as usize, img.height() as usize);
        let (wf, hf) = (w as f32, h as f32);
        let side = wf.min(hf);
        let src = Src::new(img);
        let seed = ctx.seed;
        let base = paper_tone(p.text("tone"));
        let dark_paper = luma(base) < 0.3;
        // Fibres: short curved threads, light and dark.
        let fib = pct(p, "fibres");
        let mut light = vec![0.0f32; w * h];
        let mut darkf = vec![0.0f32; w * h];
        let mut rng = Rng::new(seed ^ 0xF1B);
        let nf = (fib * 3500.0 * (wf * hf) / (side * side)) as usize;
        let fr = side * 0.0004 + ctx.px(0.35);
        for i in 0..nf {
            let (mut x, mut y) = (rng.f() * wf, rng.f() * hf);
            let mut a = rng.f() * TAU;
            let seg = side * rng.r(0.004, 0.012);
            let buf = if i % 2 == 0 { &mut light } else { &mut darkf };
            for _ in 0..4 {
                a += rng.r(-0.5, 0.5);
                let (nx, ny) = (x + a.cos() * seg, y + a.sin() * seg);
                stamp_segment(buf, w, h, (x, y), (nx, ny), fr, 0.5);
                (x, y) = (nx, ny);
            }
        }
        let mott = pct(p, "mottling");
        let grain = pct(p, "grain");
        let laid = pct(p, "laid");
        let fox = pct(p, "foxing");
        let deckle = pct(p, "deckle");
        let photo = pct(p, "photo");
        // Folds: (point, normal).
        let nfold = p.num("folds").clamp(0.0, 6.0) as u32;
        let folds: Vec<[f32; 4]> = (0..nfold)
            .map(|k| {
                let r = |c| crate::motion::rnd(k, c, seed ^ 0xF0D);
                let a = if r(0) < 0.5 { 0.0 } else { TAU * 0.25 } + (r(1) - 0.5) * 0.3;
                [r(2) * wf, r(3) * hf, a.cos(), a.sin()]
            })
            .collect();
        let lp = (side * 0.006).max(ctx.px(2.0));
        let cp = side * 0.09;
        render(img, |x, y| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let i = y as usize * w + x as usize;
            let mut c = base;
            let m = (fbm(px / side * 4.0, py / side * 4.0, seed, 5) - 0.5) * mott * 0.16;
            let gr = gauss(x, y, seed ^ 7) * grain * 0.045;
            c = c.map(|k| k + m + gr);
            let fl = if dark_paper { 0.18 } else { 0.08 };
            c = c.map(|k| k + light[i] * fl - darkf[i] * fl * 1.2);
            if laid > 0.0 {
                let l = (0.5 + 0.5 * (py * TAU / lp).cos()) * 0.03
                    + (1.0 - smoothstep(0.0, side * 0.0015, ((px / cp).fract() - 0.5).abs() * cp))
                        * 0.05;
                c = c.map(|k| k - l * laid);
            }
            for f in &folds {
                // Signed distance to the fold line (normal ⟂ direction).
                let s = (px - f[0]) * -f[3] + (py - f[1]) * f[2];
                let ridge = (-(s / (side * 0.0016)).powi(2)).exp();
                let slope = -s.signum() * (-s.abs() / (side * 0.012)).exp();
                c = c.map(|k| k + slope * 0.05 + ridge * 0.06 - ridge.powi(4) * 0.12);
            }
            if fox > 0.0 {
                let f = smoothstep(
                    0.7,
                    0.8,
                    fbm(px / side * 7.0, py / side * 7.0, seed ^ 0xF0, 4),
                );
                let dots = smoothstep(
                    0.985,
                    1.0,
                    value_noise(px / side * 90.0, py / side * 90.0, seed ^ 3),
                );
                let k = (f * 0.6 + dots) * fox;
                c = mix3(c, [c[0] * 0.78, c[1] * 0.6, c[2] * 0.4], k.min(0.8));
            }
            if photo > 0.0 {
                // Print over the paper (multiply).
                let ph = rgb3(src.at(x as i32, y as i32));
                c = mix3(c, [c[0] * ph[0], c[1] * ph[1], c[2] * ph[2]], photo);
            }
            if deckle > 0.0 {
                let d = px.min(wf - px).min(py).min(hf - py);
                let along = if px.min(wf - px) < py.min(hf - py) {
                    py
                } else {
                    px
                };
                let edge = side
                    * 0.025
                    * deckle
                    * (0.4 + 0.9 * fbm(along / side * 30.0, d / side * 4.0, seed ^ 0xDE, 3));
                let a = smoothstep(edge - 1.0, edge + 1.0, d);
                c = mix3([0.08, 0.08, 0.09], c, a);
            }
            c
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::{Category, EffectCtx, registry};
    use gc_core::Image;
    use gc_core::params::defaults;

    #[test]
    fn banded_stamping_adds_up_exactly_like_one_segment_after_another() {
        let (w, h, r) = (61, 50, 2.7);
        let mut s = 5u32;
        let mut rnd = || {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            (s % 10_000) as f32 / 10_000.0
        };
        let segs: Vec<super::Seg> = (0..900)
            .map(|_| {
                let a = (rnd() * w as f32, rnd() * h as f32);
                super::Seg {
                    a,
                    b: (a.0 + rnd() * 8.0 - 4.0, a.1 + rnd() * 8.0 - 4.0),
                    paint: [rnd(), rnd(), rnd(), rnd()],
                }
            })
            .collect();
        let mut plain = vec![[0.0f32; 4]; w * h];
        for sg in &segs {
            super::stamp_rows(&mut plain, w, h, 0, sg, r);
        }
        let mut banded = vec![[0.0f32; 4]; w * h];
        super::stamp_all(&mut banded, w, h, &segs, r);
        let bits = |v: &[[f32; 4]]| v.iter().flatten().map(|f| f.to_bits()).collect::<Vec<_>>();
        assert_eq!(bits(&banded), bits(&plain));
    }

    #[test]
    fn generators_draw_and_moving_ones_loop() {
        let img = Image::from_fn(80, 60, |x, y| {
            image::Rgba([(x * 3) as u8, (y * 4) as u8, ((x * y) % 255) as u8, 255])
        });
        let pal = gc_palette::find_builtin("Green Phosphor").unwrap().clone();
        let ctx = |phase| EffectCtx {
            palette: &pal,
            seed: 6,
            phase,
            accel: None,
            scale: 1.0,
            objects: None,
            probe: None,
        };
        let all: Vec<_> = registry::all()
            .iter()
            .filter(|e| e.meta().category == Category::Generate)
            .collect();
        assert_eq!(all.len(), 13);
        for e in all {
            let m = e.meta();
            let p = defaults(m.controls);
            let a = e.apply(&img, &ctx(0.0), &p);
            assert_eq!(a.dimensions(), img.dimensions(), "{}", m.id);
            assert_ne!(a.as_raw(), img.as_raw(), "{} draws something", m.id);
            if m.animated() && m.id != "tree-branches" {
                let b = e.apply(&img, &ctx(0.3), &p);
                assert_ne!(a.as_raw(), b.as_raw(), "{} moves", m.id);
                let c = e.apply(&img, &ctx(1.0), &p);
                let off = a
                    .as_raw()
                    .iter()
                    .zip(c.as_raw())
                    .filter(|(x, y)| x.abs_diff(**y) > 8)
                    .count();
                assert!(off * 100 < a.as_raw().len(), "{} loops ({off} off)", m.id);
            }
        }
    }
}
