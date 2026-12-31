//! Wave 3 — glass, water, fire: reeded glass, glass blocks, magnifier, frosted glass,
//! stained glass, shattered glass, soap bubble, glass panel, pressed glass,
//! water ripples, oil film, steam and fire.
use super::{
    Src, TAU, blur1, c3, centre, luma, luma_of, mix3, pct, render, screen, site_cell, smoothstep,
    thin_film, voronoi,
};
use crate::motion::{pfbm, speed_of};
use crate::util::{fbm, gaussian_rgb, hash2};
use crate::{Category, Effect, EffectCtx, EffectMeta, Features};
use gc_core::params::{dropdown, slider, toggle};
use gc_core::{Image, ParamMap};

fn too_small(img: &Image) -> bool {
    img.width() < 2 || img.height() < 2
}

/// The photo blurred by σ (or as is).
fn soft_src(img: &Image, sigma: f32) -> Src {
    if sigma < 0.4 {
        return Src::new(img);
    }
    let (w, h) = img.dimensions();
    let s = Src::new(img);
    Src::from_rgb(
        w as usize,
        h as usize,
        gaussian_rgb(&s.rgb_buf(), w, h, sigma),
    )
}

/// A sample with colour splitting along the offset.
#[inline]
fn split_sample(src: &Src, x: f32, y: f32, dx: f32, dy: f32, chroma: f32) -> [f32; 3] {
    let r = src.sample(x + dx * (1.0 + chroma), y + dy * (1.0 + chroma))[0];
    let g = src.sample(x + dx, y + dy)[1];
    let b = src.sample(x + dx * (1.0 - chroma), y + dy * (1.0 - chroma))[2];
    [r, g, b]
}

// ---------- Reeded glass ----------

pub struct ReededGlass;

static REEDED_META: EffectMeta = EffectMeta {
    id: "reeded-glass",
    name: "Reeded Glass",
    category: Category::Glass,
    description: "Looking through ribbed glass: the picture breaks into repeating strips of reeds, waves, zigzags or combs.",
    features: Features::NONE,
    controls: &[
        dropdown(
            "pattern",
            "Cast Pattern",
            &["reeds", "wave", "zigzag", "comb"],
            "reeds",
        ),
        slider("width", "Rib Width", 1.0, 100.0, 1.0, 30.0),
        slider("refraction", "Refraction", 0.0, 100.0, 1.0, 55.0),
        slider("angle", "Angle", 0.0, 180.0, 1.0, 0.0),
        slider("softness", "Softness", 0.0, 100.0, 1.0, 20.0),
        slider("chroma", "Colour Split", 0.0, 100.0, 1.0, 25.0),
    ],
};

impl Effect for ReededGlass {
    fn meta(&self) -> &EffectMeta {
        &REEDED_META
    }

    fn apply(&self, img: &Image, _ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let side = img.width().min(img.height()) as f32;
        let rib = side * (0.008 + 0.1 * pct(p, "width"));
        let src = soft_src(img, pct(p, "softness") * side / 200.0);
        let refr = pct(p, "refraction") * rib * 1.6;
        let chroma = pct(p, "chroma") * 0.3;
        let a = (p.num("angle") as f32).to_radians();
        let (ca, sa) = (a.cos(), a.sin());
        let pattern = p.text("pattern");
        render(img, |x, y| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let (u, v) = (px * ca + py * sa, -px * sa + py * ca);
            let u = match pattern {
                "wave" => u + (v / rib * 0.5).sin() * rib * 0.6,
                "zigzag" => u + ((v / rib * 0.35).rem_euclid(1.0) - 0.5).abs() * rib * 1.6,
                _ => u,
            };
            let f = (u / rib).rem_euclid(1.0);
            // Rib surface slope: a cylinder (rails), "comb" — flat with grooves.
            let slope = match pattern {
                "comb" => {
                    if f < 0.18 {
                        (f / 0.18 - 0.5) * 2.0
                    } else {
                        0.0
                    }
                }
                _ => {
                    let c = f - 0.5;
                    c / (0.26 - c * c).max(0.02).sqrt() * 0.5
                }
            };
            let off = slope * refr;
            let mut c = split_sample(&src, px, py, off * ca, off * sa, chroma);
            // A highlight on the rib edge.
            let edge = smoothstep(0.85, 1.0, f.max(1.0 - f) * 2.0 - 1.0 + 0.85);
            c = c.map(|k| k + edge * 0.08);
            c
        })
    }
}

// ---------- Glass blocks ----------

pub struct GlassBlocks;

static BLOCKS_META: EffectMeta = EffectMeta {
    id: "glass-blocks",
    name: "Glass Blocks",
    category: Category::Glass,
    description: "A wall of glass bricks: each block bends the view, with mortar lines and chamfered edges.",
    features: Features::NONE,
    controls: &[
        dropdown("shape", "Shape", &["square", "hex"], "square"),
        slider("count", "Block Count", 2.0, 40.0, 1.0, 9.0),
        toggle("bond", "Running Bond", false),
        slider("refraction", "Refraction", 0.0, 100.0, 1.0, 60.0),
        slider("mortar", "Mortar", 0.0, 100.0, 1.0, 30.0),
        dropdown(
            "cast",
            "Cast Pattern",
            &["pillow", "ripple", "clear"],
            "pillow",
        ),
    ],
};

