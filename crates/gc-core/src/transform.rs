//! Трансформації документа: поворот, віддзеркалення, обрізання, зміна розміру.
//! Змінюються джерело, маски й шари-зображення (разом із позиціями); ефекти — без змін.
use crate::doc::{Document, Layer, LayerKind, Mask};
use crate::history::Command;
use crate::{DocError, Image};
use image::GrayImage;
use image::imageops::{self, FilterType};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transform {
    /// За годинниковою стрілкою.
    Rot90,
    Rot180,
    /// Проти годинникової стрілки.
    Rot270,
    FlipH,
    FlipV,
    Crop {
        x: u32,
        y: u32,
        w: u32,
        h: u32,
    },
    Resize {
        w: u32,
        h: u32,
    },
}

impl Transform {
    /// Розмір документа після трансформації.
    pub fn size(self, w: u32, h: u32) -> (u32, u32) {
        match self {
            Transform::Rot90 | Transform::Rot270 => (h, w),
            Transform::Rot180 | Transform::FlipH | Transform::FlipV => (w, h),
            Transform::Crop { w, h, .. } | Transform::Resize { w, h } => (w.max(1), h.max(1)),
        }
    }

    fn image<P: image::Pixel + 'static>(
        self,
        img: &image::ImageBuffer<P, Vec<P::Subpixel>>,
        doc_w: u32,
        doc_h: u32,
        filter: FilterType,
    ) -> image::ImageBuffer<P, Vec<P::Subpixel>> {
        match self {
            Transform::Rot90 => imageops::rotate90(img),
            Transform::Rot180 => imageops::rotate180(img),
            Transform::Rot270 => imageops::rotate270(img),
            Transform::FlipH => imageops::flip_horizontal(img),
            Transform::FlipV => imageops::flip_vertical(img),
            Transform::Crop { x, y, w, h } => imageops::crop_imm(img, x, y, w, h).to_image(),
            Transform::Resize { w, h } => {
                let (iw, ih) = scaled(img.width(), img.height(), doc_w, doc_h, w, h);
                imageops::resize(img, iw, ih, filter)
            }
        }
    }

    /// Нова позиція шару-зображення розміром `iw`×`ih` у документі `w`×`h`.
    fn position(self, x: i32, y: i32, iw: u32, ih: u32, w: u32, h: u32) -> (i32, i32) {
        let (w, h, iw, ih) = (w as i32, h as i32, iw as i32, ih as i32);
        match self {
            Transform::Rot90 => (h - (y + ih), x),
            Transform::Rot180 => (w - (x + iw), h - (y + ih)),
            Transform::Rot270 => (y, w - (x + iw)),
            Transform::FlipH => (w - (x + iw), y),
            Transform::FlipV => (x, h - (y + ih)),
            Transform::Crop { x: cx, y: cy, .. } => (x - cx as i32, y - cy as i32),
            Transform::Resize { w: nw, h: nh } => (
                (x as f64 * nw as f64 / w as f64).round() as i32,
                (y as f64 * nh as f64 / h as f64).round() as i32,
            ),
        }
    }
}

/// Точка документа `w`×`h` після трансформації.
fn point(t: Transform, x: f32, y: f32, w: u32, h: u32) -> (f32, f32) {
    let (w, h) = (w as f32, h as f32);
    match t {
        Transform::Rot90 => (h - y, x),
        Transform::Rot180 => (w - x, h - y),
        Transform::Rot270 => (y, w - x),
        Transform::FlipH => (w - x, y),
        Transform::FlipV => (x, h - y),
        Transform::Crop { x: cx, y: cy, .. } => (x - cx as f32, y - cy as f32),
        Transform::Resize { w: nw, h: nh } => (x * nw as f32 / w, y * nh as f32 / h),
    }
}

/// Розмір зображення `iw`×`ih` після зміни розміру документа `w`×`h` → `nw`×`nh`.
fn scaled(iw: u32, ih: u32, w: u32, h: u32, nw: u32, nh: u32) -> (u32, u32) {
    let f = |v: u32, a: u32, b: u32| ((v as f64 * b as f64 / a as f64).round() as u32).max(1);
    (f(iw, w, nw), f(ih, h, nh))
}

