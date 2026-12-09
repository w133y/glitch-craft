//! Швидкість рендеру: `cargo run --release -p gc-app --example render_bench -- <фото>`.
//! Усі вбудовані пресети на кадрі 1920×1080 (без кешу), найкращий з трьох проходів.
use std::time::Instant;

#[global_allocator]
static ALLOC: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() {
    let path = std::env::args().nth(1).expect("photo path");
    let photo = image::open(path).expect("open").to_rgba8();
    let src = image::imageops::resize(&photo, 1920, 1080, image::imageops::FilterType::Triangle);
    let mut best = f64::MAX;
    for _ in 0..3 {
        let t0 = Instant::now();
        for p in gc_app::presets::BUILTIN {
            let mut d = gc_core::Document::new(src.clone());
            d.layers = (p.layers)();
            let r = gc_algos::Renderer::new(0).render(&d);
            assert!(r.errors.is_empty(), "{}: {:?}", p.key, r.errors);
        }
        best = best.min(t0.elapsed().as_secs_f64());
    }
    println!(
        "{} presets at 1920x1080: {:.0} ms",
        gc_app::presets::BUILTIN.len(),
        best * 1000.0
    );
}
