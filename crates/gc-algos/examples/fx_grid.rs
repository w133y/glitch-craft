//! A grid of effect variants for a manual check:
//! `cargo run --release -p gc-algos --example fx_grid -- <variants.json> <out.png> [width] [columns]`.
//! JSON — an array of `{"photo": path, "effect": id, "params": {...}, "palette": "#000 #fff …",
//! "phase": 0.3}`; each variant is its own tile (params on top of the defaults).
use gc_algos::{EffectSettings, get, run};
use gc_core::ParamMap;
use gc_core::params::{defaults, sanitize};
use gc_palette::{Palette, find_builtin};
use image::imageops::FilterType;
use serde_json::Value;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let variants: Vec<Value> =
        serde_json::from_str(&std::fs::read_to_string(&args[0]).expect("json")).expect("parse");
    let w: u32 = args.get(2).map_or(360, |s| s.parse().unwrap());
    let cols: u32 = args.get(3).map_or(4, |s| s.parse().unwrap());
    let mut tiles = Vec::new();
    for v in &variants {
        let src = image::open(v["photo"].as_str().expect("photo"))
            .expect("open")
            .to_rgba8();
        let h = w * src.height() / src.width();
        let src = image::imageops::resize(&src, w, h, FilterType::Triangle);
        let id = v["effect"].as_str().expect("effect");
        let e = get(id).expect("effect id");
        let mut p = defaults(e.meta().controls);
        if let Some(o) = v.get("params") {
            let extra: ParamMap = serde_json::from_value(o.clone()).expect("params");
            p.0.extend(extra.0);
        }
        let p = sanitize(e.meta().controls, &p);
        let palette = match v.get("palette").and_then(Value::as_str) {
            Some(s) if s.starts_with('#') => Palette::from_hex_list("x", "x", s),
            Some(s) => find_builtin(s).expect("palette").clone(),
            None => find_builtin("Green Phosphor").unwrap().clone(),
        };
        let s = EffectSettings {
            palette,
            phase: v.get("phase").and_then(Value::as_f64).unwrap_or(0.0) as f32,
            seed: 1,
            ..Default::default()
        };
        let t = std::time::Instant::now();
        tiles.push(run(e, &src, &s, &p));
        eprintln!("{id:16} {:?}", t.elapsed());
    }
    let th = tiles.iter().map(|t| t.height()).max().unwrap_or(1);
    let rows = (tiles.len() as u32).div_ceil(cols);
    let mut sheet = image::RgbaImage::new(w * cols, th * rows);
    for (i, t) in tiles.iter().enumerate() {
        let (x, y) = ((i as u32 % cols) * w, (i as u32 / cols) * th);
        image::imageops::replace(&mut sheet, t, x as i64, y as i64);
    }
    sheet.save(&args[1]).expect("save");
}
