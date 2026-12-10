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
                // Keyframes win over oscillations of the same target.
                for tr in e.motion.tracks.clone() {
                    let Some(v) = tr.value(phase) else { continue };
                    match tr.target.as_str() {
                        gc_core::TIME_TARGET => e.phase = (v as f32).rem_euclid(1.0),
                        "opacity" => opacity = Some(v.clamp(0.0, 1.0) as f32),
                        t => set_target(e, t, v),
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
    match e.params.0.get_mut(target) {
        Some(ParamValue::Num(n)) => {
            *n = v;
            return;
        }
        Some(_) => return,
        None => {}
    }
    // A slider not stored yet (it is at its default).
    let numeric_control = get(&e.algo_id).is_some_and(|f| {
        f.meta().controls.iter().any(|c| {
            c.id == target
                && matches!(
                    c.control,
                    gc_core::Control::Slider { .. } | gc_core::Control::Dial { .. }
                )
        })
    });
    if numeric_control {
        e.params.0.insert(target.to_string(), ParamValue::Num(v));
        return;
    }
    // The common settings fields directly: this runs for every frame of an animation.
    let f = v as f32;
    let slot = match target {
        "lum_threshold" => Some(&mut e.lum_threshold),
        "pre.brightness" => Some(&mut e.pre.brightness),
        "pre.contrast" => Some(&mut e.pre.contrast),
        "pre.saturation" => Some(&mut e.pre.saturation),
        "pre.hue" => Some(&mut e.pre.hue),
        "post.glow.intensity" => Some(&mut e.post.glow.intensity),
        "post.glow.radius" => Some(&mut e.post.glow.radius),
        "post.chromatic.max_displace" => Some(&mut e.post.chromatic.max_displace),
        "post.jpeg.block_shift" => Some(&mut e.post.jpeg.block_shift),
        "post.tint.opacity" => Some(&mut e.post.tint.opacity),
        "place.x" => Some(&mut e.place.x),
        "place.y" => Some(&mut e.place.y),
        "place.scale" => Some(&mut e.place.scale),
        _ => None,
    };
    if let Some(s) = slot {
        *s = f;
        clamp_settings(e);
        return;
    }
    // Anything else through the JSON form (slow, but rare).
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
        clamp_settings(e);
    }
}

/// Keep animated settings fields within their ranges (as loading a document does).
fn clamp_settings(e: &mut EffectInstance) {
    e.lum_threshold = if e.lum_threshold.is_finite() {
        e.lum_threshold.clamp(-1.0, 1.0)
    } else {
        0.0
    };
    e.dpi_scale = e.dpi_scale.clamp(1, 16);
    e.color_depth = e.color_depth.clamp(2, 256);
    e.pre.clamp();
    e.post.clamp();
    e.place.clamp();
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
            "place.x",
            "place.y",
            "place.scale",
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
            ..Default::default()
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
    fn targets_reach_params_not_yet_set_and_settings_fields() {
        // A fresh effect has no params stored: the slider's default is used until a value is set.
        let mut e = EffectInstance::new("halftone");
        assert!(!e.params.0.contains_key("cellSize"));
        set_target(&mut e, "cellSize", 12.0);
        assert_eq!(e.params.num("cellSize"), 12.0);
        // Not a numeric control of this effect: ignored.
        set_target(&mut e, "mode", 1.0);
        set_target(&mut e, "nope", 1.0);
        assert!(!e.params.0.contains_key("mode") && !e.params.0.contains_key("nope"));
        for (t, v) in [
            ("lum_threshold", 0.25),
            ("pre.brightness", 10.0),
            ("pre.hue", 30.0),
            ("post.glow.intensity", 250.0),
            ("post.glow.radius", 8.0),
            ("post.chromatic.max_displace", 4.0),
            ("post.jpeg.block_shift", 3.0),
            ("post.tint.opacity", 0.5),
            ("place.x", 0.25),
            ("place.scale", 1.5),
        ] {
            set_target(&mut e, t, v);
            let j = serde_json::to_value(&e).unwrap();
            let got = j
                .pointer(&format!("/{}", t.replace('.', "/")))
                .and_then(|x| x.as_f64())
                .unwrap();
            assert!((got - v).abs() < 1e-6, "{t}: {got}");
        }
        // Integer fields round and stay ≥ 0.
        set_target(&mut e, "dpi_scale", 2.6);
        assert_eq!(e.dpi_scale, 3);
        // Overshooting values are kept in range.
        set_target(&mut e, "post.glow.intensity", 5000.0);
        assert_eq!(e.post.glow.intensity, 1000.0);
        set_target(&mut e, "lum_threshold", f64::NAN);
        assert_eq!(e.lum_threshold, 0.0);
        set_target(&mut e, "dpi_scale", 99.0);
        assert_eq!(e.dpi_scale, 16);
    }

    #[test]
    fn keyframes_drive_params_opacity_and_the_effect_time() {
        use gc_core::{Ease, Key, Track};
        let mut e = EffectInstance::new("halftone");
        e.params.set("cellSize", 8.0);
        let mut slow = Key::new(0.0, 0.0);
        slow.ease_out = Ease::SMOOTH;
        e.motion = Motion {
            tracks: vec![
                Track::new("cellSize", vec![Key::new(0.0, 8.0), Key::new(0.5, 28.0)]),
                Track::new("opacity", vec![Key::new(0.0, 1.0), Key::new(1.0, 0.0)]),
                Track::new(gc_core::TIME_TARGET, vec![slow, Key::new(1.0, 2.0)]),
            ],
            // An oscillation of the same target loses to the keys.
            lfos: vec![Lfo {
                target: "cellSize".into(),
                from: 3.0,
                to: 4.0,
                ..Default::default()
            }],
            ..Default::default()
        };
        let d = doc_with(e);
        assert!(is_animated(&d));
        let (f2, f5, f7) = (frame(&d, 2), frame(&d, 5), frame(&d, 7));
        let (e5, o5) = fx(&f5);
        assert_eq!(e5.params.num("cellSize"), 28.0);
        assert!((o5 - 0.5).abs() < 1e-6);
        // Eased time: at a quarter of the loop the effect has run less than a quarter of
        // its two cycles, and the phase wraps into 0…1.
        let (e2, _) = fx(&f2);
        let (e7, _) = fx(&f7);
        assert!(
            e2.phase < 0.4 && (0.0..1.0).contains(&e7.phase),
            "{} {}",
            e2.phase,
            e7.phase
        );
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
