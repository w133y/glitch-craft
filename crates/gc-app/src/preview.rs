//! A reduced copy of the document for a quick preview while dragging sliders, and an
//! enlarged one for the high-quality export.
use gc_core::{Document, Image, Layer, LayerKind, Mask};
use image::imageops::{FilterType, resize};

/// The downscale factor so that the area does not exceed `max_px` (≤ 1).
pub fn preview_scale(w: u32, h: u32, max_px: u64) -> f64 {
    let area = w as u64 * h as u64;
    if area <= max_px || area == 0 {
        1.0
    } else {
        (max_px as f64 / area as f64).sqrt()
    }
}

fn dim(v: u32, s: f64) -> u32 {
    ((v as f64 * s).floor() as u32).max(1)
}

/// The size after [`scale_image`] with factor [`preview_scale`].
pub fn scaled_dims(w: u32, h: u32, max_px: u64) -> (u32, u32) {
    let s = preview_scale(w, h, max_px);
    if s >= 1.0 {
        (w, h)
    } else {
        (dim(w, s), dim(h, s))
    }
}

/// Reduce smoothly (`s < 1`) or enlarge with Lanczos (`s > 1`).
pub fn scale_image(img: &Image, s: f64) -> Image {
    if s > 1.0 {
        let up = |v: u32| ((v as f64 * s).round() as u32).max(1);
        return resize(img, up(img.width()), up(img.height()), FilterType::Lanczos3);
    }
    if s >= 1.0 {
        return img.clone();
    }
    let (tw, th) = (dim(img.width(), s), dim(img.height(), s));
    // First quick 2×2 halvings (resize with Triangle is slow on large frames), then
    // the exact size from the already smaller image.
    let mut cur = std::borrow::Cow::Borrowed(img);
    while cur.width().div_ceil(2) >= tw && cur.height().div_ceil(2) >= th && cur.width() > 1 {
        cur = std::borrow::Cow::Owned(crate::worker::half(&cur));
    }
    if cur.dimensions() == (tw, th) {
        return cur.into_owned();
    }
    resize(cur.as_ref(), tw, th, FilterType::Triangle)
}

fn scale_mask(m: &Mask, s: f64) -> Mask {
    let Some(gray) = image::GrayImage::from_raw(m.width, m.height, (*m.data).clone()) else {
        return m.clone();
    };
    let size = |v: u32| {
        if s > 1.0 {
            ((v as f64 * s).round() as u32).max(1)
        } else {
            dim(v, s)
        }
    };
    let out = resize(&gray, size(m.width), size(m.height), FilterType::Triangle);
    Mask {
        width: out.width(),
        height: out.height(),
        data: out.into_raw().into(),
    }
}

/// Rescale masks, styles, Image / Text / Path layers (together with positions) by `s` times.
pub fn scale_layers(layers: &mut [Layer], s: f64) {
    for l in layers {
        scale_layers(&mut l.filters, s);
        if let Some(m) = &mut l.mask {
            *m = scale_mask(m, s);
        }
        if let Some(st) = &mut l.style {
            **st = st.scaled(s as f32);
        }
        gc_algos::anim::scale_layer_tracks(l, s);
        match &mut l.kind {
            LayerKind::Image(il) => {
                let outline = il.corners().map(|p| p.map(|v| (v as f64 * s) as f32));
                il.image = scale_image(&il.image, s).into();
                il.x = (il.x as f64 * s).round() as i32;
                il.y = (il.y as f64 * s).round() as i32;
                il.set_corners(outline);
            }
            LayerKind::Group { children, .. } => scale_layers(children, s),
            LayerKind::Text(t) => {
                let s = s as f32;
                t.x *= s;
                t.y *= s;
                t.size = (t.size * s).max(1.0);
                t.box_width = t.box_width.map(|b| b * s);
                if let gc_core::Warp::Circle { radius, .. } = &mut t.warp {
                    *radius *= s;
                }
                if let gc_core::Warp::Wave {
                    amplitude, length, ..
                } = &mut t.warp
                {
                    *amplitude *= s;
                    *length *= s;
                }
            }
            LayerKind::Path(p) => p.scale(s as f32),
            LayerKind::Effect(_) | LayerKind::Adjustment(_) => {}
        }
    }
}

/// A document with a reduced source, masks and Image layers. `source` — an already reduced
/// source (cached by the caller), or `None` to reduce it here.
pub fn scale_document(doc: &Document, max_px: u64, source: Option<&Image>) -> Document {
    scale_document_by(doc, preview_scale(doc.width, doc.height, max_px), source)
}