/// The glass block over a point: local coordinates −1…1, its centre, the distance to its
/// edge (0 centre … 1 edge) and its number.
fn block_at(px: f32, py: f32, cell: f32, hex: bool, bond: bool) -> (f32, f32, f32, f32, f32, u32) {
    if hex {
        let s = cell * 0.5;
        let q = (px * 0.577_35 - py / 3.0) / s;
        let r = py * 2.0 / 3.0 / s;
        let (mut rx, mut ry, mut rz) = (q.round(), r.round(), (-q - r).round());
        let (dx, dy, dz) = ((rx - q).abs(), (ry - r).abs(), (rz + q + r).abs());
        if dx > dy && dx > dz {
            rx = -ry - rz;
        } else if dy > dz {
            ry = -rx - rz;
        } else {
            rz = -rx - ry;
        }
        let _ = rz;
        let cx = s * 1.732_05 * (rx + ry * 0.5);
        let cy = s * 1.5 * ry;
        let (u, v) = ((px - cx) / s, (py - cy) / s);
        let e = (u.abs() * 0.866 + v.abs() * 0.5).max(v.abs());
        (
            u,
            v,
            cx,
            cy,
            e,
            crate::pieces::pack(rx as i64, ry as i64, 1),
        )
    } else {
        let row = (py / cell).floor();
        let shift = if bond && row as i64 % 2 != 0 {
            cell * 0.5
        } else {
            0.0
        };
        let col = ((px + shift) / cell).floor();
        let cx = (col + 0.5) * cell - shift;
        let cy = (row + 0.5) * cell;
        let (u, v) = ((px - cx) / (cell * 0.5), (py - cy) / (cell * 0.5));
        (
            u,
            v,
            cx,
            cy,
            u.abs().max(v.abs()),
            crate::pieces::pack(col as i64, row as i64, 0),
        )
    }
}

impl Effect for GlassBlocks {
    fn meta(&self) -> &EffectMeta {
        &BLOCKS_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = img.dimensions();
        let (wf, hf) = (w as f32, h as f32);
        let cell = wf.max(hf) / p.num("count").round().max(2.0) as f32;
        let src = soft_src(img, cell / 40.0);
        let refr = pct(p, "refraction");
        let mortar = pct(p, "mortar") * 0.12;
        let bond = p.flag("bond");
        let hex = p.text("shape") == "hex";
        let cast = p.text("cast");
        let base = render(img, |x, y| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let (u, v, cx, cy, edge, _) = block_at(px, py, cell, hex, bond);
            if edge > 1.0 - mortar {
                let g = 0.55 + 0.1 * hash2(x / 2, y / 2, 7);
                return [g, g * 0.98, g * 0.94];
            }
            let half = cell * 0.5;
            // Pillow: the block flips and squeezes what is behind it.
            let (mut sx, mut sy) = (cx - u * half * refr * 0.6, cy - v * half * refr * 0.6);
            let mut sx2 = px + (sx - px) * refr;
            let mut sy2 = py + (sy - py) * refr;
            if cast == "ripple" {
                let r = (u * u + v * v).sqrt();
                let k = (r * 14.0).sin() * half * 0.08 * refr;
                sx2 += u * k;
                sy2 += v * k;
            } else if cast == "clear" {
                sx = px - u * half * refr * 0.1;
                sy = py - v * half * refr * 0.1;
                sx2 = sx;
                sy2 = sy;
            }
            let mut c = split_sample(&src, sx2, sy2, 0.0, 0.0, 0.0);
            // Bevel: a light top-left edge, a dark bottom-right one.
            let bevel = smoothstep(0.75 - mortar, 1.0 - mortar, edge);
            let lit = if u + v < 0.0 { 0.2 } else { -0.15 };
            c = c.map(|k| (k + bevel * lit) * 0.97 + 0.02);
            c
        });
        crate::pieces::finish(img, base, ctx, |x, y| {
            let (.., edge, id) = block_at(x as f32 + 0.5, y as f32 + 0.5, cell, hex, bond);
            // The mortar stays in the wall.
            (edge <= 1.0 - mortar).then_some(id)
        })
    }
}

// ---------- Magnifier ----------

pub struct Magnifier;

static MAGNIFIER_META: EffectMeta = EffectMeta {
    id: "magnifier",
    name: "Magnifier",
    category: Category::Glass,
    description: "A round magnifying glass over the picture, with a metal rim and slight colour fringes.",
    features: Features::NONE,
    controls: &[
        slider("centerX", "Center X", -100.0, 100.0, 1.0, 0.0),
        slider("centerY", "Center Y", -100.0, 100.0, 1.0, 0.0),
        slider("radius", "Radius", 1.0, 100.0, 1.0, 35.0),
        slider("power", "Magnification", 0.0, 100.0, 1.0, 55.0),
        slider("rim", "Rim", 0.0, 100.0, 1.0, 50.0),
        slider("chroma", "Colour Split", 0.0, 100.0, 1.0, 20.0),
    ],
};

