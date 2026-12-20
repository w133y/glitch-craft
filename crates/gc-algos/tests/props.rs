mod common;
use gc_algos::{Category, EffectSettings, all, get, run};
use gc_core::{Control, ParamMap, ParamValue, params::defaults};
use std::collections::HashSet;

/// For each control — value sets: default, min, max (or each option / both bools).
fn variants(e: &dyn gc_algos::Effect) -> Vec<ParamMap> {
    let base = defaults(e.meta().controls);
    let mut out = vec![base.clone()];
    for d in e.meta().controls {
        let vals: Vec<ParamValue> = match d.control {
            Control::Slider { min, max, .. } => vec![min.into(), max.into()],
            Control::Toggle { .. } => vec![true.into(), false.into()],
            Control::Dropdown { options, .. } => options.iter().map(|o| (*o).into()).collect(),
            Control::Dial { .. } => vec![0.0.into(), 359.0.into()],
            Control::Text { .. } => vec![
                "".into(),
                "ÿ漢😀 a
b"
                .into(),
            ],
            Control::File { .. } => vec!["".into(), "Z:/no/such/file.ttf".into()],
            Control::Bands { .. } => vec![
                "".into(),
                "0:none;1:pixel-heart:300:10;2:no-such:0:300;254:star6".into(),
            ],
        };
        for v in vals {
            let mut p = base.clone();
            p.0.insert(d.id.to_string(), v);
            out.push(p);
        }
    }
    out
}

#[test]
fn every_effect_survives_param_extremes_and_keeps_size_and_alpha() {
    let src = common::fixture(67, 41); // odd, non-square sizes
    for e in all() {
        for p in variants(*e) {
            let out = run(*e, &src, &common::settings(), &p);
            assert_eq!(out.dimensions(), src.dimensions(), "{} size", e.meta().id);
            for (a, b) in out.pixels().zip(src.pixels()) {
                assert_eq!(a[3], b[3], "{} alpha changed with {:?}", e.meta().id, p);
            }
        }
    }
}

#[test]
fn every_effect_is_deterministic() {
    let src = common::fixture(64, 64);
    for e in all() {
        let p = defaults(e.meta().controls);
        let a = run(*e, &src, &common::settings(), &p);
        let b = run(*e, &src, &common::settings(), &p);
        assert!(a == b, "{} not deterministic", e.meta().id);
    }
}

#[test]
fn palette_effects_only_emit_palette_colors() {
    let src = common::fixture(64, 64);
    let s = EffectSettings {
        color_depth: 4,
        ..common::settings()
    };
    let allowed: HashSet<[u8; 3]> = s
        .palette
        .reduced(4)
        .colors
        .iter()
        .map(|c| [c.0, c.1, c.2])
        .collect();
    // Moving effects lay the palette over the photo rather than replacing it; a formula's
    // colours are its own unless it snaps them to the palette.
    for e in all().iter().filter(|e| {
        let c = e.meta().category;
        e.meta().features.palette && c != Category::Motion && !c.is_lab()
    }) {
        let mut p = defaults(e.meta().controls);
        if e.meta().id == gc_algos::formula::ID {
            p.set("snap", true);
        }
        let out = run(*e, &src, &s, &p);
        for px in out.pixels() {
            assert!(
                allowed.contains(&[px[0], px[1], px[2]]),
                "{} emitted {:?}",
                e.meta().id,
                px
            );
        }
    }
}

#[test]
fn dpi_scale_produces_uniform_blocks() {
    let src = common::fixture(64, 64);
    let s = EffectSettings {
        dpi_scale: 4,
        ..common::settings()
    };
    // palette-snap does not support DPI; "none" does.
    assert!(!get("palette-snap").unwrap().meta().features.dpi);
    let out = run(get("none").unwrap(), &src, &s, &ParamMap::new());
    for by in 0..16 {
        for bx in 0..16 {
            let first = out.get_pixel(bx * 4, by * 4);
            for y in 0..4 {
                for x in 0..4 {
                    assert_eq!(out.get_pixel(bx * 4 + x, by * 4 + y), first);
                }
            }
        }
    }
}

#[test]
fn registry_ids_are_unique() {
    let mut ids = HashSet::new();
    for e in all() {
        assert!(ids.insert(e.meta().id), "duplicate id {}", e.meta().id);
    }
}

/// Ids are lowercase kebab-case, and no two effects share a name.
#[test]
fn effect_ids_and_names_are_tidy() {
    let mut names = HashSet::new();
    for e in all() {
        let m = e.meta();
        assert!(
            m.id.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'),
            "{}",
            m.id
        );
        assert!(names.insert(m.name), "two effects are called {}", m.name);
    }
}

/// Projects saved with old effect ids open as the effect they became.
#[test]
fn old_effect_ids_open_as_their_new_effects() {
    use gc_core::{EffectInstance, Layer, LayerKind};
    let old = |id: &str| {
        let mut l = vec![Layer::new(
            1,
            "x",
            LayerKind::Effect(Box::new(EffectInstance::new(id))),
        )];
        let w = gc_algos::sanitize_layers(&mut l);
        assert!(w.is_empty(), "{id}: {w:?}");
        match &l[0].kind {
            LayerKind::Effect(e) => (e.algo_id.clone(), e.params.clone()),
            _ => unreachable!(),
        }
    };
    let (id, p) = old("contrast-aware-x");
    assert_eq!(
        (id.as_str(), p.text("direction")),
        ("edge-stop-lines", "vertical")
    );
    let (id, p) = old("orb-matrix");
    assert_eq!((id.as_str(), p.text("dither")), ("light-orbs", "bayer"));
    assert_eq!(old("gridlock-traffic").0, "street-grid");
    assert_eq!(old("atkinson").0, "atkinson");
    // Every redirect leads to an effect that exists, and never hides a current id.
    for e in all() {
        assert!(gc_algos::registry::renamed(e.meta().id).is_none());
    }
    assert!(gc_algos::resolve("wave-modulation-y").is_some());
}
