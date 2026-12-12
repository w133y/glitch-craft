//! A 4K benchmark: `cargo run --release -p gc-gpu --example gpubench`.
//! For each operation — CPU, GPU with data transfer and (for key kernels) the pure kernel time
//! on resident buffers (20 dispatches in one submit).
use gc_algos::Accel;
use gc_core::{Adjustments, BlendMode, EpsilonGlow, Image};
use gc_gpu::{Gpu, GpuAccel, Uniforms, groups};
use std::sync::Arc;
use std::time::Instant;

const W: u32 = 3840;
const H: u32 = 2160;

fn src() -> Image {
    Image::from_fn(W, H, |x, y| {
        let (t, u) = (x as f32 / W as f32, y as f32 / H as f32);
        image::Rgba([
            (t * 255.0) as u8,
            (u * 255.0) as u8,
            (((x / 40 + y / 40) % 2) * 120 + 60) as u8,
            255,
        ])
    })
}

fn ms(f: impl FnOnce()) -> f64 {
    let t = Instant::now();
    f();
    t.elapsed().as_secs_f64() * 1000.0
}

fn row(name: &str, cpu: f64, gpu: f64) {
    println!(
        "{name:<28} CPU {cpu:>8.1} ms   GPU+transfer {gpu:>7.1} ms   x{:.1}",
        cpu / gpu
    );
}

fn main() {
    let gpu = Arc::new(Gpu::new().expect("GPU adapter"));
    println!("{} — {W}×{H}", gpu.adapter_name());
    let acc = GpuAccel::new(gpu.clone());
    let img = src();
    let other = Image::from_fn(W, H, |x, y| {
        image::Rgba([(y % 256) as u8, (x % 256) as u8, 90, 200])
    });
    let pal = gc_palette::find_builtin("Synthwave").unwrap().clone();
    let t: Vec<f32> = (0..W * H)
        .map(|i| gc_algos::util::hash2(i % W, i / W, 1))
        .collect();

    // Warm-up (pipeline compilation).
    acc.pattern_dither(&img, &pal, &t);
    acc.mix(&img, &other, BlendMode::Overlay, 0.7, None);
    let adj = Adjustments {
        contrast: 130.0,
        hue: 40.0,
        saturation: 120.0,
        ..Default::default()
    };
    let blur = Adjustments {
        blur: 80.0,
        ..Default::default()
    };
    let glow = EpsilonGlow {
        enabled: true,
        radius: 60.0,
        ..Default::default()
    };
    acc.adjust(&img, &blur);
    acc.glow(&img, &glow);

    let effect = gc_algos::get("bayer-matrix").unwrap();
    let s = gc_algos::EffectSettings {
        palette: pal.clone(),
        ..Default::default()
    };
    let p = gc_core::ParamMap::new();
    row(
        "bayer-matrix (pattern)",
        ms(|| {
            gc_algos::run(effect, &img, &s, &p);
        }),
        ms(|| {
            gc_algos::run_with(effect, &img, &s, &p, Some(&acc));
        }),
    );
    row(
        "blend overlay 70%",
        ms(|| {
            gc_algos::blend::mix_layer(&img, &other, BlendMode::Overlay, 0.7, None);
        }),
        ms(|| {
            acc.mix(&img, &other, BlendMode::Overlay, 0.7, None);
        }),
    );
    row(
        "adjust point (tone/hue/sat)",
        ms(|| {
            gc_algos::adjust::apply_adjustments(&img, &adj);
        }),
        ms(|| {
            acc.adjust(&img, &adj);
        }),
    );
    row(
        "adjust blur σ=8",
        ms(|| {
            gc_algos::adjust::apply_adjustments(&img, &blur);
        }),
        ms(|| {
            acc.adjust(&img, &blur);
        }),
    );
    row(
        "epsilon glow r=60",
        ms(|| {
            gc_algos::postfx::epsilon_glow(&img, &glow);
        }),
        ms(|| {
            acc.glow(&img, &glow);
        }),
    );

    // The pure kernel time on resident buffers.
    println!("\nkernel-only (resident buffers, mean of 20):");
    let g = &gpu;
    let n = W as u64 * H as u64;
    let a = g.image(&img).unwrap();
    let b = g.image(&other).unwrap();
    let out = g.scratch(n * 4).unwrap();
    let palb = g
        .data(
            &pal.colors
                .iter()
                .map(|c| {
                    let f = c.to_f32();
                    [f[0], f[1], f[2], c.luma()]
                })
                .collect::<Vec<_>>(),
        )
        .unwrap();
    let tb = g.data(&t).unwrap();
    let dummy = g.scratch(16).unwrap();
    let dither = g
        .pipeline("bench-dither", include_str!("../src/shaders/dither.wgsl"))
        .unwrap();
    let blend = g
        .pipeline(
            "bench-blend",
            concat!(
                include_str!("../src/shaders/blend_fns.wgsl"),
                include_str!("../src/shaders/blend.wgsl")
            ),
        )
        .unwrap();
    let cases: Vec<(
        &str,
        Arc<wgpu::ComputePipeline>,
        Uniforms,
        Vec<&wgpu::Buffer>,
    )> = vec![
        (
            "pattern dither (8 colors)",
            dither,
            Uniforms::new().u(W).u(H).u(pal.colors.len() as u32),
            vec![&a, &palb, &tb, &out],
        ),
        (
            "blend overlay + opacity",
            blend,
            Uniforms::new().u(W).u(H).u(3).f(0.7).u(0),
            vec![&a, &b, &dummy, &out],
        ),
    ];
    for (name, pl, u, bufs) in cases {
        let mut warm = g.job();
        warm.dispatch(&pl, &u, &bufs, groups(W, H));
        warm.submit().unwrap();
        let t = ms(|| {
            let mut job = g.job();
            for _ in 0..20 {
                job.dispatch(&pl, &u, &bufs, groups(W, H));
            }
            job.submit().unwrap();
        });
        println!("{name:<28} {:>6.2} ms", t / 20.0);
    }

    // The full stack.
    println!();
    let mut d = gc_core::Document::new(img.clone());
    let mut e1 = gc_core::EffectInstance::new("bayer-matrix");
    e1.palette = pal.clone();
    e1.post.glow.enabled = true;
    let mut e2 = gc_core::EffectInstance::new("halftone");
    e2.post.tint.enabled = true;
    let mut l2 = gc_core::Layer::new(2, "ht", gc_core::LayerKind::Effect(Box::new(e2)));
    l2.blend = BlendMode::Multiply;
    l2.opacity = 0.6;
    d.layers = vec![
        gc_core::Layer::new(1, "bayer", gc_core::LayerKind::Effect(Box::new(e1))),
        l2,
        gc_core::Layer::new(3, "adj", gc_core::LayerKind::Adjustment(adj.clone())),
    ];
    d.next_id = 4;
    row(
        "stack: bayer+glow, halftone, adj",
        ms(|| {
            gc_algos::Renderer::new(1 << 32).render(&d);
        }),
        ms(|| {
            gc_algos::Renderer::with_accel(1 << 32, Arc::new(GpuAccel::new(gpu.clone())))
                .render(&d);
        }),
    );
}
