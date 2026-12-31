//! GPU ≡ CPU: each accelerator operation is compared with the CPU reference.
#[path = "../../gc-algos/tests/common/mod.rs"]
mod common;

use gc_algos::{EffectSettings, all, run, run_with};
use gc_core::{Image, ParamMap};
use gc_gpu::{Gpu, GpuAccel};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A wrapper that counts successful GPU calls (so the test does not pass on a "silent" CPU fallback).
struct Counting(GpuAccel, AtomicUsize);

impl gc_algos::Accel for Counting {
    fn pattern_dither(&self, img: &Image, pal: &gc_palette::Palette, t: &[f32]) -> Option<Image> {
        let r = self.0.pattern_dither(img, pal, t);
        if r.is_some() {
            self.1.fetch_add(1, Ordering::Relaxed);
        }
        r
    }
}

fn accel() -> Option<GpuAccel> {
    match Gpu::new() {
        Some(g) => Some(GpuAccel::new(Arc::new(g))),
        None => {
            eprintln!("no GPU adapter — skipping parity tests");
            None
        }
    }
}

/// The fraction of identical pixels.
fn same_fraction(a: &Image, b: &Image) -> f64 {
    assert_eq!(a.dimensions(), b.dimensions());
    let same = a.pixels().zip(b.pixels()).filter(|(p, q)| p == q).count();
    same as f64 / (a.width() * a.height()) as f64
}

#[test]
fn every_effect_matches_cpu() {
    let Some(acc) = accel() else { return };
    let acc = Counting(acc, AtomicUsize::new(0));
    let src = common::fixture(256, 256);
    let mut worst = (1.0f64, "");
    for pal in ["8 Primaries", "Synthwave", "Gray 16"] {
        let s = EffectSettings {
            palette: gc_palette::find_builtin(pal).unwrap().clone(),
            seed: 5,
            ..Default::default()
        };
        for e in all() {
            let p = ParamMap::new();
            let cpu = run(*e, &src, &s, &p);
            let gpu = run_with(*e, &src, &s, &p, Some(&acc));
            let f = same_fraction(&cpu, &gpu);
            assert!(
                f >= 0.995,
                "{} / {pal}: only {:.3}% identical",
                e.meta().id,
                f * 100.0
            );
            if f < worst.0 {
                worst = (f, e.meta().id);
            }
        }
    }
    let calls = acc.1.load(Ordering::Relaxed);
    eprintln!(
        "GPU pattern_dither calls: {calls}; worst match {:.4}% ({})",
        worst.0 * 100.0,
        worst.1
    );
    // 24 effects threshold by default (Light Orbs does it only in its Bayer mode).
    assert!(
        calls >= 3 * 24,
        "GPU path must be used by threshold effects, got {calls}"
    );
}

/// The maximum difference per channel (RGBA).
fn max_diff(a: &Image, b: &Image) -> u8 {
    assert_eq!(a.dimensions(), b.dimensions());
    a.as_raw()
        .iter()
        .zip(b.as_raw())
        .map(|(x, y)| x.abs_diff(*y))
        .max()
        .unwrap_or(0)
}

fn second_image(w: u32, h: u32) -> Image {
    Image::from_fn(w, h, |x, y| {
        let v = ((x * 7 + y * 3) % 256) as u8;
        image::Rgba([v, 255 - v, ((x * y) % 256) as u8, ((x + 2 * y) % 256) as u8])
    })
}

#[test]
fn blend_modes_match_cpu() {
    let Some(acc) = accel() else { return };
    use gc_algos::Accel;
    let (a, b) = (common::fixture(128, 96), second_image(128, 96));
    let mut m = gc_core::Mask::filled(128, 96, 0);
    for y in 0..96 {
        for x in 0..128 {
            m.set(x, y, (x * 2) as u8);
        }
    }
    if acc
        .mix(&a, &b, gc_core::BlendMode::Normal, 1.0, None)
        .is_none()
    {
        eprintln!("the blend kernel does not compile on this adapter (CPU fallback) — skipping");
        return;
    }
    for mode in gc_core::BlendMode::ALL {
        for opacity in [0.35, 1.0] {
            for mask in [None, Some(&m)] {
                let cpu = gc_algos::blend::mix_layer(&a, &b, mode, opacity, mask);
                let gpu = acc.mix(&a, &b, mode, opacity, mask).expect("gpu mix");
                let d = max_diff(&cpu, &gpu);
                assert!(
                    d <= 1,
                    "{mode:?} op={opacity} mask={}: max diff {d}",
                    mask.is_some()
                );
            }
        }
    }
}

