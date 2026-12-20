//! `.gcraft` round-trip: the render before saving and after loading match byte for byte.
mod common;
use gc_algos::Renderer;
use gc_core::{
    BlendMode, Document, EffectInstance, ImageLayer, Layer, LayerKind, Mask, ParamMap, project,
};
use image::Rgba;
use std::io::Cursor;

#[test]
fn gcraft_round_trip_renders_identically() {
    let mut d = Document::new(common::fixture(64, 48));
    let mut fs = EffectInstance::new("floyd-steinberg");
    fs.palette = gc_palette::find_builtin("8 Primaries").unwrap().clone();
    fs.post.tint.enabled = true;
    fs.post.tint.opacity = 30.0;
    let base = Layer::new(1, "fs", LayerKind::Effect(Box::new(fs)));
    let mut ht = Layer::new(
        2,
        "ht",
        LayerKind::Effect(Box::new(EffectInstance::new("halftone"))),
    );
    ht.blend = BlendMode::Multiply;
    let mut m = Mask::filled(64, 48, 0);
    for y in 0..48 {
        for x in 0..64 {
            m.set(x, y, (x * 4) as u8);
        }
    }
    ht.mask = Some(m);
    let mut glitch = EffectInstance::new("data-corruption");
    glitch.params = ParamMap::new().with("intensity", 40.0);
    glitch.seed = 7;
    let g = Layer::new(3, "data-corruption", LayerKind::Effect(Box::new(glitch)));
    let pic = Layer::new(
        4,
        "pic",
        LayerKind::Image(ImageLayer {
            image: image::RgbaImage::from_pixel(10, 10, Rgba([255, 0, 128, 160])).into(),
            x: 50,
            y: -3,
            frame: None,
            round: 0.0,
        }),
    );
    let mut grp = Layer::new(
        5,
        "grp",
        LayerKind::Group {
            children: vec![g, pic],
            isolated: false,
        },
    );
    grp.opacity = 0.7;
    d.layers = vec![base, ht, grp];
    d.next_id = 6;

    let before = Renderer::new(1 << 30).render(&d);
    assert!(before.errors.is_empty(), "{:?}", before.errors);
    let mut buf = Cursor::new(Vec::new());
    project::save(&d, &mut buf).unwrap();
    let (back, warnings) = project::load(Cursor::new(buf.into_inner())).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(back, d);
    let after = Renderer::new(1 << 30).render(&back);
    assert_eq!(after.image, before.image);
}
