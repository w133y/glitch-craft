//! "Formula": an effect written by the user — a few lines run for every pixel (see [`lang`]).
//! The code is compiled once per render and run on the rows in parallel; code with a mistake
//! leaves the picture as it is (the inspector shows the mistake under the code).
pub mod lang;

use crate::{Category, Effect, EffectCtx, EffectMeta, Features};
use gc_core::params::{slider, text, toggle};
use gc_core::{Image, ParamMap};
use lang::{Env, INPUTS, Program};
use rayon::prelude::*;

pub const ID: &str = "formula";

/// What a new Formula layer starts with: a colour split that waves with the rows.
pub const EXAMPLE: &str = "\
// r g b a: this pixel (0…1). x y: where it is, u v: the same 0…1 across.
// p1…p4: the sliders. t: the animation, 0…1. pickr(dx, dy): a neighbour's red.
let shift = p1 * 20 * sin(v * 30 + t * 6.283)
r = pickr(shift, 0)
b = pickb(-shift, 0)
g *= mix(1, step(0.5, fract(y / 3)), p2)";

static META: EffectMeta = EffectMeta {
    id: ID,
    name: "Formula",
    category: Category::Special,
    description: "Your own effect: a few lines of arithmetic run for every pixel.",
    features: Features {
        palette: true,
        depth: true,
        dpi: true,
        lum: false,
    },
    controls: &[
        text("code", "Code", EXAMPLE, lang::MAX_LEN, true),
        slider("p1", "P1", 0.0, 1.0, 0.01, 0.5).within(-1e6, 1e6),
        slider("p2", "P2", 0.0, 1.0, 0.01, 0.5).within(-1e6, 1e6),
        slider("p3", "P3", 0.0, 1.0, 0.01, 0.5).within(-1e6, 1e6),
        slider("p4", "P4", 0.0, 1.0, 0.01, 0.5).within(-1e6, 1e6),
        text("sliders", "Slider names", "", 120, false),
        toggle("snap", "Snap to palette", false),
    ],
};

pub struct Formula;

/// The code's mistake, if it has one.
pub fn check(code: &str) -> Option<lang::Error> {
    lang::compile(code).err()
}

/// Whether the code moves with the animation (it reads `t`).
pub fn uses_time(code: &str) -> bool {
    lang::compile(code).is_ok_and(|p| p.uses_time)
}

/// The names of the sliders `p1`…`p4` given in "Slider names" (empty — the slider's own).
pub fn slider_names(p: &ParamMap) -> [String; 4] {
    let mut out: [String; 4] = Default::default();
    for (o, n) in out.iter_mut().zip(p.text("sliders").split(',')) {
        *o = n.trim().to_string();
    }
    out
}

/// The picture as a running program sees it around one pixel.
struct At<'a> {
    img: &'a Image,
    x: u32,
    y: u32,
    seed: u64,
    /// Lengths in the program are in the pixels the settings were chosen on.
    k: f32,
}

impl Env for At<'_> {
    fn sample(&self, dx: f32, dy: f32) -> [f32; 4] {
        let (w, h) = (self.img.width() as i64, self.img.height() as i64);
        let off = |d: f32| {
            let v = (d * self.k).round();
            if v.is_finite() {
                v.clamp(-1e6, 1e6) as i64
            } else {
                0
            }
        };
        let sx = (self.x as i64 + off(dx)).clamp(0, w - 1) as u32;
        let sy = (self.y as i64 + off(dy)).clamp(0, h - 1) as u32;
        let p = self.img.get_pixel(sx, sy);
        p.0.map(|c| c as f32 / 255.0)
    }

    fn cell(&self) -> (u32, u32, u64) {
        (self.x, self.y, self.seed)
    }
}

fn byte(v: f32) -> u8 {
    if v.is_nan() {
        0
    } else {
        (v.clamp(0.0, 1.0) * 255.0).round() as u8
    }
}

impl Effect for Formula {
    fn meta(&self) -> &EffectMeta {
        &META
    }

    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let Ok(prog) = lang::compile(p.text("code")) else {
            return img.clone();
        };
        run(&prog, img, ctx, p)
    }
}

