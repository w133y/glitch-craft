//! How well effects keep their look at a higher resolution:
//! `cargo run --release -p gc-algos --example px_audit -- <photo> [width] [effect,effect…]`.
//! For each effect, the render at 1× is compared with the render at 2× with `res_scale` 2
//! (downscaled back, both blurred). Then each slider is tried doubled and halved on top:
//! one that brings the 2× render noticeably closer is still missing its unit.
use gc_algos::{EffectSettings, all, run, util};
use gc_core::params::{Control, ParamValue, sanitize};
use gc_core::{Image, ParamMap};
use gc_palette::find_builtin;
use image::imageops::FilterType;

/// Mean absolute RGB difference (0–255) after a blur that hides grain and pattern phase.
fn diff(a: &Image, b: &Image) -> f64 {
    let blur = |i: &Image| {
        let buf: Vec<[f32; 3]> = i
            .pixels()
            .map(|p| [p.0[0] as f32, p.0[1] as f32, p.0[2] as f32])
            .collect();
        util::gaussian_rgb(&buf, i.width(), i.height(), 2.0)
    };
    let (a, b) = (blur(a), blur(b));
    let mut s = 0f64;
    for (p, q) in a.iter().zip(&b) {
        for c in 0..3 {
            s += (p[c] - q[c]).abs() as f64;
        }
    }
    s / (a.len() * 3) as f64
}

fn scaled(p: &ParamMap, id: &str, k: f64) -> ParamMap {
    let mut p = p.clone();
    if let Some(ParamValue::Num(v)) = p.0.get_mut(id) {
        *v *= k;
    }
    p
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let photo = image::open(&args[0]).expect("photo").to_rgba8();
    let w: u32 = args.get(1).map_or(240, |a| a.parse().expect("width"));
    let only: Option<Vec<&str>> = args.get(2).map(|a| a.split(',').collect());
    let h = w * photo.height() / photo.width();
    let one = image::imageops::resize(&photo, w, h, FilterType::Lanczos3);
    // As in the high-quality export: the same picture enlarged, no new detail.
    let two = image::imageops::resize(&one, w * 2, h * 2, FilterType::Lanczos3);
    let s1 = EffectSettings {
        palette: find_builtin("Green Phosphor").unwrap().clone(),
        seed: 7,
        ..Default::default()
    };
    let s2 = EffectSettings {
        res_scale: 2.0,
        ..s1.clone()
    };
    for e in all() {
        let m = e.meta();
        if only.as_ref().is_some_and(|o| !o.contains(&m.id)) {
            continue;
        }
        let p = sanitize(m.controls, &ParamMap::default());
        let r1 = run(*e, &one, &s1, &p);
        let back = |s: &EffectSettings, p2: &ParamMap| {
            diff(&r1, &util::downscale_box(&run(*e, &two, s, p2), 2))
        };
        let raw = back(&s1, &p);
        let base = back(&s2, &p);
        let mut hints = Vec::new();
        for d in m.controls {
            if !matches!(d.control, Control::Slider { .. }) {
                continue;
            }
            for (k, tag) in [(2.0, "px"), (0.5, "per_px")] {
                let v = back(&s2, &scaled(&p, d.id, k));
                if v < base * 0.85 && base - v > 0.4 {
                    hints.push(format!("{}:{tag}={v:.1}", d.id));
                }
            }
        }
        println!(
            "{}\traw={raw:.1}\tscaled={base:.1}\t{}",
            m.id,
            hints.join(" ")
        );
    }
}