impl Effect for Magnifier {
    fn meta(&self) -> &EffectMeta {
        &MAGNIFIER_META
    }

    fn apply(&self, img: &Image, _ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = img.dimensions();
        let (wf, hf) = (w as f32, h as f32);
        let side = wf.min(hf);
        let (cx, cy) = centre(p, wf, hf);
        let rad = side * (0.05 + 0.45 * pct(p, "radius"));
        let power = pct(p, "power");
        let rim = pct(p, "rim") * side * 0.03;
        let chroma = pct(p, "chroma") * 0.15;
        let src = Src::new(img);
        render(img, |x, y| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let (dx, dy) = (px - cx, py - cy);
            let d = (dx * dx + dy * dy).sqrt();
            if d > rad + rim {
                let s = src.at(x as i32, y as i32);
                // The rim's shadow.
                let sh = 1.0 - 0.35 * smoothstep(rad + rim + side * 0.04, rad + rim, d);
                return [s[0] * sh, s[1] * sh, s[2] * sh];
            }
            if d > rad {
                // A metal rim with a highlight.
                let t = (d - rad) / rim.max(1.0);
                let ang = dy.atan2(dx);
                let g = 0.35 + 0.4 * (1.0 - (t - 0.5).abs() * 2.0) + 0.2 * (ang + 2.3).cos();
                return [g, g, g * 1.03];
            }
            let r = d / rad;
            // Barrel magnification: stronger in the centre, smoothly towards the edge.
            let k = 1.0 - power * 0.65 * (1.0 - r * r);
            let (ox, oy) = (dx * k - dx, dy * k - dy);
            let mut c = split_sample(&src, px, py, ox, oy, chroma * r);
            let glint =
                smoothstep(0.75, 0.95, r) * smoothstep(0.0, -1.0, (dx + dy) / d.max(1.0)) * 0.25;
            c = c.map(|v| v + glint);
            c
        })
    }
}

// ---------- Frosted glass ----------

pub struct FrostedGlass;

static FROSTED_META: EffectMeta = EffectMeta {
    id: "frosted-glass",
    name: "Frosted Glass",
    category: Category::Glass,
    description: "Sandblasted privacy glass: the picture scatters into a soft, speckled haze.",
    features: Features::NONE,
    controls: &[
        slider("frost", "Frost", 0.0, 100.0, 1.0, 55.0),
        slider("softness", "Softness", 0.0, 100.0, 1.0, 40.0),
        slider("milk", "Milkiness", 0.0, 100.0, 1.0, 25.0),
        slider("clear", "Clear Patches", 0.0, 100.0, 1.0, 0.0),
    ],
};

impl Effect for FrostedGlass {
    fn meta(&self) -> &EffectMeta {
        &FROSTED_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let side = img.width().min(img.height()) as f32;
        let src = soft_src(img, pct(p, "softness") * side / 80.0);
        let sharp = Src::new(img);
        let frost = pct(p, "frost") * side / 40.0;
        let milk = pct(p, "milk");
        let clear = pct(p, "clear");
        let seed = ctx.seed;
        render(img, |x, y| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let a = hash2(x, y, seed) * TAU;
            let r = hash2(x, y, seed ^ 0x11).sqrt() * frost;
            let s = src.sample(px + a.cos() * r, py + a.sin() * r);
            let mut c = [s[0], s[1], s[2]].map(|v| v + (1.0 - v) * milk * 0.5);
            if clear > 0.0 {
                let n = fbm(px / side * 3.0, py / side * 3.0, seed ^ 0xC1, 3);
                let k = smoothstep(1.0 - clear * 0.5, 1.0 - clear * 0.5 + 0.05, n);
                let t = sharp.at(x as i32, y as i32);
                c = mix3(c, [t[0], t[1], t[2]], k);
            }
            c
        })
    }
}

// ---------- Stained glass ----------

pub struct StainedGlass;

static STAINED_META: EffectMeta = EffectMeta {
    id: "stained-glass",
    name: "Stained Glass",
    category: Category::Glass,
    description: "Cuts the picture into glowing pieces of coloured glass joined by dark lead lines.",
    features: Features::NONE,
    controls: &[
        slider("cellSize", "Cell Size", 1.0, 100.0, 1.0, 40.0),
        slider("lead", "Lead Width", 0.0, 100.0, 1.0, 40.0),
        slider("glow", "Glow", 0.0, 100.0, 1.0, 50.0),
        slider("texture", "Glass Texture", 0.0, 100.0, 1.0, 40.0),
        slider("saturation", "Saturation", 0.0, 100.0, 1.0, 55.0),
    ],
};

