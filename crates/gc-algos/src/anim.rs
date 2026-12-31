//! Document snapshot at an animation frame: phase for Motion effects, boil, oscillation.
use crate::get;
use gc_core::{Animation, Document, EffectInstance, Layer, LayerKind, ParamValue};

/// Whether an effect layer changes over time (a formula — when its code reads `t`).
pub fn effect_animated(e: &EffectInstance) -> bool {
    !e.motion.is_off()
        || get(&e.algo_id).is_some_and(|f| f.meta().animated())
        || (e.algo_id == crate::formula::ID && crate::formula::uses_time(e.params.text("code")))
}

/// Whether the document has at least one layer that changes over time.
pub fn is_animated(doc: &Document) -> bool {
    let mut any = false;
    for l in &doc.layers {
        l.walk(&mut |x| {
            let keyed = x.tracks.iter().any(|t| !t.keys.is_empty());
            let fx = matches!(&x.kind, LayerKind::Effect(e) if effect_animated(e));
            any |= x.visible && (keyed || fx);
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
            if let LayerKind::Effect(e) = &mut l.kind
                && effect_animated(e)
            {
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
            if !l.tracks.is_empty() {
                apply_layer_tracks(l, phase);
            }
        });
    }
}

/// What can be keyed on a picture, text or shape layer: the box position (`x`, `y`, document
/// px), opacity (0–1), and for text its size and rotation, for a shape its line width.
pub fn layer_targets(k: &LayerKind) -> &'static [&'static str] {
    match k {
        LayerKind::Image(_) => &["x", "y", "opacity"],
        LayerKind::Text(_) => &[
            "x",
            "y",
            "size",
            "rotation",
            "letter_spacing",
            "line_height",
            "bend",
            "wave_phase",
            "opacity",
        ],
        LayerKind::Path(_) => &["x", "y", "width", "opacity"],
        _ => &[],
    }
}

/// Targets measured in document px (scaled with the document).
const PX_TARGETS: [&str; 4] = ["x", "y", "size", "width"];

/// The stored value of a layer target (for a shape, `x`/`y` are its top-left corner).
pub fn layer_value(l: &Layer, target: &str) -> Option<f64> {
    if target == "opacity" {
        return Some(l.opacity as f64);
    }
    let v = match (&l.kind, target) {
        (LayerKind::Image(im), "x") => im.x as f32,
        (LayerKind::Image(im), "y") => im.y as f32,
        (LayerKind::Text(t), "x") => t.x,
        (LayerKind::Text(t), "y") => t.y,
        (LayerKind::Text(t), "size") => t.size,
        (LayerKind::Text(t), "rotation") => t.rotation,
        (LayerKind::Text(t), "letter_spacing") => t.letter_spacing,
        (LayerKind::Text(t), "line_height") => t.line_height,
        // The arc's bend or the perspective amount (−1…1); the wave's phase (degrees).
        (LayerKind::Text(t), "bend") => match t.warp {
            gc_core::Warp::Arc { bend } => bend,
            gc_core::Warp::Perspective { amount } => amount,
            _ => return None,
        },
        (LayerKind::Text(t), "wave_phase") => match t.warp {
            gc_core::Warp::Wave { phase, .. } => phase,
            _ => return None,
        },
        (LayerKind::Path(p), "x" | "y") => {
            let k = usize::from(target == "y");
            p.polyline().iter().map(|q| q[k]).reduce(f32::min)?
        }
        (LayerKind::Path(p), "width") => p.width,
        _ => return None,
    };
    Some(v as f64)
}

