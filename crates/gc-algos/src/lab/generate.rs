//! Generators: draw their own picture over the photo (or on a background) and blend
//! like regular layers. The first one is tree branches.
use super::{Src, TAU, mix3, pct, ramp_colors, render, smoothstep};
use crate::{Category, Effect, EffectCtx, EffectMeta, Features};
use gc_core::params::{dropdown, slider};
use gc_core::{Image, ParamMap};
use std::f32::consts::PI;

/// A simple deterministic generator (xorshift).
struct Rng(u64);

impl Rng {
    fn f(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
    fn r(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.f()
    }
}

/// A raster with coverage and a "tag" (what is drawn there) for each pixel.
struct Canvas {
    w: usize,
    h: usize,
    cov: Vec<f32>,
    tag: Vec<f32>,
    /// How many segments are already drawn (a guard against too dense trees).
    count: usize,
}

impl Canvas {
    fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            cov: vec![0.0; w * h],
            tag: vec![0.0; w * h],
            count: 0,
        }
    }

    /// A capsule segment with radii `r0`→`r1`; thinner than a pixel — semi-transparent.
    #[allow(clippy::too_many_arguments)]
    fn capsule(&mut self, x0: f32, y0: f32, r0: f32, x1: f32, y1: f32, r1: f32, tag: f32) {
        let rm = r0.max(r1).max(0.5);
        let bx0 = ((x0.min(x1) - rm - 1.0).floor().max(0.0)) as usize;
        let by0 = ((y0.min(y1) - rm - 1.0).floor().max(0.0)) as usize;
        let bx1 = ((x0.max(x1) + rm + 1.0).ceil() as isize).min(self.w as isize - 1);
        let by1 = ((y0.max(y1) + rm + 1.0).ceil() as isize).min(self.h as isize - 1);
        if bx1 < 0 || by1 < 0 {
            return;
        }
        let (bx1, by1) = (bx1 as usize, by1 as usize);
        self.count += 1;
        let (dx, dy) = (x1 - x0, y1 - y0);
        let ll = (dx * dx + dy * dy).max(1e-6);
        for y in by0..=by1 {
            for x in bx0..=bx1 {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let t = (((px - x0) * dx + (py - y0) * dy) / ll).clamp(0.0, 1.0);
                let (qx, qy) = (x0 + dx * t - px, y0 + dy * t - py);
                let d = (qx * qx + qy * qy).sqrt();
                let r = r0 + (r1 - r0) * t;
                let a = (r.max(0.5) - d + 0.5).clamp(0.0, 1.0) * (r / 0.5).min(1.0);
                let i = y * self.w + x;
                if a > self.cov[i] {
                    self.cov[i] = a;
                    self.tag[i] = tag;
                }
            }
        }
    }

    /// A leaf: a pointed ellipse along angle `a`.
    fn leaf(&mut self, x: f32, y: f32, a: f32, len: f32, tag: f32) {
        let (c, s) = (a.cos(), a.sin());
        let n = 5;
        for i in 0..n {
            let t0 = i as f32 / n as f32;
            let t1 = (i + 1) as f32 / n as f32;
            let r = |t: f32| (PI * t).sin() * len * 0.28;
            self.capsule(
                x + c * len * t0,
                y + s * len * t0,
                r(t0),
                x + c * len * t1,
                y + s * len * t1,
                r(t1),
                tag,
            );
        }
    }
}

// ---------- Tree branches ----------

pub struct TreeBranches;

