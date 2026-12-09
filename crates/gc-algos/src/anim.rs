//! Document snapshot at an animation frame: phase for Motion effects, boil, oscillation.
use crate::get;
use gc_core::{Animation, Document, EffectInstance, Layer, LayerKind, ParamValue};

/// Whether an effect layer changes over time.
pub fn effect_animated(e: &EffectInstance) -> bool {
    !e.motion.is_off() || get(&e.algo_id).is_some_and(|f| f.meta().animated())
}

/// Whether the document has at least one layer that changes over time.
pub fn is_animated(doc: &Document) -> bool {
    let mut any = false;
    for l in &doc.layers {
        l.walk(&mut |x| {
            if let LayerKind::Effect(e) = &x.kind {
                any |= x.visible && effect_animated(e);
            }
        });
    }
    any
}

/// The document at frame `k` (looping: frame `frames()` = frame 0).
pub fn frame(doc: &Document, k: u32) -> Document {
    let mut d = doc.clone();
    apply_frame(&mut d.layers, doc.anim, k);
    d
}

/// Apply frame `k` to the layers in place.
pub fn apply_frame(layers: &mut [Layer], anim: Animation, k: u32) {
    let k = k % anim.frames();
    let phase = anim.phase(k);
    for l in layers {
        l.walk_mut(&mut |l| {
            let mut opacity = None;
            if let LayerKind::Effect(e) = &mut l.kind {
                if !effect_animated(e) {
                    return;
                }
                e.phase = phase;
                e.seed = e.motion.seed_at(e.seed, k);
                for lfo in e.motion.lfos.clone() {
                    let v = lfo.value(phase);
                    if lfo.target == "opacity" {
                        opacity = Some(v.clamp(0.0, 1.0) as f32);
                    } else {
                        set_target(e, &lfo.target, v);
                    }
                }
            }
            if let Some(o) = opacity {
                l.opacity = o;
            }
        });
    }
}

/// Write a number into an effect parameter (`cellSize`) or a settings field
/// (`post.glow.intensity`, `pre.brightness`, `lum_threshold`). Non-numeric targets are ignored.
pub fn set_target(e: &mut EffectInstance, target: &str, v: f64) {
    if let Some(ParamValue::Num(n)) = e.params.0.get_mut(target) {
        *n = v;
        return;
    }
    let Ok(mut j) = serde_json::to_value(&*e) else {
        return;
    };
    let ptr = format!("/{}", target.replace('.', "/"));
    let Some(slot) = j.pointer_mut(&ptr) else {
        return;
    };
    if !slot.is_number() {
        return;
    }
    *slot = if slot.is_u64() || slot.is_i64() {
        serde_json::json!(v.round().max(0.0) as u64)
    } else {
        serde_json::json!(v)
    };
    if let Ok(n) = serde_json::from_value(j) {
        *e = n;
    }
}

/// Numeric oscillation targets for an effect: slider controls and the main settings fields.
pub fn targets(e: &EffectInstance) -> Vec<String> {
    let mut out: Vec<String> = get(&e.algo_id)
        .map(|f| {
            f.meta()
                .controls
                .iter()
                .filter(|c| {
                    matches!(
                        c.control,
                        gc_core::Control::Slider { .. } | gc_core::Control::Dial { .. }
                    )
                })
                .map(|c| c.id.to_string())
                .collect()
        })
        .unwrap_or_default();
    out.extend(
        [
            "opacity",
            "lum_threshold",
            "pre.brightness",
            "pre.contrast",
            "pre.saturation",
            "pre.hue",
            "post.glow.intensity",
            "post.glow.radius",
            "post.chromatic.max_displace",
            "post.jpeg.block_shift",
            "post.tint.opacity",
        ]
        .map(String::from),
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use gc_core::{Image, Lfo, Motion, Wave};

    fn doc_with(e: EffectInstance) -> Document {
        let mut d = Document::new(Image::new(8, 8));
        d.layers
            .push(Layer::new(1, "fx", LayerKind::Effect(Box::new(e))));
        d.anim = Animation {
            duration: 1.0,
            fps: 10,
        };
        d
    }

    fn fx(d: &Document) -> (&EffectInstance, f32) {
        match &d.layers[0].kind {
            LayerKind::Effect(e) => (e, d.layers[0].opacity),
            _ => unreachable!(),
        }
    }

    #[test]
    fn static_effect_is_untouched() {
        let d = doc_with(EffectInstance::new("atkinson"));
        assert!(!is_animated(&d));
        assert_eq!(frame(&d, 3), d);
    }

    #[test]
    fn lfo_moves_params_fields_and_opacity_and_loops() {
        let mut e = EffectInstance::new("halftone");
        e.params.set("cellSize", 8.0);
        e.motion = Motion {
            boil: 1,
            lfos: vec![
                Lfo {
                    target: "cellSize".into(),
                    from: 8.0,
                    to: 20.0,
                    wave: Wave::Triangle,
                    ..Default::default()
                },
                Lfo {
                    target: "post.glow.intensity".into(),
                    from: 100.0,
                    to: 900.0,
                    wave: Wave::Saw,
                    ..Default::default()
                },
                Lfo {
                    target: "opacity".into(),
                    from: 1.0,
                    to: 0.0,
                    wave: Wave::Square,
                    ..Default::default()
                },
                Lfo {
                    target: "no.such".into(),
                    ..Default::default()
                },
            ],
        };
        let d = doc_with(e);
        assert!(is_animated(&d));
        let f5 = frame(&d, 5);
        let (e5, o5) = fx(&f5);
        assert_eq!(e5.params.num("cellSize"), 20.0);
        assert!((e5.post.glow.intensity - 500.0).abs() < 1e-3);
        assert_eq!(o5, 0.0);
        assert_eq!(e5.phase, 0.5);
        assert_ne!(e5.seed, fx(&d).0.seed);
        // Frame 10 = frame 0.
        assert_eq!(frame(&d, 10), frame(&d, 0));
        assert_eq!(fx(&frame(&d, 0)).0.params.num("cellSize"), 8.0);
    }

    #[test]
    fn targets_list_sliders_and_fields() {
        let t = targets(&EffectInstance::new("halftone"));
        assert!(t.contains(&"cellSize".to_string()));
        assert!(t.contains(&"post.glow.intensity".to_string()));
        assert!(!t.contains(&"mode".to_string()));
    }
}