/// Write a layer target (clamped as loading a file does). Unknown targets are ignored.
pub fn set_layer_target(l: &mut Layer, target: &str, v: f64) {
    if !v.is_finite() {
        return;
    }
    if target == "opacity" {
        l.opacity = v.clamp(0.0, 1.0) as f32;
        return;
    }
    let f = v as f32;
    match (&mut l.kind, target) {
        (LayerKind::Image(im), "x") => im.x = v.round().clamp(-1e6, 1e6) as i32,
        (LayerKind::Image(im), "y") => im.y = v.round().clamp(-1e6, 1e6) as i32,
        (LayerKind::Text(t), "x") => t.x = f,
        (LayerKind::Text(t), "y") => t.y = f,
        (LayerKind::Text(t), "size") => t.size = f,
        (LayerKind::Text(t), "rotation") => t.rotation = f,
        (LayerKind::Text(t), "letter_spacing") => t.letter_spacing = f,
        (LayerKind::Text(t), "line_height") => t.line_height = f,
        (LayerKind::Text(t), "bend") => match &mut t.warp {
            gc_core::Warp::Arc { bend } => *bend = f,
            gc_core::Warp::Perspective { amount } => *amount = f,
            _ => {}
        },
        (LayerKind::Text(t), "wave_phase") => {
            if let gc_core::Warp::Wave { phase, .. } = &mut t.warp {
                *phase = f;
            }
        }
        (LayerKind::Path(p), "x" | "y") => {
            let k = usize::from(target == "y");
            if let Some(now) = p.polyline().iter().map(|q| q[k]).reduce(f32::min) {
                let d = (f - now).clamp(-1e6, 1e6);
                if k == 0 {
                    p.translate(d, 0.0);
                } else {
                    p.translate(0.0, d);
                }
            }
        }
        (LayerKind::Path(p), "width") => p.width = f,
        _ => return,
    }
    match &mut l.kind {
        LayerKind::Text(t) => t.sanitize(),
        LayerKind::Path(p) => p.width = p.width.clamp(0.5, 1000.0),
        _ => {}
    }
}

/// Apply the layer's own keyframes at `phase`.
pub fn apply_layer_tracks(l: &mut Layer, phase: f32) {
    let tracks = std::mem::take(&mut l.tracks);
    for tr in &tracks {
        if let Some(v) = tr.value(phase) {
            set_layer_target(l, &tr.target, v);
        }
    }
    l.tracks = tracks;
}

/// Scale the px-valued keys of a layer with the document (a reduced preview, an enlarged export).
pub fn scale_layer_tracks(l: &mut Layer, s: f64) {
    for tr in &mut l.tracks {
        if PX_TARGETS.contains(&tr.target.as_str()) {
            for k in &mut tr.keys {
                k.v *= s;
                // The handle slopes are in value per phase: they scale with the values.
                for e in [&mut k.ease_in, &mut k.ease_out] {
                    if let gc_core::Ease::Curve { slope, .. } = e {
                        *slope *= s;
                    }
                }
            }
        }
    }
}

