//! GPU ≡ CPU: кожна операція прискорювача порівнюється з CPU-еталоном.
#[path = "../../gc-algos/tests/common/mod.rs"]
#[allow(dead_code)]
mod common;

use gc_algos::{EffectSettings, all, run, run_with};
use gc_core::{Image, ParamMap};
use gc_gpu::{Gpu, GpuAccel};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Обгортка, що рахує успішні GPU-виклики (щоб тест не пройшов «тихим» CPU-фолбеком).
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

/// Частка ідентичних пікселів.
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
    assert!(
        calls >= 3 * 25,
        "GPU path must be used by threshold effects, got {calls}"
    );
}
