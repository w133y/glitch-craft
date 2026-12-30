//! Free layer transform (Ctrl+T): moving, scaling (including negative — a flip)
//! and rotating the box. The picture is recomputed from the original every time, so quality does not drop from
//! intermediate steps.
use crate::Image;
use crate::doc::{Layer, LayerKind};
use crate::transform::warp;
use image::imageops::{FilterType, resize};

/// The transform box: centre, half sides (in the box's own axes) and the clockwise angle, °.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub center: [f32; 2],
    pub half: [f32; 2],
    pub angle: f32,
}

impl Frame {
    /// The box of a rectangle without rotation.
    pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self {
            center: [x + w / 2.0, y + h / 2.0],
            half: [w / 2.0, h / 2.0],
            angle: 0.0,
        }
    }

    /// A point in the box's own axes (`u`, `v` from −1 to 1) → document coordinates.
    pub fn at(&self, u: f32, v: f32) -> [f32; 2] {
        let (s, c) = self.angle.to_radians().sin_cos();
        let (x, y) = (u * self.half[0], v * self.half[1]);
        [
            self.center[0] + x * c - y * s,
            self.center[1] + x * s + y * c,
        ]
    }

    /// Four corners clockwise from the top left.
    pub fn corners(&self) -> [[f32; 2]; 4] {
        [
            self.at(-1.0, -1.0),
            self.at(1.0, -1.0),
            self.at(1.0, 1.0),
            self.at(-1.0, 1.0),
        ]
    }

    /// The box through four corners clockwise from the top left (a turned, scaled or flipped
    /// rectangle; a slant is not kept).
    pub fn from_corners(c: [[f32; 2]; 4]) -> Self {
        let u = [c[1][0] - c[0][0], c[1][1] - c[0][1]];
        let v = [c[3][0] - c[0][0], c[3][1] - c[0][1]];
        let angle = u[1].atan2(u[0]);
        let (s, co) = angle.sin_cos();
        // Never a zero side: the transform divides by it.
        let side = |a: f32| if a.abs() < 0.5 { 0.5f32.copysign(a) } else { a };
        Self {
            center: [(c[0][0] + c[2][0]) / 2.0, (c[0][1] + c[2][1]) / 2.0],
            half: [
                side(u[0].hypot(u[1]) / 2.0),
                side((-v[0] * s + v[1] * co) / 2.0),
            ],
            angle: angle.to_degrees(),
        }
    }

    /// A document point → the box's own axes in pixels (without dividing by the half sides).
    pub fn local(&self, p: [f32; 2]) -> [f32; 2] {
        let (s, c) = self.angle.to_radians().sin_cos();
        let (dx, dy) = (p[0] - self.center[0], p[1] - self.center[1]);
        [dx * c + dy * s, -dx * s + dy * c]
    }
}

/// The linear part of the `from` → `to` mapping (2×2, row-major) and the scales along the box axes.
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

/// Recompute a picture lying in the document at (`x`, `y`) with box `from` → `to`.
/// `clip` — an output the size of the canvas at (0, 0) (for the document source), otherwise —
/// the bounding rectangle of the result. Returns the picture and its position.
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
    // Strong downscaling: a smoothed downscale first, otherwise bilinear sampling gives "sand".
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

/// The shift between two boxes that differ only by a move over whole pixels.
pub fn whole_shift(from: &Frame, to: &Frame) -> Option<[i32; 2]> {
    if from.half != to.half || from.angle != to.angle {
        return None;
    }
    let d = [to.center[0] - from.center[0], to.center[1] - from.center[1]];
    d.iter()
        .all(|v| (v - v.round()).abs() < 1e-2)
        .then(|| d.map(|v| v.round() as i32))
}

