//! High-quality export renders a document `k` times larger with `res_scale = k`: every
//! effect should keep its look — the same picture, only sharper. Checked at k = 2: the 2×
//! render, reduced back and slightly blurred, is close to the 1× one.
mod common;
use gc_algos::{EffectSettings, all, run, util};
use gc_core::Image;
use gc_core::params::defaults;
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
    let s: f64 = a
        .iter()
        .zip(&b)
        .map(|(p, q)| (0..3).map(|c| (p[c] - q[c]).abs() as f64).sum::<f64>())
        .sum();
    s / (a.len() * 3) as f64
}

/// Effects whose 2× render may differ more: simulations that grow step by step diverge
/// (the same rules, other threads); engraving lines are thinner than 2 px on the small
/// fixture and alias at 1×; per-pixel white noise survives the blur; interference
/// fringes turn tiny differences of the field into other colours.
const LOOSE: &[(&str, f64)] = &[
    ("mycelium", 30.0),
    ("differential-growth", 25.0),
    ("polarized-light", 25.0),
    ("copper-engraving", 20.0),
    ("random-ordered", 15.0),
];

#[test]
fn effects_keep_their_look_at_twice_the_resolution() {
    let one = common::fixture(192, 192);
    let two = image::imageops::resize(&one, 384, 384, FilterType::Lanczos3);
    let s1 = common::settings();
    let s2 = EffectSettings {
        res_scale: 2.0,
        ..s1.clone()
    };
    let mut report = Vec::new();
    let mut failures = Vec::new();
    for e in all() {
        let id = e.meta().id;
        let p = defaults(e.meta().controls);
        let r1 = run(*e, &one, &s1, &p);
        let r2 = util::downscale_box(&run(*e, &two, &s2, &p), 2);
        let d = diff(&r1, &r2);
        let limit = LOOSE.iter().find(|l| l.0 == id).map_or(10.0, |l| l.1);
        report.push(format!("{id}\t{d:.1}"));
        if d > limit {
            failures.push(format!("{id}: {d:.1} > {limit}"));
        }
    }
    if std::env::var_os("GC_REPORT").is_some() {
        println!("{}", report.join("\n"));
    }
    assert!(
        failures.is_empty(),
        "effects that change at 2×:\n{}",
        failures.join("\n")
    );
}

#[test]
fn the_check_notices_an_effect_that_ignores_the_scale() {
    // Without res_scale a mosaic keeps 10 px blocks on the 2× image — half as coarse.
    let one = common::fixture(192, 192);
    let two = image::imageops::resize(&one, 384, 384, FilterType::Lanczos3);
    let e = gc_algos::get("mosaic").unwrap();
    let p = defaults(e.meta().controls);
    let s = common::settings();
    let r1 = run(e, &one, &s, &p);
    let r2 = util::downscale_box(&run(e, &two, &s, &p), 2);
    assert!(diff(&r1, &r2) > 10.0);
}
