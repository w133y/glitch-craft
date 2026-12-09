//! Layer falloff: rasterising the shape into a mask and colour by distance.
use crate::blend::mix_layer;
use gc_core::{Falloff, Image, Layer, Mask};
use rayon::prelude::*;
use std::borrow::Cow;

/// Falloff strength mask of the document size.
pub fn falloff_mask(f: &Falloff, w: u32, h: u32) -> Mask {
    let g = f.geometry(w, h);
    let mut data = vec![0u8; (w as usize) * (h as usize)];
    data.par_chunks_mut(w.max(1) as usize)
        .enumerate()
        .for_each(|(y, row)| {
            for (x, v) in row.iter_mut().enumerate() {
                let s = g.strength(g.distance(x as u32, y as u32));
                *v = (s * 255.0).round() as u8;
            }
        });
    Mask {
        width: w,
        height: h,
        data: data.into(),
    }
}

/// Layer mask with the falloff applied: painted × shape; `None` — the layer applies fully everywhere.
pub fn effective_mask(l: &Layer, w: u32, h: u32) -> Option<Cow<'_, Mask>> {
    let shape = l
        .falloff
        .as_ref()
        .filter(|f| f.enabled && f.affects_strength)
        .map(|f| falloff_mask(f, w, h));
    match (l.mask.as_ref(), shape) {
        (None, None) => None,
        (Some(m), None) => Some(Cow::Borrowed(m)),
        (None, Some(s)) => Some(Cow::Owned(s)),
        (Some(m), Some(mut s)) => {
            s.data
                .par_chunks_mut(w.max(1) as usize)
                .enumerate()
                .for_each(|(y, row)| {
                    for (x, v) in row.iter_mut().enumerate() {
                        let k = m.get(x as u32, y as u32) as u32;
                        *v = ((*v as u32 * k + 127) / 255) as u8;
                    }
                });
            Some(Cow::Owned(s))
        }
    }
}

/// Colour by distance over the layer output (the output alpha is kept).
pub fn apply_color(out: &Image, f: &Falloff) -> Image {
    let (w, h) = out.dimensions();
    let g = f.geometry(w, h);
    let mut grad = out.clone();
    grad.par_chunks_mut((w * 4).max(4) as usize)
        .enumerate()
        .for_each(|(y, row)| {
            for x in 0..w as usize {
                let c = f.color.at(g.distance(x as u32, y as u32).clamp(0.0, 1.0));
                for i in 0..3 {
                    row[x * 4 + i] = (c[i] * 255.0).round() as u8;
                }
            }
        });
    mix_layer(out, &grad, f.color.blend, f.color.opacity / 100.0, None)
}

/// Whether the layer has colour by distance.
pub fn has_color(l: &Layer) -> bool {
    l.falloff
        .as_ref()
        .is_some_and(|f| f.enabled && f.color.enabled && f.color.opacity > 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gc_core::{BlendMode, LayerKind};
    use gc_palette::Rgb;

    #[test]
    fn mask_and_combination() {
        let f = Falloff {
            radius: 0.2,
            spread: 10.0,
            ..Falloff::default()
        };
        let m = falloff_mask(&f, 40, 20);
        assert_eq!(m.get(20, 10), 255);
        assert_eq!(m.get(0, 0), 0);
        let mut l = Layer::new(1, "a", LayerKind::Adjustment(Default::default()));
        assert!(effective_mask(&l, 40, 20).is_none());
        l.falloff = Some(f.clone());
        let mut half = Mask::filled(40, 20, 128);
        half.set(20, 10, 255);
        l.mask = Some(half);
        let e = effective_mask(&l, 40, 20).unwrap();
        assert_eq!(e.get(20, 10), 255);
        assert_eq!(e.get(21, 10), 128);
        assert_eq!(e.get(0, 0), 0);
        // Colour only: the mask does not change.
        l.falloff = Some(Falloff {
            affects_strength: false,
            ..f
        });
        assert_eq!(effective_mask(&l, 40, 20).unwrap().get(0, 0), 128);
    }

    #[test]
    fn color_by_distance_keeps_alpha() {
        let img = Image::from_pixel(30, 30, image::Rgba([128, 128, 128, 90]));
        let mut f = Falloff {
            radius: 0.5,
            ..Falloff::default()
        };
        f.color = gc_core::ColorRamp {
            enabled: true,
            stops: vec![(0.0, Rgb(255, 0, 0)), (1.0, Rgb(0, 0, 255))],
            blend: BlendMode::Normal,
            opacity: 100.0,
        };
        let r = apply_color(&img, &f);
        let c = r.get_pixel(15, 15).0;
        assert!(c[0] > 200 && c[2] < 60, "{c:?}");
        let e = r.get_pixel(0, 0).0;
        assert!(e[2] > c[2] && e[0] < c[0], "{e:?}");
        assert!(r.pixels().all(|p| p[3] == 90));
    }
}