impl Effect for StainedGlass {
    fn meta(&self) -> &EffectMeta {
        &STAINED_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let side = img.width().min(img.height()) as f32;
        let cell = side * (0.015 + 0.12 * pct(p, "cellSize"));
        let src = soft_src(img, cell * 0.3);
        let lead = cell * (0.02 + 0.1 * pct(p, "lead"));
        let glow = pct(p, "glow");
        let tex = pct(p, "texture");
        let sat = pct(p, "saturation");
        let seed = ctx.seed;
        let base = render(img, |x, y| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let ((sx, sy), d1, d2) = voronoi(px, py, cell, seed);
            let edge = (d2 - d1) * 0.5;
            let s = src.sample(sx, sy);
            let mut c = [s[0], s[1], s[2]];
            let m = luma(c);
            c = c.map(|v| (m + (v - m) * (1.0 + sat * 1.5)).clamp(0.0, 1.0));
            // Light through the glass: brighter in the middle of a piece.
            let centre = 1.0 - (d1 / cell).min(1.0);
            c = c.map(|v| v * (0.75 + 0.45 * glow * centre));
            let n = fbm(px / cell * 3.0, py / cell * 3.0, seed ^ 0x5A, 3) - 0.5;
            c = c.map(|v| v * (1.0 + n * tex * 0.5));
            let l = 1.0 - smoothstep(lead * 0.6, lead, edge);
            mix3(c, c3(28, 28, 30), l)
        });
        crate::pieces::finish(img, base, ctx, |x, y| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let (site, d1, d2) = voronoi(px, py, cell, seed);
            // The lead stays in the window.
            ((d2 - d1) * 0.5 >= lead * 0.8).then(|| {
                let (i, j) = site_cell(site, cell);
                crate::pieces::pack(i as i32 as i64, j as i32 as i64, 0)
            })
        })
    }
}

// ---------- Shattered glass ----------

pub struct BrokenGlass;

static BROKEN_META: EffectMeta = EffectMeta {
    id: "broken-glass",
    name: "Broken Glass",
    category: Category::Glass,
    description: "A shattered pane: shards around the impact point slip apart, with bright cracks.",
    features: Features::NONE,
    controls: &[
        slider("centerX", "Center X", -100.0, 100.0, 1.0, -10.0),
        slider("centerY", "Center Y", -100.0, 100.0, 1.0, -15.0),
        slider("shards", "Shards", 4.0, 60.0, 1.0, 24.0),
        slider("shift", "Displacement", 0.0, 100.0, 1.0, 40.0),
        slider("cracks", "Cracks", 0.0, 100.0, 1.0, 60.0),
    ],
};

impl Effect for BrokenGlass {
    fn meta(&self) -> &EffectMeta {
        &BROKEN_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = img.dimensions();
        let (wf, hf) = (w as f32, h as f32);
        let side = wf.min(hf);
        let (cx, cy) = centre(p, wf, hf);
        let n = p.num("shards").round().clamp(4.0, 60.0) as u32;
        let seed = ctx.seed;
        let reach = wf.hypot(hf);
        // Points are denser near the impact.
        let pts: Vec<(f32, f32, f32, f32, f32)> = (0..n)
            .map(|i| {
                let a = hash2(i, 1, seed) * TAU;
                let r = hash2(i, 2, seed).powf(1.8) * reach * 0.6;
                let off = (hash2(i, 3, seed) - 0.5, hash2(i, 4, seed) - 0.5);
                let rot = (hash2(i, 5, seed) - 0.5) * 0.06;
                (cx + a.cos() * r, cy + a.sin() * r, off.0, off.1, rot)
            })
            .collect();
        let shift = pct(p, "shift") * side * 0.04;
        let cracks = pct(p, "cracks");
        let src = Src::new(img);
        let line = (side / 500.0).max(ctx.px(0.8));
        let base = render(img, |x, y| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let (mut b, mut d1, mut d2) = (0usize, f32::MAX, f32::MAX);
            for (i, q) in pts.iter().enumerate() {
                let d = (px - q.0).powi(2) + (py - q.1).powi(2);
                if d < d1 {
                    d2 = d1;
                    d1 = d;
                    b = i;
                } else if d < d2 {
                    d2 = d;
                }
            }
            let (d1, d2) = (d1.sqrt(), d2.sqrt());
            let q = pts[b];
            let (rx, ry) = (px - cx, py - cy);
            let (s, c) = q.4.sin_cos();
            let (sx, sy) = (
                cx + rx * c - ry * s + q.2 * shift,
                cy + rx * s + ry * c + q.3 * shift,
            );
            let t = src.sample(sx, sy);
            let mut o = [t[0], t[1], t[2]];
            // Cracks between the shards and a web near the impact.
            let edge = (d2 - d1) * 0.5;
            let k = (1.0 - smoothstep(0.0, line * 1.5, edge)) * cracks;
            let r = (rx * rx + ry * ry).sqrt();
            let ring =
                (1.0 - smoothstep(
                    0.0,
                    line,
                    ((r / (side * 0.05)).fract() - 0.5).abs() * side * 0.05,
                )) * smoothstep(side * 0.25, 0.0, r)
                    * cracks
                    * 0.7;
            o = mix3(o, [0.95, 0.97, 1.0], k.max(ring));
            o
        });
        crate::pieces::finish(img, base, ctx, |x, y| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let near = pts.iter().enumerate().min_by(|a, b| {
                let d = |q: &(f32, f32, f32, f32, f32)| (px - q.0).powi(2) + (py - q.1).powi(2);
                d(a.1).total_cmp(&d(b.1))
            });
            near.map(|(i, _)| i as u32)
        })
    }
}