#[test]
fn adjustments_match_cpu() {
    let Some(acc) = accel() else { return };
    use gc_algos::Accel;
    use gc_core::Adjustments;
    let src = common::fixture(160, 120);
    let set = |f: &dyn Fn(&mut Adjustments)| {
        let mut a = Adjustments::default();
        f(&mut a);
        a
    };
    let cases: Vec<(&str, Adjustments, u8)> = vec![
        ("bright", set(&|a| a.brightness = 140.0), 1),
        (
            "tone",
            set(&|a| {
                a.contrast = 160.0;
                a.gamma = 70.0;
                a.shadows = 80.0;
                a.midtones = 30.0;
                a.highlights = 20.0;
            }),
            1,
        ),
        (
            "color",
            set(&|a| {
                a.saturation = 180.0;
                a.hue = 75.0;
            }),
            1,
        ),
        (
            "gray-thr",
            set(&|a| {
                a.grayscale = true;
                a.threshold = true;
                a.threshold_smoothing = 30.0;
            }),
            1,
        ),
        ("invert", set(&|a| a.invert = true), 1),
        (
            "curves",
            set(&|a| a.curves = gc_core::Curves::preset(gc_core::CurvePreset::CrossProcess)),
            1,
        ),
        (
            "curves-tone",
            set(&|a| {
                a.contrast = 130.0;
                a.curves = gc_core::Curves::preset(gc_core::CurvePreset::FadedFilm);
                a.saturation = 140.0;
            }),
            1,
        ),
        ("blur", set(&|a| a.blur = 45.0), 2),
        ("sharpen", set(&|a| a.sharpen = 100.0), 2),
        ("denoise", set(&|a| a.denoise = 100.0), 2),
        (
            "all",
            set(&|a| {
                a.denoise = 40.0;
                a.blur = 12.0;
                a.sharpen = 60.0;
                a.brightness = 120.0;
                a.hue = 200.0;
                a.saturation = 50.0;
                a.invert = true;
            }),
            2,
        ),
    ];
    // Typed past the ends of the sliders and below zero.
    let far: Vec<(&str, Adjustments, u8)> = vec![
        ("negative bright", set(&|a| a.brightness = -80.0), 1),
        ("negative contrast", set(&|a| a.contrast = -150.0), 1),
        ("negative color", set(&|a| a.saturation = -120.0), 1),
        ("strong color", set(&|a| a.saturation = 900.0), 1),
        ("far hue", set(&|a| a.hue = -765.0), 1),
        (
            "far tone",
            set(&|a| {
                a.gamma = 600.0;
                a.shadows = -90.0;
                a.midtones = 260.0;
                a.highlights = 300.0;
            }),
            1,
        ),
        ("softened", set(&|a| a.sharpen = -70.0), 2),
        ("very sharp", set(&|a| a.sharpen = 600.0), 4),
        (
            "far threshold",
            set(&|a| {
                a.threshold = true;
                a.threshold_level = -20.0;
                a.threshold_smoothing = 400.0;
            }),
            1,
        ),
    ];
    for (name, a, tol) in cases.into_iter().chain(far) {
        let cpu = gc_algos::adjust::apply_adjustments(&src, &a);
        let gpu = acc.adjust(&src, &a).expect("gpu adjust");
        let d = max_diff(&cpu, &gpu);
        assert!(d <= tol, "{name}: max diff {d}");
    }
}

#[test]
fn post_fx_match_cpu() {
    let Some(acc) = accel() else { return };
    use gc_algos::Accel;
    use gc_algos::postfx::{chromatic, epsilon_glow, tint};
    use gc_core::{BlendMode, Chromatic, EpsilonGlow, Tint};
    let src = common::fixture(200, 140);
    let probe = Tint {
        enabled: true,
        color: gc_palette::Rgb(30, 200, 120),
        blend: BlendMode::Normal,
        opacity: 70.0,
    };
    if acc.tint(&src, &probe).is_none() {
        eprintln!("the tint kernel does not compile on this adapter (CPU fallback) — skipping");
        return;
    }
    for mode in BlendMode::ALL {
        let t = Tint {
            enabled: true,
            color: gc_palette::Rgb(30, 200, 120),
            blend: mode,
            opacity: 70.0,
        };
        let d = max_diff(&tint(&src, &t), &acc.tint(&src, &t).unwrap());
        assert!(d <= 1, "tint {mode:?}: {d}");
    }
    let c = Chromatic {
        enabled: true,
        max_displace: 9.0,
        red: 100.0,
        green: 20.0,
        blue: 65.0,
    };
    assert_eq!(chromatic(&src, &c), acc.chromatic(&src, &c).unwrap());
    let c = Chromatic {
        max_displace: -60.0,
        red: 250.0,
        green: -100.0,
        ..c
    };
    assert_eq!(chromatic(&src, &c), acc.chromatic(&src, &c).unwrap());
    for opacity in [-60.0, 240.0] {
        let t = Tint { opacity, ..probe };
        // Past the ends the kernel may leave it to the CPU.
        if let Some(gpu) = acc.tint(&src, &t) {
            let d = max_diff(&tint(&src, &t), &gpu);
            assert!(d <= 2, "tint at {opacity} %: {d}");
        }
    }
    let glows = [
        EpsilonGlow {
            enabled: true,
            ..Default::default()
        },
        EpsilonGlow {
            enabled: true,
            radius: 120.0,
            aspect: 350.0,
            direction: 40.0,
            threshold_smoothing: 0.0,
            radius_compensation: false,
            ..Default::default()
        },
        EpsilonGlow {
            enabled: true,
            radius: 3.0,
            falloff: 50.0,
            epsilon: 0.0,
            distance_scale: 20.0,
            intensity: 1000.0,
            ..Default::default()
        },
        // A dark glow, wide and turned the other way.
        EpsilonGlow {
            enabled: true,
            intensity: -700.0,
            aspect: 900.0,
            direction: -400.0,
            threshold: -30.0,
            ..Default::default()
        },
        EpsilonGlow {
            enabled: true,
            intensity: 6000.0,
            aspect: 8.0,
            falloff: 2.0,
            epsilon: 3000.0,
            distance_scale: 4000.0,
            ..Default::default()
        },
    ];
    for (i, gl) in glows.iter().enumerate() {
        let d = max_diff(&epsilon_glow(&src, gl), &acc.glow(&src, gl).unwrap());
        assert!(d <= 2, "glow #{i}: {d}");
    }
}