/// Keep loaded keyframes usable: known targets only, finite values, time order, no empty
/// tracks.
pub fn sanitize_tracks(tracks: &mut Vec<gc_core::Track>, valid: impl Fn(&str) -> bool) {
    tracks.retain_mut(|tr| {
        tr.keys.retain(|k| k.v.is_finite());
        for k in &mut tr.keys {
            for e in [&mut k.ease_in, &mut k.ease_out] {
                if let gc_core::Ease::Curve { influence, slope } = e
                    && !(influence.is_finite() && slope.is_finite())
                {
                    *e = gc_core::Ease::Linear;
                }
            }
        }
        tr.sort();
        valid(&tr.target) && !tr.keys.is_empty()
    });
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
    e.dpi_scale = e.dpi_scale.clamp(1, gc_core::MAX_PIXEL);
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
    fn picture_text_and_shape_layers_follow_their_own_keys() {
        use gc_core::{ImageLayer, Key, PathLayer, PenNode, TextLayer, Track};
        let mut d = Document::new(Image::new(8, 8));
        d.anim = Animation {
            duration: 1.0,
            fps: 10,
        };
        let mut im = Layer::new(
            1,
            "pic",
            LayerKind::Image(ImageLayer {
                image: Image::new(2, 2).into(),
                x: 0,
                y: 0,
                frame: None,
                round: 0.0,
            }),
        );
        im.tracks = vec![
            Track::new("x", vec![Key::new(0.0, 0.0), Key::new(0.5, 40.0)]),
            Track::new("opacity", vec![Key::new(0.0, 1.0), Key::new(1.0, 0.0)]),
        ];
        let mut tx = Layer::new(2, "t", LayerKind::Text(Box::default()));
        tx.tracks = vec![Track::new(
            "size",
            vec![Key::new(0.0, 10.0), Key::new(1.0, 30.0)],
        )];
        let mut sh = Layer::new(
            3,
            "s",
            LayerKind::Path(Box::new(PathLayer {
                nodes: vec![PenNode::corner([5.0, 5.0]), PenNode::corner([9.0, 7.0])],
                ..Default::default()
            })),
        );
        sh.tracks = vec![Track::new("y", vec![Key::new(0.0, 100.0)])];
        d.layers = vec![im, tx, sh];
        assert!(is_animated(&d));
        let f = frame(&d, 5);
        let LayerKind::Image(i) = &f.layers[0].kind else {
            panic!()
        };
        assert_eq!(i.x, 40);
        assert!((f.layers[0].opacity - 0.5).abs() < 1e-4);
        let LayerKind::Text(t) = &f.layers[1].kind else {
            panic!()
        };
        assert!((t.size - 20.0).abs() < 1e-3, "{}", t.size);
        // The shape moves as a whole: its top goes to 100, the other node keeps its offset.
        let LayerKind::Path(p) = &f.layers[2].kind else {
            panic!()
        };
        assert_eq!((p.nodes[0].p, p.nodes[1].p), ([5.0, 100.0], [9.0, 102.0]));
        assert_eq!(layer_value(&f.layers[2], "y"), Some(100.0));
        // A text's wave phase runs past a turn and wraps; a bend needs an arc.
        let mut t = Layer::new(
            9,
            "w",
            LayerKind::Text(Box::new(TextLayer {
                warp: gc_core::Warp::Wave {
                    amplitude: 10.0,
                    length: 50.0,
                    phase: 0.0,
                },
                ..Default::default()
            })),
        );
        set_layer_target(&mut t, "wave_phase", 450.0);
        assert_eq!(layer_value(&t, "wave_phase"), Some(90.0));
        assert_eq!(layer_value(&t, "bend"), None);
        set_layer_target(&mut t, "letter_spacing", 0.25);
        assert_eq!(layer_value(&t, "letter_spacing"), Some(0.25));
        // A hidden keyed layer does not animate the document.
        let mut quiet = d.clone();
        quiet.layers.iter_mut().for_each(|l| l.visible = false);
        assert!(!is_animated(&quiet));
        // Scaling halves px keys and leaves opacity alone.
        let mut l = d.layers[0].clone();
        scale_layer_tracks(&mut l, 0.5);
        assert_eq!(l.tracks[0].keys[1].v, 20.0);
        assert_eq!(l.tracks[1].keys[0].v, 1.0);
    }

    /// Transforming the document, then taking a frame, puts every keyed layer where taking the
    /// frame, then transforming, does.
    #[test]
    fn document_transforms_carry_the_keys_along() {
        use gc_core::transform::{Fill, Resample, RotateFit, Transform};
        use gc_core::{ImageLayer, Key, PathLayer, PenNode, Place, TextLayer, Track};
        let mut d = Document::new(Image::new(40, 30));
        d.anim = Animation {
            duration: 1.0,
            fps: 8,
        };
        let keys = |a: f64, b: f64, t: f32| vec![Key::new(0.0, a), Key::new(t, b)];
        let mut im = Layer::new(
            1,
            "pic",
            LayerKind::Image(ImageLayer {
                image: Image::new(6, 4).into(),
                x: 5,
                y: 7,
                frame: None,
                round: 0.0,
            }),
        );
        im.tracks = vec![
            Track::new("x", keys(5.0, 21.0, 0.5)),
            Track::new("y", keys(7.0, 15.0, 1.0)),
        ];
        let mut tx = Layer::new(
            2,
            "t",
            LayerKind::Text(Box::new(TextLayer {
                x: 10.0,
                y: 12.0,
                ..Default::default()
            })),
        );
        tx.tracks = vec![
            Track::new("x", keys(10.0, 30.0, 0.75)),
            Track::new("rotation", keys(0.0, 40.0, 1.0)),
        ];
        let mut sh = Layer::new(
            3,
            "s",
            LayerKind::Path(Box::new(PathLayer {
                nodes: vec![PenNode::corner([2.0, 3.0]), PenNode::corner([9.0, 8.0])],
                ..Default::default()
            })),
        );
        sh.tracks = vec![Track::new("y", keys(3.0, 20.0, 0.5))];
        let mut e = EffectInstance::new("atkinson");
        e.place = Place {
            x: 0.1,
            y: -0.2,
            scale: 1.0,
        };
        e.motion.tracks = vec![Track::new("place.x", keys(0.1, 0.4, 1.0))];
        let fx = Layer::new(4, "fx", LayerKind::Effect(Box::new(e)));
        d.layers = vec![im, tx, sh, fx];
        let probe = |d: &Document| -> Vec<f64> {
            let mut out = Vec::new();
            for l in &d.layers {
                match &l.kind {
                    LayerKind::Effect(e) => out.extend([e.place.x as f64, e.place.y as f64]),
                    LayerKind::Text(t) => {
                        out.extend([t.x as f64, t.y as f64, t.rotation.rem_euclid(360.0) as f64])
                    }
                    _ => out.extend([layer_value(l, "x").unwrap(), layer_value(l, "y").unwrap()]),
                }
            }
            out
        };
        for t in [
            Transform::Rot90,
            Transform::Rot180,
            Transform::Rot270,
            Transform::FlipH,
            Transform::FlipV,
            Transform::Crop {
                x: 3,
                y: 2,
                w: 30,
                h: 20,
            },
            Transform::Canvas {
                w: 60,
                h: 50,
                x: 7,
                y: -4,
                fill: Fill::Transparent,
            },
            Transform::Resize {
                w: 80,
                h: 45,
                filter: Resample::Lanczos,
            },
            Transform::Rotate {
                centi: 9000,
                fit: RotateFit::Expand,
            },
        ] {
            let td = d.transformed(t);
            for k in [0, 2, 3, 5, 7] {
                let a = probe(&frame(&td, k));
                let b = probe(&frame(&d, k).transformed(t));
                for (i, (x, y)) in a.iter().zip(&b).enumerate() {
                    // Pictures land on whole pixels; a turned text's angle may wrap.
                    let d = (x - y).abs();
                    let diff = d.min((d - 360.0).abs());
                    assert!(diff <= 1.0, "{t:?} frame {k} value {i}: {x} vs {y}");
                }
            }
        }
    }

    #[test]
    fn loaded_tracks_keep_known_targets_and_finite_keys() {
        use gc_core::{Key, Track};
        let mut tracks = vec![
            Track::new("x", vec![Key::new(0.9, 1.0), Key::new(0.1, f64::NAN)]),
            Track::new("bogus", vec![Key::new(0.0, 1.0)]),
            Track::new("y", vec![Key::new(0.0, f64::INFINITY)]),
        ];
        sanitize_tracks(&mut tracks, |t| t == "x" || t == "y");
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].keys.len(), 1);
        assert_eq!(tracks[0].keys[0].v, 1.0);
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
        assert_eq!(e.post.glow.intensity, 5000.0);
        set_target(&mut e, "post.glow.intensity", 1e9);
        assert_eq!(e.post.glow.intensity, gc_core::fx::reach::GLOW_INTENSITY.1);
        set_target(&mut e, "lum_threshold", f64::NAN);
        assert_eq!(e.lum_threshold, 0.0);
        set_target(&mut e, "dpi_scale", 99.0);
        assert_eq!(e.dpi_scale, 99);
        set_target(&mut e, "dpi_scale", 9999.0);
        assert_eq!(e.dpi_scale, gc_core::MAX_PIXEL);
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
