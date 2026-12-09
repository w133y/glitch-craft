//! Вільна трансформація шару (Ctrl+T): переміщення, масштаб (зокрема від'ємний — віддзеркалення)
//! і поворот рамки. Картинка перераховується з оригіналу щоразу, тож якість не падає від
//! проміжних кроків.
use crate::Image;
use crate::doc::{Layer, LayerKind};
use crate::transform::warp;
use image::imageops::{FilterType, resize};

/// Рамка трансформації: центр, половини сторін (у власних осях рамки) і кут за годинниковою, °.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub center: [f32; 2],
    pub half: [f32; 2],
    pub angle: f32,
}

impl Frame {
    /// Рамка прямокутника без повороту.
    pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self {
            center: [x + w / 2.0, y + h / 2.0],
            half: [w / 2.0, h / 2.0],
            angle: 0.0,
        }
    }

    /// Точка у власних осях рамки (`u`, `v` від −1 до 1) → координати документа.
    pub fn at(&self, u: f32, v: f32) -> [f32; 2] {
        let (s, c) = self.angle.to_radians().sin_cos();
        let (x, y) = (u * self.half[0], v * self.half[1]);
        [
            self.center[0] + x * c - y * s,
            self.center[1] + x * s + y * c,
        ]
    }

    /// Чотири кути за годинниковою стрілкою від лівого верхнього.
    pub fn corners(&self) -> [[f32; 2]; 4] {
        [
            self.at(-1.0, -1.0),
            self.at(1.0, -1.0),
            self.at(1.0, 1.0),
            self.at(-1.0, 1.0),
        ]
    }

    /// Точка документа → власні осі рамки в пікселях (без ділення на половини сторін).
    pub fn local(&self, p: [f32; 2]) -> [f32; 2] {
        let (s, c) = self.angle.to_radians().sin_cos();
        let (dx, dy) = (p[0] - self.center[0], p[1] - self.center[1]);
        [dx * c + dy * s, -dx * s + dy * c]
    }
}

/// Лінійна частина відображення `from` → `to` (2×2, за рядками) і масштаби по осях рамки.
fn linear(from: &Frame, to: &Frame) -> ([f32; 4], f32, f32) {
    let sx = to.half[0] / nonzero(from.half[0]);
    let sy = to.half[1] / nonzero(from.half[1]);
    let (s0, c0) = (-from.angle).to_radians().sin_cos();
    let (s1, c1) = to.angle.to_radians().sin_cos();
    // M = R(to) · diag(sx, sy) · R(−from)
    let a = [sx * c0, -sx * s0, sy * s0, sy * c0];
    let m = [
        c1 * a[0] - s1 * a[2],
        c1 * a[1] - s1 * a[3],
        s1 * a[0] + c1 * a[2],
        s1 * a[1] + c1 * a[3],
    ];
    (m, sx, sy)
}

fn nonzero(v: f32) -> f32 {
    if v.abs() < 1e-6 { 1e-6 } else { v }
}

fn apply(m: &[f32; 4], v: [f32; 2]) -> [f32; 2] {
    [m[0] * v[0] + m[1] * v[1], m[2] * v[0] + m[3] * v[1]]
}

fn inverse(m: &[f32; 4]) -> [f32; 4] {
    let det = nonzero(m[0] * m[3] - m[1] * m[2]);
    [m[3] / det, -m[1] / det, -m[2] / det, m[0] / det]
}

/// Перерахувати картинку, що лежить у документі в (`x`, `y`), рамкою `from` → `to`.
/// `clip` — вихід розміром із полотно в (0, 0) (для джерела документа), інакше —
/// обмежувальний прямокутник результату. Повертає картинку і її позицію.
pub fn warp_image(
    img: &Image,
    x: i32,
    y: i32,
    from: &Frame,
    to: &Frame,
    clip: Option<(u32, u32)>,
) -> (Image, i32, i32) {
    let (m, sx, sy) = linear(from, to);
    let inv = inverse(&m);
    let (iw, ih) = (img.width() as f32, img.height() as f32);
    let fwd = |p: [f32; 2]| {
        let d = apply(&m, [p[0] - from.center[0], p[1] - from.center[1]]);
        [to.center[0] + d[0], to.center[1] + d[1]]
    };
    let (bx, by, bw, bh) = match clip {
        Some((w, h)) => (0.0, 0.0, w, h),
        None => {
            let (x, y) = (x as f32, y as f32);
            let pts = [[x, y], [x + iw, y], [x + iw, y + ih], [x, y + ih]].map(fwd);
            let lo = pts
                .iter()
                .fold([f32::MAX; 2], |a, p| [a[0].min(p[0]), a[1].min(p[1])]);
            let hi = pts
                .iter()
                .fold([f32::MIN; 2], |a, p| [a[0].max(p[0]), a[1].max(p[1])]);
            let (bx, by) = ((lo[0] + 1e-3).floor(), (lo[1] + 1e-3).floor());
            let bw = ((hi[0] - bx - 1e-3).ceil().max(1.0) as u32).min(16384);
            let bh = ((hi[1] - by - 1e-3).ceil().max(1.0) as u32).min(16384);
            (bx, by, bw, bh)
        }
    };
    // Сильне зменшення: спершу згладжене зменшення, інакше білінійна вибірка дає «пісок».
    let (kx, ky) = (sx.abs().min(1.0), sy.abs().min(1.0));
    let small = (kx < 0.6 || ky < 0.6).then(|| {
        let w = ((iw * kx).round() as u32).max(1);
        let h = ((ih * ky).round() as u32).max(1);
        resize(img, w, h, FilterType::Triangle)
    });
    let (src, px, py) = match &small {
        Some(s) => (s, s.width() as f32 / iw, s.height() as f32 / ih),
        None => (img, 1.0, 1.0),
    };
    let (x0, y0) = (x as f32, y as f32);
    let out = warp(
        src,
        bw,
        bh,
        |ox, oy| {
            let d = [ox + bx - to.center[0], oy + by - to.center[1]];
            let q = apply(&inv, d);
            (
                (q[0] + from.center[0] - x0) * px,
                (q[1] + from.center[1] - y0) * py,
            )
        },
        false,
    );
    (out, bx as i32, by as i32)
}

