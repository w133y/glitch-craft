//! Manual check: `cargo run -p gc-algos --example render -- <id> <out.png> [key=value ...]`
//! Special keys: palette=<name>, depth=<n>, dpi=<n>, lum=<f>, src=<file>. Without src — a 256×256 test gradient.
use gc_algos::{EffectSettings, get, run};
use gc_core::{Image, ParamMap};
use gc_palette::find_builtin;
use image::Rgba;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (id, out) = (&args[0], &args[1]);
    let effect = get(id).unwrap_or_else(|| panic!("unknown effect {id}"));
    let mut s = EffectSettings {
        palette: find_builtin("8 Primaries").unwrap().clone(),
        ..Default::default()
    };
    let mut p = ParamMap::new();
    let mut src: Option<Image> = None;
    for kv in &args[2..] {
        let (k, v) = kv.split_once('=').expect("key=value");
        match k {
            "palette" => s.palette = find_builtin(v).expect("palette").clone(),
            "depth" => s.color_depth = v.parse().unwrap(),
            "dpi" => s.dpi_scale = v.parse().unwrap(),
            "lum" => s.lum_threshold = v.parse().unwrap(),
            "src" => src = Some(image::open(v).expect("open").to_rgba8()),
            _ => {
                match v {
                    "true" | "false" => p.set(k, v == "true"),
                    _ => match v.parse::<f64>() {
                        Ok(n) => p.set(k, n),
                        Err(_) => p.set(k, v),
                    },
                };
            }
        }
    }
    let src = src.unwrap_or_else(|| {
        Image::from_fn(256, 256, |x, y| {
            let (t, u) = (x as f32 / 255.0, y as f32 / 255.0);
            let ch = |n: f32| {
                let k = (n + u * 6.0) % 6.0;
                t - t * 0.75 * k.min(4.0 - k).clamp(0.0, 1.0)
            };
            Rgba([
                (ch(5.0) * 255.0) as u8,
                (ch(3.0) * 255.0) as u8,
                (ch(1.0) * 255.0) as u8,
                255,
            ])
        })
    });
    let t = std::time::Instant::now();
    let img = run(effect, &src, &s, &p);
    eprintln!("{id}: {:?}", t.elapsed());
    img.save(out).unwrap();
}