// ---------- Soap bubble ----------

pub struct SoapBubble;

static BUBBLE_META: EffectMeta = EffectMeta {
    id: "soap-bubble",
    name: "Soap Bubble",
    category: Category::Glass,
    description: "A soap bubble over the picture: swirling rainbow film, a bright rim and a lens-like bend.",
    features: Features::NONE,
    controls: &[
        slider("centerX", "Center X", -100.0, 100.0, 1.0, 0.0),
        slider("centerY", "Center Y", -100.0, 100.0, 1.0, 0.0),
        slider("radius", "Radius", 1.0, 100.0, 1.0, 45.0),
        slider("film", "Iridescence", 0.0, 100.0, 1.0, 65.0),
        slider("refraction", "Refraction", 0.0, 100.0, 1.0, 40.0),
        slider("rim", "Rim", 0.0, 100.0, 1.0, 50.0),
        slider("speed", "Speed", -5.0, 6.0, 1.0, 1.0),
    ],
};

impl Effect for SoapBubble {
    fn meta(&self) -> &EffectMeta {
        &BUBBLE_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = img.dimensions();
        let (wf, hf) = (w as f32, h as f32);
        let side = wf.min(hf);
        let (cx, cy) = centre(p, wf, hf);
        let rad = side * (0.05 + 0.45 * pct(p, "radius"));
        let film = pct(p, "film");
        let refr = pct(p, "refraction") * rad * 0.3;
        let rim = pct(p, "rim");
        let spin = TAU * ctx.phase * speed_of(p);
        let seed = ctx.seed;
        let src = Src::new(img);
        render(img, |x, y| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let (dx, dy) = ((px - cx) / rad, (py - cy) / rad);
            let r2 = dx * dx + dy * dy;
            if r2 >= 1.0 {
                let s = src.at(x as i32, y as i32);
                return [s[0], s[1], s[2]];
            }
            let z = (1.0 - r2).sqrt();
            let fres = (1.0 - z).powf(1.6);
            let mut c = split_sample(&src, px, py, dx * fres * refr, dy * fres * refr, 0.1);
            // The film: its thickness swirls (a full turn per cycle — seamless).
            let (sx, sy) = (
                dx * spin.cos() - dy * spin.sin(),
                dx * spin.sin() + dy * spin.cos(),
            );
            let t =
                1.2 + sy * 0.9 + (fbm(sx * 2.2 + 5.0, sy * 2.2 + 5.0, seed ^ 0xB0, 3) - 0.5) * 2.5;
            let col = thin_film(t);
            c = mix3(c, screen(c, col), film * (0.25 + 0.75 * fres));
            // The rim and a highlight.
            c = c.map(|v| v + rim * smoothstep(0.82, 1.0, r2.sqrt()) * 0.35);
            let (hx, hy) = (dx + 0.4, dy + 0.45);
            let spot = (-(hx * hx + hy * hy) * 40.0).exp();
            c.map(|v| v + spot * 0.8)
        })
    }
}

// ---------- Glass panel ----------

pub struct GlassPanel;

static PANEL_META: EffectMeta = EffectMeta {
    id: "glass-panel",
    name: "Glass Panel",
    category: Category::Glass,
    description: "A frosted glass card floating over the picture: blurred inside, bent at the edges, with a light rim.",
    features: Features::NONE,
    controls: &[
        slider("size", "Size", 10.0, 100.0, 1.0, 60.0),
        slider("corner", "Corner Radius", 0.0, 100.0, 1.0, 30.0),
        slider("softness", "Softness", 0.0, 100.0, 1.0, 50.0),
        slider("refraction", "Refraction", 0.0, 100.0, 1.0, 40.0),
        slider("rim", "Rim", 0.0, 100.0, 1.0, 50.0),
        slider("tint", "Tint", 0.0, 100.0, 1.0, 15.0),
    ],
};

impl Effect for GlassPanel {
    fn meta(&self) -> &EffectMeta {
        &PANEL_META
    }