static TREE_META: EffectMeta = EffectMeta {
    id: "tree-branches",
    name: "Tree Branches",
    category: Category::Generate,
    description: "Grows branching trees: set how dense they are, how many side branches sprout, where they lean and how the trunk thickens. Branches sway gently in animation.",
    features: Features {
        palette: true,
        depth: false,
        dpi: false,
        lum: false,
    },
    controls: &[
        dropdown(
            "origin",
            "Grow From",
            &["bottom", "top", "left", "right", "center", "corners"],
            "bottom",
        ),
        slider("trunks", "Trunks", 1.0, 12.0, 1.0, 1.0),
        slider("levels", "Levels", 1.0, 9.0, 1.0, 6.0),
        slider("branches", "Side Branches", 0.0, 6.0, 1.0, 3.0),
        slider("density", "Density", 0.0, 100.0, 1.0, 70.0),
        dropdown(
            "side",
            "Branch Side",
            &["both", "alternate", "left", "right"],
            "alternate",
        ),
        slider("spread", "Spread", 5.0, 90.0, 1.0, 40.0),
        slider("direction", "Direction", -180.0, 180.0, 1.0, 0.0),
        slider("tropism", "Pull", 0.0, 100.0, 1.0, 15.0),
        slider("length", "Length", 10.0, 100.0, 1.0, 50.0),
        slider("ratio", "Length Ratio", 40.0, 95.0, 1.0, 72.0),
        slider("thickness", "Thickness", 1.0, 100.0, 1.0, 40.0).within(0.0, 2000.0),
        slider("thickening", "Thickening", 0.0, 100.0, 1.0, 60.0).within(-100.0, 180.0),
        slider("wiggle", "Wiggle", 0.0, 100.0, 1.0, 35.0),
        dropdown(
            "leaves",
            "Leaves",
            &["none", "leaves", "blossom", "dots"],
            "none",
        ),
        slider("leafAmount", "Leaf Amount", 0.0, 100.0, 1.0, 50.0),
        dropdown(
            "color",
            "Color",
            &["palette", "white", "black", "image"],
            "palette",
        ),
        dropdown(
            "background",
            "Background",
            &["photo", "dimmed", "black", "white"],
            "photo",
        ),
        slider("sway", "Sway", 0.0, 100.0, 1.0, 30.0),
        slider("speed", "Speed", -5.0, 6.0, 1.0, 1.0),
        slider("variant", "Variant", 0.0, 99.0, 1.0, 0.0),
    ],
};

/// Growth parameters shared by all branches.
struct Grow {
    levels: u32,
    branches: f32,
    density: f32,
    side: u8,
    spread: f32,
    /// Offset of the attraction direction from the trunk axis (0 — they grow "from the root").
    dir: f32,
    pull: f32,
    ratio: f32,
    wratio: f32,
    wiggle: f32,
    leaves: u8,
    leaf_amount: f32,
    leaf_len: f32,
    sway: f32,
    phase: f32,
    budget: usize,
}

/// Turn angle `a` towards `b` by fraction `k` along the shortest way.
fn turn_to(a: f32, b: f32, k: f32) -> f32 {
    let d = (b - a + PI).rem_euclid(TAU) - PI;
    a + d * k
}

#[allow(clippy::too_many_arguments)]
fn grow(
    cv: &mut Canvas,
    g: &Grow,
    rng: &mut Rng,
    x: f32,
    y: f32,
    angle: f32,
    len: f32,
    width: f32,
    level: u32,
    home: f32,
    flip: &mut bool,
) {
    if cv.count >= g.budget || len < 1.0 {
        return;
    }
    let steps = 7;
    let step = len / steps as f32;
    // Sway: the tips (deeper levels) sway more; the cycle is seamless.
    let off = rng.f() * TAU;
    let sway =
        g.sway * (0.25 + level as f32 * 0.35) * (TAU * g.phase + off + level as f32 * 0.6).sin();
    let mut a = angle + sway * 0.06;
    let (mut px, mut py) = (x, y);
    let tip_w = width * g.wratio;
    let mut pts = Vec::with_capacity(steps + 1);
    pts.push((px, py, a, width));
    for i in 0..steps {
        a += rng.r(-1.0, 1.0) * g.wiggle * 0.35;
        if g.pull > 0.0 {
            a = turn_to(a, home + g.dir, g.pull * 0.08);
        }
        a += sway * 0.012;
        let (nx, ny) = (px + a.cos() * step, py + a.sin() * step);
        let t1 = (i + 1) as f32 / steps as f32;
        let w0 = width + (tip_w - width) * (i as f32 / steps as f32);
        let w1 = width + (tip_w - width) * t1;
        let tag = level as f32 / g.levels.max(1) as f32;
        cv.capsule(px, py, w0, nx, ny, w1, tag);
        px = nx;
        py = ny;
        pts.push((px, py, a, w1));
    }
    let last = level + 1 >= g.levels;
    if last {
        if g.leaves > 0 {
            leaves_on(cv, g, rng, &pts);
        }
        return;
    }
    // Side branches along a branch.
    let n = g.branches.round() as usize;
    for k in 0..n {
        if rng.f() > g.density {
            continue;
        }
        let t = 0.3 + 0.6 * (k as f32 + rng.r(0.2, 0.8)) / n.max(1) as f32;
        let j = ((t * steps as f32) as usize).min(steps);
        let (bx, by, ba, bw) = pts[j];
        let s = match g.side {
            1 => {
                *flip = !*flip;
                if *flip { 1.0 } else { -1.0 }
            }
            2 => -1.0,
            3 => 1.0,
            _ => {
                if rng.f() < 0.5 {
                    -1.0
                } else {
                    1.0
                }
            }
        };
        let ca = ba + s * g.spread * rng.r(0.7, 1.25);
        let cl = len * g.ratio * rng.r(0.6, 0.95) * (1.0 - t * 0.35);
        grow(cv, g, rng, bx, by, ca, cl, bw * 0.8, level + 1, home, flip);
    }
    // The tip continues with a leader and, if dense, a fork.
    let (tx, ty, ta, tw) = pts[steps];
    let fork = rng.f() < g.density * 0.6;
    if fork {
        let d = g.spread * rng.r(0.35, 0.7);
        grow(
            cv,
            g,
            rng,
            tx,
            ty,
            ta - d,
            len * g.ratio,
            tw,
            level + 1,
            home,
            flip,
        );
        let l2 = len * g.ratio * rng.r(0.75, 1.0);
        grow(
            cv,
            g,
            rng,
            tx,
            ty,
            ta + d,
            l2,
            tw * 0.9,
            level + 1,
            home,
            flip,
        );
    } else {
        let la = ta + rng.r(-0.15, 0.15);
        grow(
            cv,
            g,
            rng,
            tx,
            ty,
            la,
            len * g.ratio,
            tw,
            level + 1,
            home,
            flip,
        );
    }
}

