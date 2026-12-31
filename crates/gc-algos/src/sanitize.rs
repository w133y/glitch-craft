//! Sanitising loaded layers against the effect schemas: unknown algorithms are removed,
//! parameters are clamped to their bounds, unknown keys are dropped.
use crate::registry::get;
use gc_core::{Layer, LayerKind, params::sanitize};

pub fn sanitize_layers(layers: &mut Vec<Layer>) -> Vec<String> {
    let mut warnings = Vec::new();
    sanitize_in(layers, &mut warnings);
    warnings
}

fn sanitize_in(layers: &mut Vec<Layer>, warnings: &mut Vec<String>) {
    layers.retain_mut(|l| {
        // Only pictures carry filters, and only effects and adjustments are filters.
        if l.takes_filters() {
            l.filters.retain(Layer::is_filter);
            sanitize_in(&mut l.filters, warnings);
        } else {
            l.filters.clear();
        }
        l.opacity = if l.opacity.is_finite() {
            l.opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        match &mut l.kind {
            LayerKind::Effect(e) => {
                crate::registry::migrate(e);
                let Some(effect) = get(&e.algo_id) else {
                    warnings.push(format!(
                        "layer '{}': unknown algorithm '{}', skipped",
                        l.name, e.algo_id
                    ));
                    return false;
                };
                e.params = sanitize(effect.meta().controls, &e.params);
                e.color_depth = e.color_depth.clamp(2, 256);
                e.dpi_scale = e.dpi_scale.clamp(1, gc_core::MAX_PIXEL);
                e.lum_threshold = if e.lum_threshold.is_finite() {
                    e.lum_threshold.clamp(-1.0, 1.0)
                } else {
                    0.0
                };
                e.pre.clamp();
                e.post.clamp();
                e.place.clamp();
                let valid = crate::anim::targets(e);
                crate::anim::sanitize_tracks(&mut e.motion.tracks, |t| {
                    t == gc_core::TIME_TARGET || valid.iter().any(|v| v == t)
                });
            }
            LayerKind::Adjustment(a) => a.clamp(),
            LayerKind::Group { children, .. } => sanitize_in(children, warnings),
            LayerKind::Text(t) => t.sanitize(),
            LayerKind::Path(p) => p.sanitize(),
            LayerKind::Image(im) => {
                // An outline from a file: only sane numbers.
                if im
                    .frame
                    .is_some_and(|f| f.iter().flatten().any(|v| !v.is_finite() || v.abs() > 1e7))
                {
                    im.frame = None;
                }
                im.round = if im.round.is_finite() {
                    im.round.clamp(0.0, 1.0)
                } else {
                    0.0
                };
            }
        }
        if let Some(f) = &mut l.falloff {
            f.clamp();
        }
        if let Some(s) = &mut l.style {
            s.sanitize();
        }
        let valid = crate::anim::layer_targets(&l.kind);
        crate::anim::sanitize_tracks(&mut l.tracks, |t| valid.contains(&t));
        true
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use gc_core::preset::Preset;

    #[test]
    fn clamps_params_and_drops_unknown() {
        let json = r#"{"version":1,"kind":"stack","layers":[
            {"id":1,"name":"a","opacity":3,"kind":{"type":"effect","algo_id":"atkinson",
              "params":{"errorReduction":9e9,"junk":1},"dpi_scale":400,
              "post":{"glow":{"radius":9999}}}},
            {"id":2,"name":"b","kind":{"type":"effect","algo_id":"warp-drive"}},
            {"id":3,"name":"g","kind":{"type":"group","children":[
              {"id":4,"name":"c","kind":{"type":"effect","algo_id":"nope"}}]}}]}"#;
        let (mut p, w) = Preset::from_json(json).unwrap();
        assert!(w.is_empty());
        let warnings = sanitize_layers(&mut p.layers);
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert_eq!(p.layers.len(), 2);
        let l = &p.layers[0];
        assert_eq!(l.opacity, 1.0);
        let LayerKind::Effect(e) = &l.kind else {
            panic!()
        };
        assert_eq!(e.params.num("errorReduction"), 200.0);
        assert!(!e.params.0.contains_key("junk"));
        assert_eq!(e.dpi_scale, gc_core::MAX_PIXEL);
        assert_eq!(e.post.glow.radius, 2000.0);
        assert!(p.layers[1].children().unwrap().is_empty());
    }
}
