//! Ручна перевірка пресетів: `cargo run --release -p gc-app --example presets_sheet -- <фото> <тека>`.
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let src = image::open(&a[0]).expect("open").to_rgba8();
    let src = gc_app::thumbs::thumb_source(&src, 900, 600);
    for p in gc_app::presets::BUILTIN {
        let mut d = gc_core::Document::new(src.clone());
        d.layers = (p.layers)();
        let r = gc_algos::Renderer::new(1 << 28).render(&d);
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        r.image.save(format!("{}/{}.png", a[1], p.key)).unwrap();
    }
}