    fn apply(&self, img: &Image, _ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = img.dimensions();
        let (wf, hf) = (w as f32, h as f32);
        let side = wf.min(hf);
        let size = pct(p, "size");
        let (hw, hh) = (wf * 0.5 * size, hf * 0.5 * size);
        let corner = pct(p, "corner") * hw.min(hh);
        let blurred = soft_src(img, pct(p, "softness") * side / 40.0);
        let src = Src::new(img);
        let refr = pct(p, "refraction") * side * 0.05;
        let rim = pct(p, "rim");
        let tint = pct(p, "tint");
        let band = side * 0.04;
        let (cx, cy) = (wf * 0.5, hf * 0.5);
        render(img, |x, y| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let (qx, qy) = ((px - cx).abs() - hw + corner, (py - cy).abs() - hh + corner);
            let out = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - corner;
            if out > 0.0 {
                let s = src.at(x as i32, y as i32);
                let sh = 1.0 - 0.3 * smoothstep(side * 0.05, 0.0, out);
                return [s[0] * sh, s[1] * sh, s[2] * sh];
            }
            // Near the edge the glass refracts towards the centre.
            let e = smoothstep(-band, 0.0, out);
            let (nx, ny) = (
                (px - cx).signum() * (qx > qy) as u8 as f32,
                (py - cy).signum() * (qy >= qx) as u8 as f32,
            );
            let s = blurred.sample(px - nx * e * e * refr, py - ny * e * e * refr);
            let mut c = [s[0], s[1], s[2]].map(|v| v + (1.0 - v) * tint * 0.5);
            let light = if nx + ny < 0.0 { 0.35 } else { 0.12 };
            c = c.map(|v| v + rim * light * smoothstep(-side * 0.006, 0.0, out));
            c
        })
    }
}

// ---------- Pressed glass ----------

pub struct PressedGlass;

static PRESSED_META: EffectMeta = EffectMeta {
    id: "pressed-glass",
    name: "Pressed Glass",
    category: Category::Glass,
    description: "Moulded glass with a cast relief of diamonds, stars or domes that refracts and sparkles.",
    features: Features::NONE,
    controls: &[
        dropdown(
            "cast",
            "Cast Pattern",
            &["diamonds", "stars", "circles"],
            "diamonds",
        ),
        slider("scale", "Scale", 1.0, 100.0, 1.0, 40.0),
        slider("refraction", "Refraction", 0.0, 100.0, 1.0, 50.0),
        slider("sparkle", "Sparkle", 0.0, 100.0, 1.0, 40.0),
    ],
};

fn relief(kind: &str, u: f32, v: f32) -> f32 {
    let (fu, fv) = (u.rem_euclid(1.0) - 0.5, v.rem_euclid(1.0) - 0.5);
    match kind {
        "stars" => {
            let r = (fu * fu + fv * fv).sqrt();
            let a = fv.atan2(fu);
            (1.0 - r * 2.0 * (1.0 + 0.35 * (a * 5.0).cos())).max(0.0)
        }
        "circles" => (0.25 - fu * fu - fv * fv).max(0.0).sqrt() * 2.0,
        _ => {
            let (a, b) = (u + v, u - v);
            1.0 - ((a.rem_euclid(1.0) - 0.5).abs() + (b.rem_euclid(1.0) - 0.5).abs())
        }
    }
}

impl Effect for PressedGlass {
    fn meta(&self) -> &EffectMeta {
        &PRESSED_META
    }

    fn apply(&self, img: &Image, _ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let side = img.width().min(img.height()) as f32;
        let cell = side * (0.02 + 0.15 * pct(p, "scale"));
        let src = soft_src(img, cell / 30.0);
        let refr = pct(p, "refraction") * cell * 0.8;
        let sparkle = pct(p, "sparkle");
        let kind = p.text("cast");
        let e = 0.02;
        render(img, |x, y| {
            let (u, v) = ((x as f32 + 0.5) / cell, (y as f32 + 0.5) / cell);
            let hc = relief(kind, u, v);
            let gx = (relief(kind, u + e, v) - hc) / e;
            let gy = (relief(kind, u, v + e) - hc) / e;
            let s = src.sample(
                x as f32 + 0.5 - gx * refr * 0.1,
                y as f32 + 0.5 - gy * refr * 0.1,
            );
            let spec = ((-gx - gy) * 0.35).max(0.0).powi(3) * sparkle;
            [s[0] + spec, s[1] + spec, s[2] + spec * 1.05]
        })
    }
}

// ---------- Water ripples ----------

pub struct WaterRipples;

static RIPPLES_META: EffectMeta = EffectMeta {
    id: "water-ripples",
    name: "Water Ripples",
    category: Category::Glass,
    description: "Drops falling on water: rings spread out and bend the picture beneath the surface.",
    features: Features::NONE,
    controls: &[
        slider("drops", "Drops", 1.0, 12.0, 1.0, 4.0),
        slider("amplitude", "Amplitude", 0.0, 100.0, 1.0, 50.0),
        slider("wavelength", "Wavelength", 1.0, 100.0, 1.0, 30.0),
        slider("damping", "Damping", 0.0, 100.0, 1.0, 50.0),
        slider("speed", "Speed", -5.0, 6.0, 1.0, 1.0),
    ],
};

