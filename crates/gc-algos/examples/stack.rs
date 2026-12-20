//! Manual check of layers and post effects.
//! `stack <out.png> [src=<file>]` — a demo layer stack;
//! `fx <out.png> [src=<file>] block.key=value ...` — PostFx (the adjust/tint/chromatic/jpeg/glow blocks
//! turn on automatically when mentioned), `adj <out.png> key=value ...` — an Adjustments layer.
use gc_algos::Renderer;
use gc_algos::postfx::apply_post;
use gc_core::{
    Adjustments, BlendMode, Document, EffectInstance, Image, ImageLayer, Layer, LayerKind, Mask,
    PostFx,
};
use image::Rgba;
use serde_json::Value;

fn demo_src() -> Image {
    Image::from_fn(256, 256, |x, y| {
        let (t, u) = (x as f32 / 255.0, y as f32 / 255.0);
        let ch = |n: f32| {
            let k = (n + u * 6.0) % 6.0;
            t - t * 0.75 * k.min(4.0 - k).clamp(0.0, 1.0)
        };
        let (dx, dy) = (x as f32 - 128.0, y as f32 - 110.0);
        let disk = (dx * dx + dy * dy).sqrt() < 26.0;
        let dot = (x % 64 == 32) && (y % 64 == 32) || (x % 64 == 33 && y % 64 == 32);
        if disk || dot {
            return Rgba([255, 250, 235, 255]);
        }
        Rgba([
            (ch(5.0) * 200.0) as u8,
            (ch(3.0) * 200.0) as u8,
            (ch(1.0) * 200.0) as u8,
            255,
        ])
    })
}

fn parse(v: &str) -> Value {
    match v {
        "true" | "false" => Value::Bool(v == "true"),
        _ => v
            .parse::<f64>()
            .map(|n| serde_json::json!(n))
            .unwrap_or_else(|_| Value::String(v.into())),
    }
}

fn set_path(root: &mut Value, path: &str, v: Value) {
    let mut cur = root;
    let parts: Vec<&str> = path.split('.').collect();
    for p in &parts[..parts.len() - 1] {
        cur = cur.get_mut(*p).unwrap_or_else(|| panic!("no field {p}"));
        cur["enabled"] = Value::Bool(true);
    }
    let last = parts[parts.len() - 1];
    assert!(cur.get(last).is_some(), "no field {path}");
    cur[last] = v;
}

fn stack(src: Image) -> Document {
    let (w, h) = src.dimensions();
    let mut d = Document::new(src);
    let mut fs = EffectInstance::new("atkinson");
    fs.palette = gc_palette::find_builtin("Synthwave").unwrap().clone();
    fs.post.glow.enabled = true;
    fs.post.glow.threshold = 60.0;
    let base = Layer::new(1, "atkinson+glow", LayerKind::Effect(Box::new(fs)));
    let mut ht = Layer::new(
        2,
        "halftone",
        LayerKind::Effect(Box::new(EffectInstance::new("halftone"))),
    );
    ht.blend = BlendMode::Multiply;
    let mut m = Mask::filled(w, h, 0);
    for y in 0..h {
        for x in 0..w {
            m.set(x, y, (x * 255 / w.max(1)) as u8);
        }
    }
    ht.mask = Some(m);
    let mut glitch = EffectInstance::new("data-corruption");
    glitch.seed = 3;
    glitch.post.chromatic.enabled = true;
    glitch.post.chromatic.max_displace = 6.0;
    glitch.post.chromatic.red = 100.0;
    glitch.post.chromatic.blue = 0.0;
    let g = Layer::new(3, "data-corruption", LayerKind::Effect(Box::new(glitch)));
    let adj = Layer::new(
        4,
        "contrast",
        LayerKind::Adjustment(Adjustments {
            contrast: 140.0,
            ..Default::default()
        }),
    );
    let mut grp = Layer::new(
        5,
        "group",
        LayerKind::Group {
            children: vec![g, adj],
            isolated: false,
        },
    );
    grp.blend = BlendMode::Screen;
    grp.opacity = 0.6;
    let pic = Layer::new(
        6,
        "stamp",
        LayerKind::Image(ImageLayer {
            image: Image::from_fn(60, 30, |x, _| Rgba([255, 255, 255, (x * 4) as u8])).into(),
            x: 20,
            y: h as i32 - 50,
            frame: None,
            round: 0.0,
        }),
    );
    d.layers = vec![base, ht, grp, pic];
    d.next_id = 7;
    d
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (mode, out) = (&args[0], &args[1]);
    let mut src = demo_src();
    let mut kv = Vec::new();
    for a in &args[2..] {
        let (k, v) = a.split_once('=').expect("key=value");
        if k == "src" {
            src = image::open(v).expect("open").to_rgba8();
        } else {
            kv.push((k.to_string(), parse(v)));
        }
    }
    let t = std::time::Instant::now();
    let img = match mode.as_str() {
        "stack" => {
            let mut r = Renderer::new(1 << 30);
            let res = r.render(&stack(src));
            assert!(res.errors.is_empty(), "{:?}", res.errors);
            (*res.image).clone()
        }
        "fx" => {
            let mut v = serde_json::to_value(PostFx::default()).unwrap();
            for (k, val) in kv {
                set_path(&mut v, &k, val);
            }
            apply_post(&src, &serde_json::from_value(v).unwrap(), 1)
        }
        "adj" => {
            let mut v = serde_json::to_value(Adjustments::default()).unwrap();
            for (k, val) in kv {
                set_path(&mut v, &k, val);
            }
            gc_algos::adjust::apply_adjustments(&src, &serde_json::from_value(v).unwrap())
        }
        m => panic!("unknown mode {m}"),
    };
    eprintln!("{mode}: {:?}", t.elapsed());
    img.save(out).unwrap();
}