fn leaves_on(cv: &mut Canvas, g: &Grow, rng: &mut Rng, pts: &[(f32, f32, f32, f32)]) {
    let n = (g.leaf_amount * 8.0).round() as usize;
    for _ in 0..n {
        let j = ((rng.r(0.25, 1.0) * (pts.len() - 1) as f32) as usize).min(pts.len() - 1);
        let (x, y, a, _) = pts[j];
        let s = if rng.f() < 0.5 { -1.0 } else { 1.0 };
        let la = a + s * rng.r(0.5, 1.1);
        let len = g.leaf_len * rng.r(0.7, 1.2);
        match g.leaves {
            3 => cv.capsule(x, y, len * 0.22, x, y, len * 0.22, 2.0),
            2 => {
                // A flower: five petals around a point.
                let r0 = rng.r(0.0, TAU);
                for k in 0..5 {
                    let pa = r0 + k as f32 * TAU / 5.0;
                    cv.leaf(x, y, pa, len * 0.55, 3.0);
                }
            }
            _ => cv.leaf(x, y, la, len, 2.0),
        }
    }
}

impl Effect for TreeBranches {
    fn meta(&self) -> &EffectMeta {
        &TREE_META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let (w, h) = img.dimensions();
        if w < 2 || h < 2 {
            return img.clone();
        }
        let (wf, hf) = (w as f32, h as f32);
        let side = wf.min(hf);
        let levels = p.num("levels").round().clamp(1.0, 9.0) as u32;
        let speed = crate::motion::speed_of(p);
        let thick = pct(p, "thickening");
        let g = Grow {
            levels,
            branches: p.num("branches") as f32,
            density: pct(p, "density"),
            side: match p.text("side") {
                "alternate" => 1,
                "left" => 2,
                "right" => 3,
                _ => 0,
            },
            spread: (p.num("spread") as f32).to_radians(),
            // 0° — along the trunk, positive — clockwise.
            dir: (p.num("direction") as f32).to_radians(),
            pull: pct(p, "tropism"),
            ratio: pct(p, "ratio"),
            // Thickening: at each level a branch gets thinner faster.
            wratio: 0.85 - 0.45 * thick,
            wiggle: pct(p, "wiggle"),
            leaves: match p.text("leaves") {
                "leaves" => 1,
                "blossom" => 2,
                "dots" => 3,
                _ => 0,
            },
            leaf_amount: pct(p, "leafAmount"),
            leaf_len: side * 0.025,
            sway: pct(p, "sway"),
            phase: (ctx.phase * speed).fract(),
            budget: 120_000,
        };
        let trunks = p.num("trunks").round().clamp(1.0, 12.0) as usize;
        let len0 = side * (0.08 + 0.4 * pct(p, "length"));
        let w0 = side * (0.002 + 0.03 * pct(p, "thickness"));
        let seed = ctx.seed
            ^ (p.num("variant").round() as i64 as u64)
                .wrapping_add(1)
                .wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut rng = Rng(seed | 1);
        let mut cv = Canvas::new(w as usize, h as usize);
        let origin = p.text("origin");
        for i in 0..trunks {
            let t = (i as f32 + 0.5) / trunks as f32;
            let jitter = rng.r(-0.3, 0.3) / trunks as f32;
            let (x, y, a) = match origin {
                "top" => (wf * (t + jitter), 0.0, PI * 0.5),
                "left" => (0.0, hf * (t + jitter), 0.0),
                "right" => (wf, hf * (t + jitter), PI),
                "center" => {
                    let a = TAU * t + rng.r(-0.2, 0.2);
                    (wf * 0.5, hf * 0.5, a)
                }
                "corners" => {
                    let (cx, cy) = [(0.0, hf), (wf, hf), (0.0, 0.0), (wf, 0.0)][i % 4];
                    let a = (hf * 0.5 - cy).atan2(wf * 0.5 - cx) + rng.r(-0.25, 0.25);
                    (cx, cy, a)
                }
                _ => (wf * (t + jitter), hf, -PI * 0.5),
            };
            let a = a + rng.r(-0.12, 0.12);
            let mut flip = rng.f() < 0.5;
            grow(&mut cv, &g, &mut rng, x, y, a, len0, w0, 0, a, &mut flip);
        }
        // Colours.
        let cols = ramp_colors(ctx.palette);
        let n = cols.len();
        let (dark, light) = (cols[0], cols[n - 1]);
        let leaf_col = if n > 2 { cols[n * 2 / 3] } else { light };
        let mode = p.text("color");
        let bg = p.text("background");
        let src = Src::new(img);
        let shade = |tag: f32| -> [f32; 3] {
            match mode {
                "white" => [0.95; 3],
                "black" => [0.04; 3],
                _ => {
                    if tag >= 2.5 {
                        [1.0, 0.82, 0.88]
                    } else if tag >= 2.0 {
                        leaf_col
                    } else if bg == "black" || bg == "dimmed" {
                        mix3(mix3(dark, light, 0.35), light, tag)
                    } else {
                        mix3(dark, mix3(dark, light, 0.55), tag)
                    }
                }
            }
        };
        let wu = w as usize;
        render(img, |x, y| {
            let s = src.at(x as i32, y as i32);
            let photo = [s[0], s[1], s[2]];
            let base = match bg {
                "black" => [0.0; 3],
                "white" => [1.0; 3],
                "dimmed" => photo.map(|c| c * 0.3),
                _ => photo,
            };
            let i = y as usize * wu + x as usize;
            let a = cv.cov[i];
            if a <= 0.0 {
                return base;
            }
            let c = if mode == "image" {
                // The photo colour under the branch, a little deeper.
                photo.map(|c| c * 0.8)
            } else {
                shade(cv.tag[i])
            };
            // Light volume: the branch edges are darker.
            let rim = 1.0 - 0.25 * smoothstep(0.6, 1.0, 1.0 - a);
            mix3(base, c.map(|v| v * rim), a)
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::{EffectCtx, registry};
    use gc_core::Image;
    use gc_core::params::defaults;

    fn run(phase: f32, extra: &[(&str, &str)]) -> Image {
        let img = Image::from_pixel(120, 90, image::Rgba([30, 40, 60, 255]));
        let e = registry::get("tree-branches").unwrap();
        let pal = gc_palette::find_builtin("Green Phosphor").unwrap().clone();
        let ctx = EffectCtx {
            palette: &pal,
            seed: 9,
            phase,
            accel: None,
            scale: 1.0,
            objects: None,
            probe: None,
        };
        let mut p = defaults(e.meta().controls);
        for (k, v) in extra {
            p.set(k, *v);
        }
        e.apply(&img, &ctx, &p)
    }

    fn changed(a: &Image) -> usize {
        a.pixels().filter(|p| p.0 != [30, 40, 60, 255]).count()
    }

    #[test]
    fn trees_grow_sway_and_loop() {
        let a = run(0.0, &[]);
        assert!(changed(&a) > 300, "a tree is drawn");
        let b = run(0.25, &[]);
        assert_ne!(a.as_raw(), b.as_raw(), "branches sway");
        let c = run(1.0, &[]);
        assert_eq!(a.as_raw(), c.as_raw(), "the sway loops");
        for o in ["top", "left", "right", "center", "corners"] {
            assert!(changed(&run(0.0, &[("origin", o)])) > 200, "{o}");
        }
        let leaves = run(0.0, &[("leaves", "leaves")]);
        assert!(changed(&leaves) > changed(&a), "leaves add coverage");
    }
}