/// The document reduced `s` times (`s ≥ 1` — an unchanged copy).
pub fn scale_document_by(doc: &Document, s: f64, source: Option<&Image>) -> Document {
    if s >= 1.0 {
        return doc.clone();
    }
    let src = source
        .cloned()
        .unwrap_or_else(|| scale_image(&doc.source, s));
    let mut layers = doc.layers.clone();
    scale_layers(&mut layers, s);
    Document {
        width: src.width(),
        height: src.height(),
        source: src.into(),
        layers,
        next_id: doc.next_id,
        anim: doc.anim,
    }
}

/// The document enlarged to `w`×`h` for the high-quality export: the source and raster
/// layers with Lanczos, masks, text, paths and styles to match. Effects stay as they are —
/// the renderer adapts them (`Renderer::set_res_scale`, with [`enlarged_scale`]).
pub fn enlarge_document(doc: &Document, w: u32, h: u32) -> Document {
    let s = enlarged_scale(doc, w);
    let source = resize(&*doc.source, w.max(1), h.max(1), FilterType::Lanczos3);
    let mut layers = doc.layers.clone();
    scale_layers(&mut layers, s);
    // Mask sizes must equal the canvas: rounding may leave them a pixel off.
    fit_masks(&mut layers, w.max(1), h.max(1));
    Document {
        width: source.width(),
        height: source.height(),
        source: source.into(),
        layers,
        next_id: doc.next_id,
        anim: doc.anim,
    }
}

/// How many times [`enlarge_document`] enlarges `doc` to width `w`.
pub fn enlarged_scale(doc: &Document, w: u32) -> f64 {
    w as f64 / doc.width.max(1) as f64
}

fn fit_masks(layers: &mut [Layer], w: u32, h: u32) {
    for l in layers {
        fit_masks(&mut l.filters, w, h);
        if let Some(m) = &mut l.mask
            && (m.width, m.height) != (w, h)
            && let Some(gray) = image::GrayImage::from_raw(m.width, m.height, (*m.data).clone())
        {
            let out = resize(&gray, w, h, FilterType::Triangle);
            *m = Mask {
                width: w,
                height: h,
                data: out.into_raw().into(),
            };
        }
        if let LayerKind::Group { children, .. } = &mut l.kind {
            fit_masks(children, w, h);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gc_core::{ImageLayer, LayerKind};

    #[test]
    fn scales_to_budget_keeping_aspect() {
        let mut doc = Document::new(Image::new(4000, 3000));
        let mut l = Layer::new(
            1,
            "img",
            LayerKind::Image(ImageLayer {
                image: Image::new(400, 200).into(),
                x: 1000,
                y: -500,
                frame: None,
                round: 0.0,
            }),
        );
        l.mask = Some(Mask::filled(4000, 3000, 255));
        doc.layers.push(l);
        let p = scale_document(&doc, 2_000_000, None);
        assert!(p.width as u64 * p.height as u64 <= 2_000_000);
        assert!((p.width as f64 / p.height as f64 - 4.0 / 3.0).abs() < 0.01);
        assert_eq!((p.source.width(), p.source.height()), (p.width, p.height));
        let l = &p.layers[0];
        let m = l.mask.as_ref().unwrap();
        assert_eq!((m.width, m.height), (p.width, p.height));
        assert_eq!(m.data.len(), (p.width * p.height) as usize);
        let LayerKind::Image(il) = &l.kind else {
            panic!()
        };
        let s = p.width as f64 / 4000.0;
        assert!((il.x as f64 - 1000.0 * s).abs() <= 1.0);
        assert!((il.image.width() as f64 - 400.0 * s).abs() <= 1.0);
    }

    #[test]
    fn enlarges_source_layers_and_masks_to_the_export_size() {
        let mut doc = Document::new(Image::new(30, 20));
        let mut l = Layer::new(
            1,
            "img",
            LayerKind::Image(ImageLayer {
                image: Image::new(10, 5).into(),
                x: 3,
                y: -2,
                frame: None,
                round: 0.0,
            }),
        );
        l.mask = Some(Mask::filled(30, 20, 255));
        doc.layers.push(l);
        let big = enlarge_document(&doc, 75, 50);
        assert_eq!((big.width, big.height), (75, 50));
        assert_eq!(big.source.dimensions(), (75, 50));
        let l = &big.layers[0];
        let m = l.mask.as_ref().unwrap();
        assert_eq!((m.width, m.height), (75, 50));
        let LayerKind::Image(il) = &l.kind else {
            panic!()
        };
        assert_eq!((il.x, il.y), (8, -5));
        assert_eq!(il.image.dimensions(), (25, 13));
        assert_eq!(enlarged_scale(&doc, 75), 2.5);
    }

    #[test]
    fn small_documents_untouched() {
        let doc = Document::new(Image::new(100, 50));
        assert_eq!(scale_document(&doc, 2_000_000, None), doc);
    }
}