fn run(prog: &Program, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
    let (w, h) = img.dimensions();
    let k = if ctx.scale.is_finite() && ctx.scale > 0.0 {
        ctx.scale
    } else {
        1.0
    };
    let sliders = ["p1", "p2", "p3", "p4"].map(|s| p.num(s) as f32);
    let snap = p.flag("snap").then(|| ctx.palette.lookup());
    let mut out = img.clone();
    let row = w as usize * 4;
    out.as_mut()
        .par_chunks_mut(row.max(1))
        .enumerate()
        .for_each(|(y, line)| {
            let mut vars = vec![0.0f32; prog.slots()];
            for x in 0..w {
                let s = img.get_pixel(x, y as u32).0.map(|c| c as f32 / 255.0);
                let inputs = [
                    s[0],
                    s[1],
                    s[2],
                    s[3],
                    x as f32 / k,
                    y as f32 / k,
                    (x as f32 + 0.5) / w as f32,
                    (y as f32 + 0.5) / h as f32,
                    w as f32 / k,
                    h as f32 / k,
                    ctx.phase,
                    crate::util::luma([s[0], s[1], s[2]]),
                    (ctx.seed % 1_000_000) as f32,
                    sliders[0],
                    sliders[1],
                    sliders[2],
                    sliders[3],
                    std::f32::consts::PI,
                ];
                vars[..INPUTS.len()].copy_from_slice(&inputs);
                vars[INPUTS.len()..].fill(0.0);
                prog.run(
                    &mut vars,
                    &At {
                        img,
                        x,
                        y: y as u32,
                        seed: ctx.seed,
                        k,
                    },
                );
                let mut c = [vars[0], vars[1], vars[2]];
                if let Some(l) = &snap {
                    let i = l.index(c.map(|v| if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) }));
                    c = l.color_f32(i);
                }
                let o = &mut line[x as usize * 4..x as usize * 4 + 4];
                o.copy_from_slice(&[byte(c[0]), byte(c[1]), byte(c[2]), byte(vars[lang::A])]);
            }
        });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use gc_core::params::{defaults, sanitize};

    fn photo(w: u32, h: u32) -> Image {
        Image::from_fn(w, h, |x, y| {
            image::Rgba([(x * 255 / w) as u8, (y * 255 / h) as u8, 90, 200])
        })
    }

    fn run_code(code: &str, img: &Image, phase: f32) -> Image {
        let pal = gc_palette::builtin()[0].clone();
        let ctx = EffectCtx {
            palette: &pal,
            seed: 3,
            phase,
            accel: None,
            scale: 1.0,
            objects: None,
            probe: None,
        };
        let p = sanitize(META.controls, &defaults(META.controls).with("code", code));
        Formula.apply(img, &ctx, &p)
    }

    #[test]
    fn the_example_works_and_moves() {
        assert!(check(EXAMPLE).is_none(), "{:?}", check(EXAMPLE));
        assert!(uses_time(EXAMPLE));
        let img = photo(64, 48);
        let a = run_code(EXAMPLE, &img, 0.0);
        assert_ne!(a, img);
        assert_ne!(a, run_code(EXAMPLE, &img, 0.25));
    }

    #[test]
    fn untouched_channels_and_alpha_stay() {
        let img = photo(20, 10);
        assert_eq!(run_code("", &img, 0.0), img);
        let out = run_code("r = 1 - r\na = 1", &img, 0.0);
        for (s, o) in img.pixels().zip(out.pixels()) {
            assert_eq!(o.0, [255 - s[0], s[1], s[2], 255]);
        }
        // u and v go across the picture; pick reads neighbours and stops at the edge.
        let out = run_code("r = u; g = v; b = pickb(-1000, 0)", &img, 0.0);
        assert_eq!(out.get_pixel(0, 0).0[..3], [6, 13, 90]);
        assert_eq!(out.get_pixel(19, 9).0[..3], [249, 242, 90]);
        let shifted = run_code("r = pickr(1, 0)", &img, 0.0);
        assert_eq!(shifted.get_pixel(3, 2)[0], img.get_pixel(4, 2)[0]);
        assert_eq!(shifted.get_pixel(19, 2)[0], img.get_pixel(19, 2)[0]);
    }

    #[test]
    fn a_mistake_leaves_the_picture() {
        let img = photo(8, 8);
        assert_eq!(run_code("r = q", &img, 0.0), img);
        assert_eq!(check("r = q").unwrap().line, 1);
        // Impossible values become black, not a crash.
        let out = run_code("r = sqrt(-1); g = 1 / 0; b = log(0)", &img, 0.0);
        assert_eq!(out.get_pixel(1, 1).0[..3], [0, 255, 0]);
    }

    #[test]
    fn snapping_uses_only_palette_colours() {
        let img = photo(16, 16);
        let pal = gc_palette::builtin()[0].clone();
        let ctx = EffectCtx {
            palette: &pal,
            seed: 0,
            phase: 0.0,
            accel: None,
            scale: 1.0,
            objects: None,
            probe: None,
        };
        let p = sanitize(
            META.controls,
            &defaults(META.controls)
                .with("code", "r = u")
                .with("snap", true),
        );
        let out = Formula.apply(&img, &ctx, &p);
        let cols: Vec<[u8; 3]> = pal.colors.iter().map(|c| [c.0, c.1, c.2]).collect();
        assert!(out.pixels().all(|q| cols.contains(&[q[0], q[1], q[2]])));
    }

    #[test]
    fn slider_names_come_from_one_line() {
        let p = ParamMap::new().with("sliders", " Strength, Size ,,Speed, extra");
        assert_eq!(
            slider_names(&p),
            ["Strength", "Size", "", "Speed"].map(String::from)
        );
        assert_eq!(slider_names(&ParamMap::new()), <[String; 4]>::default());
    }
}