/// Layer `orig` (in its state at the start of the transform with box `from`) after box `to`.
/// Effects, adjustments and groups do not change.
pub fn transform_layer(orig: &Layer, from: &Frame, to: &Frame) -> Layer {
    let mut l = orig.clone();
    let before = key_basis(&l.kind);
    let (m, sx, sy) = linear(from, to);
    let pt = |p: [f32; 2]| {
        let d = apply(&m, [p[0] - from.center[0], p[1] - from.center[1]]);
        [to.center[0] + d[0], to.center[1] + d[1]]
    };
    let k = (sx * sy).abs().sqrt();
    match &mut l.kind {
        LayerKind::Image(im) => {
            let outline = im.corners().map(pt);
            if let Some([dx, dy]) = whole_shift(from, to) {
                // Only moved: the same pixels, not a copy of them.
                (im.x, im.y) = (im.x + dx, im.y + dy);
            } else {
                let (img, x, y) = warp_image(&im.image, im.x, im.y, from, to, None);
                im.image = img.into();
                (im.x, im.y) = (x, y);
            }
            im.set_corners(outline);
        }
        LayerKind::Text(tx) => {
            [tx.x, tx.y] = pt([tx.x, tx.y]);
            // Text is scaled uniformly; the flip is not passed on (it stays readable).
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
    // Keyframes go along: positions shift, sizes scale, rotations turn by the same amount.
    if let (Some(b), Some(a)) = (before, key_basis(&l.kind)) {
        for tr in &mut l.tracks {
            // v → v · mul + add.
            let (add, mul) = match tr.target.as_str() {
                "x" => ((a[0] - b[0]) as f64, 1.0),
                "y" => ((a[1] - b[1]) as f64, 1.0),
                "size" | "width" if b[2] > 0.0 => (0.0, (a[2] / b[2]) as f64),
                "rotation" => ((a[3] - b[3]) as f64, 1.0),
                _ => continue,
            };
            for k in &mut tr.keys {
                k.v = k.v * mul + add;
                for e in [&mut k.ease_in, &mut k.ease_out] {
                    if let crate::anim::Ease::Curve { slope, .. } = e {
                        *slope *= mul;
                    }
                }
            }
        }
    }
    l
}

/// What a layer's keys are measured from: the position (an image's corner, a text's
/// centre, a shape's top-left), the size (text) or line width (shape), the rotation (text).
pub(crate) fn key_basis(k: &LayerKind) -> Option<[f32; 4]> {
    match k {
        LayerKind::Image(im) => Some([im.x as f32, im.y as f32, 0.0, 0.0]),
        LayerKind::Text(t) => Some([t.x, t.y, t.size, t.rotation]),
        LayerKind::Path(p) => {
            let line = p.polyline();
            let lo = line
                .iter()
                .fold([f32::MAX; 2], |m, q| [m[0].min(q[0]), m[1].min(q[1])]);
            line.first().map(|_| [lo[0], lo[1], p.width, 0.0])
        }
        _ => None,
    }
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
                frame: None,
                round: 0.0,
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
    fn keys_follow_the_transform() {
        use crate::anim::{Key, Track};
        let mut l = img_layer(10, 10, 0, 0);
        l.tracks = vec![Track::new(
            "x",
            vec![Key::new(0.0, 0.0), Key::new(1.0, 50.0)],
        )];
        let from = Frame::rect(0.0, 0.0, 10.0, 10.0);
        let mut to = from;
        to.center = [to.center[0] + 7.0, to.center[1]];
        let out = transform_layer(&l, &from, &to);
        let LayerKind::Image(im) = &out.kind else {
            panic!()
        };
        assert_eq!(im.x, 7);
        let v: Vec<f64> = out.tracks[0].keys.iter().map(|k| k.v).collect();
        assert_eq!(v, [7.0, 57.0]);
    }

    #[test]
    fn identity_move_and_scale() {
        let l = img_layer(40, 20, 10, 5);
        let from = Frame::rect(10.0, 5.0, 40.0, 20.0);
        let same = transform_layer(&l, &from, &from);
        assert_eq!(same, l);
        let mut to = from;
        to.center[0] += 7.0;
        let moved = transform_layer(&l, &from, &to);
        assert_eq!(pos(&moved), (40, 20, 17, 5));
        let (LayerKind::Image(a), LayerKind::Image(b)) = (&l.kind, &moved.kind) else {
            unreachable!()
        };
        assert!(
            crate::Shared::ptr_eq(&a.image, &b.image),
            "a move keeps the pixels"
        );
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
        // A negative half is a flip: the size and place are the same.
        let to = Frame {
            half: [-20.0, 10.0],
            ..from
        };
        assert_eq!(pos(&transform_layer(&l, &from, &to)), (40, 20, 0, 0));
    }

    #[test]
    fn a_turned_picture_keeps_its_outline() {
        let l = img_layer(40, 20, 0, 0);
        let from = Frame::rect(0.0, 0.0, 40.0, 20.0);
        let to = Frame {
            angle: 30.0,
            ..from
        };
        let out = transform_layer(&l, &from, &to);
        let LayerKind::Image(im) = &out.kind else {
            panic!()
        };
        assert!(im.frame.is_some());
        let near =
            |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01;
        for (a, b) in im.corners().iter().zip(to.corners()) {
            assert!(near(*a, b), "{a:?} vs {b:?}");
        }
        // The next transform starts from the turned box.
        let back = Frame::from_corners(im.corners());
        assert!((back.angle - 30.0).abs() < 0.01 && near(back.half, to.half));
        assert!(near(back.center, to.center));
        // Moving keeps the outline on the picture.
        let mut moved = to;
        moved.center[0] += 5.0;
        let LayerKind::Image(m) = &transform_layer(&out, &back, &moved).kind else {
            panic!()
        };
        assert!(near(
            m.corners()[0],
            [to.corners()[0][0] + 5.0, to.corners()[0][1]]
        ));
        // A flip of a plain picture is still a plain rectangle.
        let flip = Frame {
            half: [-20.0, 10.0],
            ..from
        };
        let LayerKind::Image(f) = &transform_layer(&l, &from, &flip).kind else {
            panic!()
        };
        assert_eq!(f.frame, None);
        // A flipped, turned outline is read back with a negative side.
        let c = to.corners();
        let mirrored = Frame::from_corners([c[1], c[0], c[3], c[2]]);
        assert!(mirrored.half[1] * mirrored.half[0] < 0.0);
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