impl Effect for WaterRipples {
    fn meta(&self) -> &EffectMeta {
        &RIPPLES_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = img.dimensions();
        let (wf, hf) = (w as f32, h as f32);
        let side = wf.min(hf);
        let n = p.num("drops").round().clamp(1.0, 12.0) as u32;
        let seed = ctx.seed;
        let drops: Vec<(f32, f32, f32)> = (0..n)
            .map(|i| {
                (
                    wf * hash2(i, 1, seed),
                    hf * hash2(i, 2, seed),
                    hash2(i, 3, seed),
                )
            })
            .collect();
        let lambda = side * (0.01 + 0.08 * pct(p, "wavelength"));
        let k = TAU / lambda;
        let amp = pct(p, "amplitude") * lambda * 0.35;
        let damp = 0.5 + pct(p, "damping") * 4.0;
        let ph = TAU * ctx.phase * speed_of(p);
        let src = Src::new(img);
        render(img, |x, y| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let (mut gx, mut gy) = (0.0f32, 0.0f32);
            for &(dx0, dy0, off) in &drops {
                let (dx, dy) = (px - dx0, py - dy0);
                let r = (dx * dx + dy * dy).sqrt().max(1.0);
                let env = (-r / side * damp).exp();
                let slope = (k * r - ph + off * TAU).cos() * env;
                gx += slope * dx / r;
                gy += slope * dy / r;
            }
            let s = src.sample(px + gx * amp, py + gy * amp);
            let spec = (gx * -0.6 + gy * -0.8).max(0.0).powi(2) * 0.25;
            [s[0] + spec, s[1] + spec, s[2] + spec]
        })
    }
}

// ---------- Oil film ----------

pub struct OilSlick;

static OIL_META: EffectMeta = EffectMeta {
    id: "oil-slick",
    name: "Oil Slick",
    category: Category::Glass,
    description: "A film of oil on wet asphalt: swirling rainbow interference colours over the picture.",
    features: Features::NONE,
    controls: &[
        slider("thickness", "Film Thickness", 0.0, 100.0, 1.0, 50.0),
        slider("swirl", "Swirl", 0.0, 100.0, 1.0, 55.0),
        slider("scale", "Scale", 1.0, 100.0, 1.0, 40.0),
        slider("mix", "Mix", 0.0, 100.0, 1.0, 50.0),
        slider("darken", "Darken", 0.0, 100.0, 1.0, 40.0),
    ],
};

impl Effect for OilSlick {
    fn meta(&self) -> &EffectMeta {
        &OIL_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let side = img.width().min(img.height()) as f32;
        let scale = side * (0.05 + 0.6 * pct(p, "scale"));
        let thick = 0.5 + pct(p, "thickness") * 3.0;
        let swirl = pct(p, "swirl") * 2.5;
        let mix = pct(p, "mix");
        let dark = pct(p, "darken");
        let seed = ctx.seed;
        let src = Src::new(img);
        render(img, |x, y| {
            let (u, v) = (x as f32 / scale, y as f32 / scale);
            // Space warped by noise — twisted swirls.
            let wx = fbm(u + 3.1, v + 1.7, seed ^ 1, 4) - 0.5;
            let wy = fbm(u - 2.3, v + 4.2, seed ^ 2, 4) - 0.5;
            let t = fbm(u + wx * swirl, v + wy * swirl, seed ^ 3, 5) * thick;
            let s = src.at(x as i32, y as i32);
            let c = [s[0], s[1], s[2]].map(|v| v * (1.0 - dark * 0.6));
            let film = thin_film(t);
            mix3(c, screen(c, film.map(|v| v * 0.8)), mix)
        })
    }
}

// ---------- Steam and fog ----------

pub struct Steam;

static STEAM_META: EffectMeta = EffectMeta {
    id: "steam",
    name: "Steam",
    category: Category::Glass,
    description: "Steam and mist rising over the picture, softening what is behind it.",
    features: Features::NONE,
    controls: &[
        slider("density", "Density", 0.0, 100.0, 1.0, 50.0),
        slider("rise", "Rise Height", 0.0, 100.0, 1.0, 65.0),
        slider("scale", "Scale", 1.0, 100.0, 1.0, 40.0),
        slider("softness", "Softness", 0.0, 100.0, 1.0, 40.0),
        slider("speed", "Speed", -5.0, 6.0, 1.0, 1.0),
    ],
};

impl Effect for Steam {
    fn meta(&self) -> &EffectMeta {
        &STEAM_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = img.dimensions();
        let hf = h as f32;
        let side = (w.min(h)) as f32;
        let cell = side * (0.05 + 0.35 * pct(p, "scale"));
        let period = (hf / cell).ceil() as u32 + 2;
        let lift = ctx.phase * speed_of(p) * period as f32;
        let density = pct(p, "density");
        let rise = pct(p, "rise");
        let blurred = soft_src(img, pct(p, "softness") * side / 60.0);
        let src = Src::new(img);
        let seed = ctx.seed;
        render(img, |x, y| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let (nx, ny) = (px / cell, py / cell + lift);
            let wob = pfbm(nx * 0.5, ny * 0.5, period, seed ^ 9, 2) - 0.5;
            let n = pfbm(nx + wob * 1.5, ny, period, seed, 5);
            let from_bottom = py / hf;
            let height = smoothstep(1.0 - rise, 1.0, from_bottom).max(0.15);
            let fog = (smoothstep(0.3, 0.68, n) * height * density * 2.2).min(0.95);
            let s = src.at(x as i32, y as i32);
            let b = blurred.sample(px, py);
            let under = mix3([s[0], s[1], s[2]], [b[0], b[1], b[2]], fog.min(1.0));
            mix3(under, [0.92, 0.93, 0.95], fog * 0.75)
        })
    }
}

