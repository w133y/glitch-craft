mod common;
use gc_algos::{Category, EffectSettings, all, get, run};
use gc_core::{Control, ParamMap, ParamValue, params::defaults};
use std::collections::HashSet;

/// Для кожного контрола — набори значень: default, min, max (або кожна опція / обидва bool).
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
    let src = common::fixture(67, 41); // непарні, неквадратні розміри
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
    // Рухомі ефекти накладають палітру поверх фото, а не замінюють його.
    for e in all().iter().filter(|e| {
        let c = e.meta().category;
        e.meta().features.palette && c != Category::Motion && !c.is_lab()
    }) {
        let out = run(*e, &src, &s, &defaults(e.meta().controls));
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
    // color-separation не підтримує DPI; "none" — підтримує.
    assert!(!get("color-separation").unwrap().meta().features.dpi);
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

/// Registry ids and feature flags must match spec Appendix A exactly (73 rows) plus `halftone`.
#[test]
fn registry_matches_spec_appendix_a() {
    let spec =
        include_str!("../../../docs/superpowers/specs/2026-12-07-glitch-craft-stage1-design.md");
    let appendix = &spec[spec.find("## Додаток A").expect("appendix A")..];
    let mut expected = std::collections::BTreeMap::new();
    for line in appendix.lines() {
        let cells: Vec<&str> = line.split('|').map(str::trim).collect();
        if cells.len() < 6 || cells[1] == "id" || cells[1].starts_with("---") {
            continue;
        }
        let flags: Vec<bool> = cells[4].chars().map(|c| c == '✓').collect();
        expected.insert(cells[1].to_string(), flags);
    }
    assert_eq!(expected.len(), 73, "spec table rows");
    let mut actual = std::collections::BTreeMap::new();
    for e in all()
        .iter()
        .filter(|e| e.meta().category != Category::Motion && !e.meta().category.is_lab())
    {
        let m = e.meta();
        let f = m.features;
        actual.insert(m.id.to_string(), vec![f.palette, f.depth, f.dpi, f.lum]);
    }
    // Поза специфікацією DB: власні ефекти.
    for id in ["halftone", "ascii", "shape-grid"] {
        assert!(actual.remove(id).is_some(), "{id} missing");
    }
    assert_eq!(actual, expected);
}
