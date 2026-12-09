//! A reduced copy of the document for a quick preview while dragging sliders.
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

pub fn scale_image(img: &Image, s: f64) -> Image {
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
    let out = resize(
        &gray,
        dim(m.width, s),
        dim(m.height, s),
        FilterType::Triangle,
    );
    Mask {
        width: out.width(),
        height: out.height(),
        data: out.into_raw().into(),
    }
}

/// Downscale masks and Image layers (together with positions) by `s` times.
pub fn scale_layers(layers: &mut [Layer], s: f64) {
    for l in layers {
        if let Some(m) = &mut l.mask {
            *m = scale_mask(m, s);
        }
        if let Some(st) = &mut l.style {
            **st = st.scaled(s as f32);
        }
        match &mut l.kind {
            LayerKind::Image(il) => {
                il.image = scale_image(&il.image, s).into();
                il.x = (il.x as f64 * s).round() as i32;
                il.y = (il.y as f64 * s).round() as i32;
            }
            LayerKind::Group { children } => scale_layers(children, s),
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
    fn small_documents_untouched() {
        let doc = Document::new(Image::new(100, 50));
        assert_eq!(scale_document(&doc, 2_000_000, None), doc);
    }
}