// ---------- Fire ----------

pub struct Fire;

static FIRE_META: EffectMeta = EffectMeta {
    id: "fire",
    name: "Fire",
    category: Category::Glass,
    description: "Flames licking up from the bottom or the edges of the frame, burning the picture as they rise.",
    features: Features::NONE,
    controls: &[
        dropdown("source", "Source", &["bottom", "edges", "bright"], "bottom"),
        slider("height", "Flame Height", 0.0, 100.0, 1.0, 45.0),
        slider("turbulence", "Turbulence", 0.0, 100.0, 1.0, 55.0),
        slider("scale", "Scale", 1.0, 100.0, 1.0, 35.0),
        slider("burn", "Burn", 0.0, 100.0, 1.0, 40.0),
        slider("speed", "Speed", -5.0, 6.0, 1.0, 2.0),
    ],
};

fn flame_color(t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    if t < 0.35 {
        mix3([0.0; 3], c3(170, 20, 5), t / 0.35)
    } else if t < 0.65 {
        mix3(c3(170, 20, 5), c3(255, 120, 10), (t - 0.35) / 0.3)
    } else if t < 0.88 {
        mix3(c3(255, 120, 10), c3(255, 220, 80), (t - 0.65) / 0.23)
    } else {
        mix3(c3(255, 220, 80), c3(255, 255, 230), (t - 0.88) / 0.12)
    }
}

impl Effect for Fire {
    fn meta(&self) -> &EffectMeta {
        &FIRE_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        if too_small(img) {
            return img.clone();
        }
        let (w, h) = img.dimensions();
        let (wu, hu) = (w as usize, h as usize);
        let (wf, hf) = (w as f32, h as f32);
        let side = wf.min(hf);
        let cell = side * (0.03 + 0.2 * pct(p, "scale"));
        let period = (hf / cell).ceil() as u32 + 2;
        let lift = ctx.phase * speed_of(p) * period as f32;
        let height = side * (0.08 + 0.7 * pct(p, "height"));
        let turb = pct(p, "turbulence");
        let burn = pct(p, "burn");
        let source = p.text("source");
        let src = Src::new(img);
        // For "bright": flames over the light areas (blurred luminance).
        let bright = if source == "bright" {
            blur1(&luma_of(&src), wu, hu, side / 60.0)
        } else {
            Vec::new()
        };
        let seed = ctx.seed;
        render(img, |x, y| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            // Distance from the fire source.
            let d = match source {
                "edges" => px.min(wf - px).min(py.min(hf - py)) * 2.2,
                "bright" => {
                    let b = bright[y as usize * wu + x as usize];
                    (1.0 - smoothstep(0.55, 0.9, b)) * height * 1.2
                }
                _ => hf - py,
            };
            let (nx, ny) = (px / cell, py / cell + lift);
            let warp = (pfbm(nx * 0.7, ny * 0.7, period, seed ^ 4, 2) - 0.5) * turb * 2.0;
            let n = pfbm(nx + warp, ny, period, seed, 5);
            let f = (1.0 - d / height) + (n - 0.5) * (0.6 + turb * 0.8);
            let heat = smoothstep(0.0, 1.0, f);
            let s = src.at(x as i32, y as i32);
            let mut c = [s[0], s[1], s[2]];
            // Charring next to the flames.
            let char_k = smoothstep(-0.35, 0.05, f) * burn;
            c = c.map(|v| v * (1.0 - char_k * 0.85));
            if heat > 0.0 {
                c = screen(c, flame_color(heat).map(|v| v * heat.sqrt()));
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
    fn the_relief_repeats_on_both_sides_of_the_diagonal() {
        for kind in ["diamonds", "stars", "circles"] {
            for i in 0..100 {
                let (u, v) = (0.013 + (i % 10) as f32 * 0.1, 0.027 + (i / 10) as f32 * 0.1);
                let here = super::relief(kind, u, v);
                for (du, dv) in [(3.0, 0.0), (0.0, 3.0), (2.0, 5.0)] {
                    let there = super::relief(kind, u + du, v + dv);
                    assert!((here - there).abs() < 1e-3, "{kind} {u} {v} +{du} +{dv}");
                }
            }
        }
    }

    #[test]
    fn glass_effects_change_the_picture_and_moving_ones_loop() {
        let img = Image::from_fn(80, 60, |x, y| {
            image::Rgba([(x * 3) as u8, (y * 4) as u8, 120, 255])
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
            .filter(|e| e.meta().category == Category::Glass)
            .collect();
        assert_eq!(all.len(), 13);
        for e in all {
            let m = e.meta();
            let p = defaults(m.controls);
            let a = e.apply(&img, &ctx(0.0), &p);
            assert_eq!(a.dimensions(), img.dimensions(), "{}", m.id);
            assert_ne!(a.as_raw(), img.as_raw(), "{} changes the picture", m.id);
            if m.animated() {
                let b = e.apply(&img, &ctx(0.3), &p);
                assert_ne!(a.as_raw(), b.as_raw(), "{} moves", m.id);
            }
        }
    }
}