fn mask(m: &Mask, t: Transform, w: u32, h: u32) -> Mask {
    let Some(g) = GrayImage::from_raw(m.width, m.height, (*m.data).clone()) else {
        return m.clone();
    };
    let out = t.image(&g, w, h, FilterType::Triangle);
    Mask {
        width: out.width(),
        height: out.height(),
        data: out.into_raw().into(),
    }
}

fn layers(ls: &mut [Layer], t: Transform, w: u32, h: u32) {
    for l in ls {
        if let Some(m) = &mut l.mask {
            *m = mask(m, t, w, h);
        }
        if let (Transform::Resize { w: nw, h: nh }, Some(st)) = (t, &mut l.style) {
            let k = ((nw as f32 / w as f32) * (nh as f32 / h as f32)).sqrt();
            **st = st.scaled(k);
        }
        match &mut l.kind {
            LayerKind::Image(im) => {
                let (iw, ih) = im.image.dimensions();
                let (x, y) = t.position(im.x, im.y, iw, ih, w, h);
                // Обрізання не ріже шар-зображення: він лише зсувається.
                if !matches!(t, Transform::Crop { .. }) {
                    im.image = (t.image(&im.image, w, h, FilterType::Triangle)).into();
                }
                (im.x, im.y) = (x, y);
            }
            LayerKind::Group { children } => layers(children, t, w, h),
            LayerKind::Text(tx) => {
                // Текст лишається читабельним: зсувається центр, поворот додається,
                // при віддзеркаленні дзеркалиться лише кут.
                (tx.x, tx.y) = point(t, tx.x, tx.y, w, h);
                tx.rotation = match t {
                    Transform::Rot90 => tx.rotation + 90.0,
                    Transform::Rot180 => tx.rotation + 180.0,
                    Transform::Rot270 => tx.rotation + 270.0,
                    Transform::FlipH | Transform::FlipV => -tx.rotation,
                    _ => tx.rotation,
                }
                .rem_euclid(360.0);
                if let Transform::Resize { w: nw, h: nh } = t {
                    let k = ((nw as f32 / w as f32) * (nh as f32 / h as f32)).sqrt();
                    tx.size = (tx.size * k).max(1.0);
                    tx.box_width = tx.box_width.map(|b| b * k);
                }
            }
            LayerKind::Path(pl) => {
                // Вузли — як точки, ручки — як різниця перетворених точок.
                for n in &mut pl.nodes {
                    let p = point(t, n.p[0], n.p[1], w, h);
                    let v = |d: [f32; 2]| {
                        let q = point(t, n.p[0] + d[0], n.p[1] + d[1], w, h);
                        [q.0 - p.0, q.1 - p.1]
                    };
                    (n.h_in, n.h_out) = (v(n.h_in), v(n.h_out));
                    n.p = [p.0, p.1];
                }
                if let Transform::Resize { w: nw, h: nh } = t {
                    pl.width *= ((nw as f32 / w as f32) * (nh as f32 / h as f32)).sqrt();
                }
            }
            LayerKind::Effect(_) | LayerKind::Adjustment(_) => {}
        }
    }
}

impl Document {
    /// Копія документа після трансформації.
    pub fn transformed(&self, t: Transform) -> Document {
        let (w, h) = (self.width, self.height);
        let t = match t {
            // Обрізання — у межах документа.
            Transform::Crop { x, y, w: cw, h: ch } => {
                let (x, y) = (x.min(w - 1), y.min(h - 1));
                Transform::Crop {
                    x,
                    y,
                    w: cw.clamp(1, w - x),
                    h: ch.clamp(1, h - y),
                }
            }
            Transform::Resize { w: nw, h: nh } => Transform::Resize {
                w: nw.max(1),
                h: nh.max(1),
            },
            t => t,
        };
        let source: Image = t.image(&self.source, w, h, FilterType::Lanczos3);
        let mut ls = self.layers.clone();
        layers(&mut ls, t, w, h);
        let (nw, nh) = t.size(w, h);
        Document {
            width: nw,
            height: nh,
            source: source.into(),
            layers: ls,
            next_id: self.next_id,
            anim: self.anim,
        }
    }
}

/// Замінити документ повністю (трансформації). Обмін — симетричний.
pub struct ReplaceDocument {
    pub doc: Document,
    pub label: String,
}

