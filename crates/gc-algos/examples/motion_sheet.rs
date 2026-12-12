//! Manual check of the Motion effects: `cargo run --release -p gc-algos --example motion_sheet --
//! <photo> <out.png> [width] [palette]` — each effect at phases 0, ⅓, ⅔ in a row.
use gc_algos::{Category, EffectSettings, all, run};
use gc_core::params::defaults;
use gc_palette::find_builtin;
use image::imageops::FilterType;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let w: u32 = args.get(2).map_or(480, |s| s.parse().unwrap());
    let src = image::open(&args[0]).expect("open").to_rgba8();
    let h = w * src.height() / src.width();
    let src = image::imageops::resize(&src, w, h, FilterType::Triangle);
    let pal = find_builtin(args.get(3).map_or("Green Phosphor", |s| s.as_str()))
        .expect("palette")
        .clone();
    let fx: Vec<_> = all()
        .iter()
        .filter(|e| e.meta().category == Category::Motion)
        .collect();
    let phases = [0.0, 1.0 / 3.0, 2.0 / 3.0];
    let mut sheet = image::RgbaImage::new(w * 3, h * fx.len() as u32);
    for (r, e) in fx.iter().enumerate() {
        for (c, &phase) in phases.iter().enumerate() {
            let s = EffectSettings {
                palette: pal.clone(),
                phase,
                seed: 1,
                ..Default::default()
            };
            let t = std::time::Instant::now();
            let out = run(**e, &src, &s, &defaults(e.meta().controls));
            if c == 0 {
                eprintln!("{:20} {:?}", e.meta().id, t.elapsed());
            }
            image::imageops::replace(
                &mut sheet,
                &out,
                (c as u32 * w) as i64,
                (r as u32 * h) as i64,
            );
        }
    }
    sheet.save(&args[1]).expect("save");
}