/// Шар `orig` (у стані на початку трансформації з рамкою `from`) після рамки `to`.
/// Ефекти, корекції й групи не змінюються.
pub fn transform_layer(orig: &Layer, from: &Frame, to: &Frame) -> Layer {
    let mut l = orig.clone();
    let (m, sx, sy) = linear(from, to);
    let pt = |p: [f32; 2]| {
        let d = apply(&m, [p[0] - from.center[0], p[1] - from.center[1]]);
        [to.center[0] + d[0], to.center[1] + d[1]]
    };
    let k = (sx * sy).abs().sqrt();
    match &mut l.kind {
        LayerKind::Image(im) => {
            let (img, x, y) = warp_image(&im.image, im.x, im.y, from, to, None);
            im.image = img.into();
            (im.x, im.y) = (x, y);
        }
        LayerKind::Text(tx) => {
            [tx.x, tx.y] = pt([tx.x, tx.y]);
            // Текст масштабується рівномірно; віддзеркалення не передається (лишається читабельним).
            let ky = sy.abs().max(1e-3);
            tx.size = (tx.size * ky).clamp(1.0, 4000.0);
            tx.box_width = tx.box_width.map(|b| (b * sx.abs()).max(8.0));
            tx.rotation = (tx.rotation + to.angle - from.angle + 180.0).rem_euclid(360.0) - 180.0;
        }
        LayerKind::Path(pl) => {
            for n in &mut pl.nodes {
                n.p = pt(n.p);
                n.h_in = apply(&m, n.h_in);
                n.h_out = apply(&m, n.h_out);
            }
            pl.width *= k;
        }
        LayerKind::Effect(_) | LayerKind::Adjustment(_) | LayerKind::Group { .. } => {}
    }
    l
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::ImageLayer;

    fn img_layer(w: u32, h: u32, x: i32, y: i32) -> Layer {
        let img = Image::from_pixel(w, h, image::Rgba([200, 10, 10, 255]));
        Layer::new(
            1,
            "img",
            LayerKind::Image(ImageLayer {
                image: img.into(),
                x,
                y,
            }),
        )
    }

    fn pos(l: &Layer) -> (u32, u32, i32, i32) {
        match &l.kind {
            LayerKind::Image(im) => (im.image.width(), im.image.height(), im.x, im.y),
            _ => panic!(),
        }
    }

    #[test]
    fn identity_move_and_scale() {
        let l = img_layer(40, 20, 10, 5);
        let from = Frame::rect(10.0, 5.0, 40.0, 20.0);
        let same = transform_layer(&l, &from, &from);
        assert_eq!(same, l);
        let mut to = from;
        to.center[0] += 7.0;
        assert_eq!(pos(&transform_layer(&l, &from, &to)), (40, 20, 17, 5));
        let to = Frame {
            half: [40.0, 5.0],
            ..from
        };
        let r = transform_layer(&l, &from, &to);
        assert_eq!(pos(&r), (80, 10, -10, 10));
    }

    #[test]
    fn rotate_quarter_and_flip() {
        let l = img_layer(40, 20, 0, 0);
        let from = Frame::rect(0.0, 0.0, 40.0, 20.0);
        let to = Frame {
            angle: 90.0,
            ..from
        };
        let (w, h, x, y) = pos(&transform_layer(&l, &from, &to));
        assert_eq!((w, h, x, y), (20, 40, 10, -10));
        // Від'ємна половина — віддзеркалення: розмір і місце ті самі.
        let to = Frame {
            half: [-20.0, 10.0],
            ..from
        };
        assert_eq!(pos(&transform_layer(&l, &from, &to)), (40, 20, 0, 0));
    }

    #[test]
    fn frame_points_round_trip() {
        let f = Frame {
            center: [50.0, 40.0],
            half: [20.0, 10.0],
            angle: 30.0,
        };
        let c = f.corners();
        let q = f.local(c[2]);
        assert!((q[0] - 20.0).abs() < 1e-3 && (q[1] - 10.0).abs() < 1e-3);
    }
}