impl Command for ReplaceDocument {
    fn apply(&mut self, doc: &mut Document) -> Result<(), DocError> {
        std::mem::swap(doc, &mut self.doc);
        Ok(())
    }
    fn revert(&mut self, doc: &mut Document) -> Result<(), DocError> {
        self.apply(doc)
    }
    fn label(&self) -> String {
        self.label.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::ImageLayer;

    /// Документ 6×4: джерело з унікальними пікселями, шар-зображення 2×1 у (1, 2), маска.
    fn doc() -> Document {
        let src = Image::from_fn(6, 4, |x, y| image::Rgba([x as u8, y as u8, 0, 255]));
        let mut d = Document::new(src);
        let img = Image::from_fn(2, 1, |x, _| image::Rgba([100 + x as u8, 0, 0, 255]));
        let mut l = Layer::new(
            1,
            "img",
            LayerKind::Image(ImageLayer {
                image: img.into(),
                x: 1,
                y: 2,
            }),
        );
        let mut m = Mask::filled(6, 4, 0);
        m.set(5, 0, 255);
        l.mask = Some(m);
        d.layers.push(l);
        d.next_id = 2;
        d
    }

    fn img_layer(d: &Document) -> (&Image, i32, i32) {
        match &d.layers[0].kind {
            LayerKind::Image(im) => (&im.image, im.x, im.y),
            _ => panic!(),
        }
    }

    /// Піксель шару-зображення, що лежав у документі в (1, 2), опиняється в (px, py).
    fn layer_px_at(d: &Document, px: i32, py: i32) -> u8 {
        let (img, x, y) = img_layer(d);
        img.get_pixel((px - x) as u32, (py - y) as u32).0[0]
    }

    #[test]
    fn rotations_and_flips_move_everything_together() {
        let d = doc();
        // Піксель джерела (1, 2) і перший піксель шару (теж у (1, 2)).
        for (t, (nx, ny)) in [
            (Transform::Rot90, (4 - 1 - 2, 1)),
            (Transform::Rot180, (6 - 1 - 1, 4 - 1 - 2)),
            (Transform::Rot270, (2, 6 - 1 - 1)),
            (Transform::FlipH, (6 - 1 - 1, 2)),
            (Transform::FlipV, (1, 4 - 1 - 2)),
        ] {
            let r = d.transformed(t);
            assert_eq!((r.width, r.height), t.size(6, 4), "{t:?}");
            assert_eq!((r.source.width(), r.source.height()), (r.width, r.height));
            let p = r.source.get_pixel(nx as u32, ny as u32).0;
            assert_eq!((p[0], p[1]), (1, 2), "{t:?}");
            assert_eq!(layer_px_at(&r, nx, ny), 100, "{t:?}");
            let m = r.layers[0].mask.as_ref().unwrap();
            assert_eq!((m.width, m.height), (r.width, r.height));
            assert_eq!(m.data.iter().filter(|&&v| v == 255).count(), 1);
        }
        // Чотири повороти — та сама картинка.
        let back = (0..4).fold(d.clone(), |a, _| a.transformed(Transform::Rot90));
        assert_eq!(back, d);
    }

    #[test]
    fn crop_and_resize() {
        let d = doc();
        let c = d.transformed(Transform::Crop {
            x: 1,
            y: 1,
            w: 9,
            h: 2,
        });
        assert_eq!((c.width, c.height), (5, 2));
        assert_eq!(c.source.get_pixel(0, 0).0[..2], [1, 1]);
        assert_eq!((img_layer(&c).1, img_layer(&c).2), (0, 1));
        assert_eq!(img_layer(&c).0.width(), 2);
        let r = d.transformed(Transform::Resize { w: 12, h: 8 });
        assert_eq!((r.width, r.height), (12, 8));
        let (img, x, y) = img_layer(&r);
        assert_eq!((img.width(), img.height(), x, y), (4, 2, 2, 4));
        assert_eq!(r.layers[0].mask.as_ref().unwrap().width, 12);
    }

    #[test]
    fn replace_document_swaps_and_undoes() {
        let mut d = doc();
        let before = d.clone();
        let mut cmd = ReplaceDocument {
            doc: d.transformed(Transform::Rot90),
            label: "Rotate".into(),
        };
        cmd.apply(&mut d).unwrap();
        assert_eq!((d.width, d.height), (4, 6));
        cmd.revert(&mut d).unwrap();
        assert_eq!(d, before);
    }
}
