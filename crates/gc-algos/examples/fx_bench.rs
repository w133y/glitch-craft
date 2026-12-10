//! Render time of every effect with its default settings:
//! `cargo run --release -p gc-algos --example fx_bench -- <photo> [width] [filter]`.
//! The photo is scaled to `width` (1920 by default); the best of three runs, slowest first.
use gc_algos::{EffectSettings, all, run};
use gc_core::params::defaults;
use gc_palette::find_builtin;
use image::imageops::FilterType;
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let photo = image::open(&args[0]).expect("open").to_rgba8();
    let w: u32 = args.get(1).map_or(1920, |s| s.parse().expect("width"));
    let filter = args.get(2).cloned().unwrap_or_default();
    let h = w * photo.height() / photo.width();
    let src = image::imageops::resize(&photo, w, h, FilterType::Triangle);
    let s = EffectSettings {
        palette: find_builtin("Green Phosphor").expect("palette").clone(),
        seed: 1,
        ..Default::default()
    };
    let mut rows = Vec::new();
    let total = Instant::now();
    for e in all() {
        let m = e.meta();
        if !m.id.contains(filter.as_str()) {
            continue;
        }
        let p = defaults(m.controls);
        let mut best = f64::MAX;
        for _ in 0..3 {
            let t = Instant::now();
            std::hint::black_box(run(*e, &src, &s, &p));
            best = best.min(t.elapsed().as_secs_f64());
        }
        rows.push((best * 1000.0, m.id));
    }
    rows.sort_by(|a, b| b.0.total_cmp(&a.0));
    let sum: f64 = rows.iter().map(|r| r.0).sum();
    for (ms, id) in &rows {
        println!("{ms:9.1} ms  {id}");
    }
    println!(
        "{} effects at {w}x{h}: {sum:.0} ms (best runs), {:.1} s wall",
        rows.len(),
        total.elapsed().as_secs_f64()
    );
}