/// A demo stack with all layer types.
fn demo_doc() -> gc_core::Document {
    use gc_core::{
        Adjustments, BlendMode, Document, EffectInstance, ImageLayer, Layer, LayerKind, Mask,
    };
    let src = common::fixture(192, 128);
    let (w, h) = src.dimensions();
    let mut d = Document::new(src);
    let mut fs = EffectInstance::new("atkinson");
    fs.palette = gc_palette::find_builtin("Synthwave").unwrap().clone();
    fs.post.glow.enabled = true;
    fs.post.glow.threshold = 55.0;
    let base = Layer::new(1, "atkinson", LayerKind::Effect(Box::new(fs)));
    let mut bayer = EffectInstance::new("bayer-matrix");
    bayer.pre.enabled = true;
    bayer.pre.contrast = 130.0;
    bayer.post.tint.enabled = true;
    let mut ord = Layer::new(2, "bayer", LayerKind::Effect(Box::new(bayer)));
    ord.blend = BlendMode::Multiply;
    let mut m = Mask::filled(w, h, 0);
    for y in 0..h {
        for x in 0..w {
            m.set(x, y, (x * 255 / w) as u8);
        }
    }
    ord.mask = Some(m);
    let mut wave = EffectInstance::new("vortex");
    wave.post.chromatic.enabled = true;
    wave.post.chromatic.max_displace = 5.0;
    wave.post.chromatic.red = 100.0;
    let wl = Layer::new(3, "vortex", LayerKind::Effect(Box::new(wave)));
    let mut adj = Layer::new(
        4,
        "adj",
        LayerKind::Adjustment(Adjustments {
            blur: 8.0,
            hue: 30.0,
            ..Default::default()
        }),
    );
    // A blend with colour by distance and a painted mask together.
    let mut fo = gc_core::Falloff {
        radius: 0.4,
        aspect: 1.6,
        angle: 20.0,
        ..Default::default()
    };
    fo.color.enabled = true;
    adj.falloff = Some(fo);
    ord.falloff = Some(gc_core::Falloff {
        shape: gc_core::Shape::Linear,
        mirror: true,
        angle: 90.0,
        radius: 0.3,
        invert: true,
        ..Default::default()
    });
    let mut grp = Layer::new(
        5,
        "grp",
        LayerKind::Group {
            children: vec![wl, adj],
            isolated: false,
        },
    );
    grp.blend = BlendMode::Screen;
    grp.opacity = 0.5;
    let pic = Layer::new(
        6,
        "pic",
        LayerKind::Image(ImageLayer {
            image: Image::from_pixel(20, 20, image::Rgba([255, 255, 0, 140])).into(),
            x: 10,
            y: 10,
            frame: None,
            round: 0.0,
        }),
    );
    d.layers = vec![base, ord, grp, pic];
    d.next_id = 7;
    d
}

#[test]
fn renderer_with_gpu_matches_cpu() {
    let Some(acc) = accel() else { return };
    let d = demo_doc();
    let mut cpu_r = gc_algos::Renderer::new(1 << 30);
    let mut gpu_r = gc_algos::Renderer::with_accel(1 << 30, Arc::new(acc));
    let cpu = cpu_r.render(&d);
    let gpu = gpu_r.render(&d);
    assert!(gpu.errors.is_empty(), "{:?}", gpu.errors);
    let close = cpu
        .image
        .pixels()
        .zip(gpu.image.pixels())
        .filter(|(a, b)| (0..4).all(|k| a.0[k].abs_diff(b.0[k]) <= 2))
        .count() as f64
        / (cpu.image.width() * cpu.image.height()) as f64;
    eprintln!("stack: {:.3}% pixels within ±2", close * 100.0);
    assert!(close >= 0.995, "only {:.3}% close", close * 100.0);
    assert_eq!(cpu_r.stats().layer_runs, gpu_r.stats().layer_runs);
    gpu_r.render(&d);
    assert_eq!(
        gpu_r.stats().layer_runs,
        cpu_r.stats().layer_runs,
        "GPU render is cached too"
    );
}
