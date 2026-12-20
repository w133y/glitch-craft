//! Document transforms: rotation (by 90° and by any angle), flip, crop,
//! image and canvas resize.
//! The source, masks and image layers change (together with positions); effects stay unchanged.
use crate::doc::{Document, Layer, LayerKind, Mask};
use crate::history::Command;
use crate::{DocError, Image};
use image::imageops::{self, FilterType};
use image::{GrayImage, ImageBuffer, Pixel};
use rayon::prelude::*;

/// The pixel resampling method when resizing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Resample {
    /// Nearest neighbour: crisp pixels (pixel art, dithering).
    Nearest,
    Bilinear,
    /// The sharpest for photos.
    #[default]
    Lanczos,
}

impl Resample {
    pub const ALL: [Resample; 3] = [Resample::Lanczos, Resample::Bilinear, Resample::Nearest];

    fn filter(self) -> FilterType {
        match self {
            Resample::Nearest => FilterType::Nearest,
            Resample::Bilinear => FilterType::Triangle,
            Resample::Lanczos => FilterType::Lanczos3,
        }
    }
}

/// What to fill the new canvas area with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fill {
    #[default]
    Transparent,
    Color([u8; 4]),
    /// Extend the edge pixels.
    Edge,
}

/// What to do with the corners after rotating by an arbitrary angle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RotateFit {
    /// Expand the canvas, the corners are transparent.
    #[default]
    Expand,
    /// Crop to the largest inscribed rectangle with the document's aspect ratio.
    Crop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transform {
    /// Clockwise.
    Rot90,
    Rot180,
    /// Counter-clockwise.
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
        filter: Resample,
    },
    /// Canvas size: the old content goes at (x, y) of the new `w`×`h` canvas
    /// (a negative offset or a smaller canvas — a crop).
    Canvas {
        w: u32,
        h: u32,
        x: i32,
        y: i32,
        fill: Fill,
    },
    /// A clockwise rotation by `centi` hundredths of a degree.
    Rotate {
        centi: i32,
        fit: RotateFit,
    },
}

/// The size of the bounding rectangle of a `w`×`h` document rotated by `deg`°.
pub fn rotated_size(w: u32, h: u32, deg: f32) -> (u32, u32) {
    let (s, c) = deg.to_radians().sin_cos();
    let (s, c) = (s.abs(), c.abs());
    let f = |v: f32| ((v - 1e-3).ceil() as u32).max(1);
    let (w, h) = (w as f32, h as f32);
    (f(w * c + h * s), f(w * s + h * c))
}

/// The largest rectangle with aspect `aw`:`ah` that fits in a `w`×`h` document
/// rotated by `deg`° (the centres coincide). Returns its width and height.
pub fn inscribed(w: u32, h: u32, deg: f32, aw: f32, ah: f32) -> (f32, f32) {
    let (s, c) = deg.to_radians().sin_cos();
    let (s, c) = (s.abs(), c.abs());
    let (w, h) = (w as f32, h as f32);
    let k = (w / (aw * c + ah * s)).min(h / (aw * s + ah * c));
    (aw * k, ah * k)
}

/// The content bounds (x, y, width, height) without flat borders: the background is the colour of the top left
/// pixel (transparent if it is transparent), `tol` is the channel tolerance. `None` — nothing to crop.
pub fn trim_bounds(img: &Image, tol: u8) -> Option<(u32, u32, u32, u32)> {
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    let bg = img.get_pixel(0, 0).0;
    let clear = bg[3] <= tol;
    let content = |p: &[u8; 4]| {
        if clear {
            p[3] > tol
        } else {
            p.iter().zip(bg).any(|(&a, b)| a.abs_diff(b) > tol)
        }
    };
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for (x, y, p) in img.enumerate_pixels() {
        if content(&p.0) {
            (x0, y0) = (x0.min(x), y0.min(y));
            (x1, y1) = (x1.max(x + 1), y1.max(y + 1));
        }
    }
    if x0 >= x1 || (x0, y0, x1, y1) == (0, 0, w, h) {
        return None;
    }
    Some((x0, y0, x1 - x0, y1 - y0))
}

/// The coordinate mapping when rotating a `w`×`h` document by `deg`° with canvas expansion.
#[derive(Clone, Copy)]
struct Rot {
    sin: f32,
    cos: f32,
    /// The centres of the old and new canvas.
    c0: [f32; 2],
    c1: [f32; 2],
}

impl Rot {
    fn new(w: u32, h: u32, deg: f32) -> Self {
        let (sin, cos) = deg.to_radians().sin_cos();
        let (nw, nh) = rotated_size(w, h, deg);
        Self {
            sin,
            cos,
            c0: [w as f32 / 2.0, h as f32 / 2.0],
            c1: [nw as f32 / 2.0, nh as f32 / 2.0],
        }
    }
    fn fwd(&self, x: f32, y: f32) -> (f32, f32) {
        let (dx, dy) = (x - self.c0[0], y - self.c0[1]);
        (
            self.c1[0] + dx * self.cos - dy * self.sin,
            self.c1[1] + dx * self.sin + dy * self.cos,
        )
    }
    fn inv(&self, x: f32, y: f32) -> (f32, f32) {
        let (dx, dy) = (x - self.c1[0], y - self.c1[1]);
        (
            self.c0[0] + dx * self.cos + dy * self.sin,
            self.c0[1] - dx * self.sin + dy * self.cos,
        )
    }
}

/// Resample an image through the inverse mapping `inv` (the output pixel centre →
/// a source point) bilinearly. Outside the source — transparent (`edge` — extend the edges).
/// RGBA is mixed with premultiplied alpha so the edges do not darken.
pub fn warp<P>(
    img: &ImageBuffer<P, Vec<u8>>,
    out_w: u32,
    out_h: u32,
    inv: impl Fn(f32, f32) -> (f32, f32) + Sync,
    edge: bool,
) -> ImageBuffer<P, Vec<u8>>
where
    P: Pixel<Subpixel = u8> + Send + Sync,
{
    let n = P::CHANNEL_COUNT as usize;
    let alpha = n == 4;
    let (iw, ih) = (img.width() as i64, img.height() as i64);
    let src = img.as_raw();
    let mut out = vec![0u8; out_w as usize * out_h as usize * n];
    if iw == 0 || ih == 0 || out.is_empty() {
        return ImageBuffer::from_raw(out_w, out_h, out).expect("size");
    }
    let px = |x: i64, y: i64, acc: &mut [f32; 4], wt: f32| {
        let (x, y) = if edge {
            (x.clamp(0, iw - 1), y.clamp(0, ih - 1))
        } else if x < 0 || y < 0 || x >= iw || y >= ih {
            return;
        } else {
            (x, y)
        };
        let i = (y * iw + x) as usize * n;
        let a = if alpha {
            src[i + 3] as f32 / 255.0
        } else {
            1.0
        };
        for c in 0..n {
            let v = src[i + c] as f32;
            acc[c] += wt * if alpha && c < 3 { v * a } else { v };
        }
    };
    out.par_chunks_mut(out_w as usize * n)
        .enumerate()
        .for_each(|(y, row)| {
            for x in 0..out_w as usize {
                let (sx, sy) = inv(x as f32 + 0.5, y as f32 + 0.5);
                let (sx, sy) = (sx - 0.5, sy - 0.5);
                let (fx, fy) = (sx.floor(), sy.floor());
                let (tx, ty) = (sx - fx, sy - fy);
                let (x0, y0) = (fx as i64, fy as i64);
                let mut acc = [0f32; 4];
                px(x0, y0, &mut acc, (1.0 - tx) * (1.0 - ty));
                px(x0 + 1, y0, &mut acc, tx * (1.0 - ty));
                px(x0, y0 + 1, &mut acc, (1.0 - tx) * ty);
                px(x0 + 1, y0 + 1, &mut acc, tx * ty);
                let o = &mut row[x * n..x * n + n];
                if alpha {
                    let a = acc[3];
                    let k = if a > 0.0 { 255.0 / a } else { 0.0 };
                    for c in 0..3 {
                        o[c] = (acc[c] * k).round().clamp(0.0, 255.0) as u8;
                    }
                    o[3] = a.round().clamp(0.0, 255.0) as u8;
                } else {
                    for c in 0..n {
                        o[c] = acc[c].round().clamp(0.0, 255.0) as u8;
                    }
                }
            }
        });
    ImageBuffer::from_raw(out_w, out_h, out).expect("size")
}

impl Transform {
    /// The document size after the transform.
    pub fn size(self, w: u32, h: u32) -> (u32, u32) {
        match self {
            Transform::Rot90 | Transform::Rot270 => (h, w),
            Transform::Rot180 | Transform::FlipH | Transform::FlipV => (w, h),
            Transform::Crop { w, h, .. }
            | Transform::Resize { w, h, .. }
            | Transform::Canvas { w, h, .. } => (w.max(1), h.max(1)),
            Transform::Rotate { centi, .. } => rotated_size(w, h, centi as f32 / 100.0),
        }
    }

    /// The source, a mask or an image layer (only Rot*, Flip*, Crop, Resize).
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
            Transform::Resize { w, h, .. } => {
                let (iw, ih) = scaled(img.width(), img.height(), doc_w, doc_h, w, h);
                imageops::resize(img, iw, ih, filter)
            }
            Transform::Canvas { .. } | Transform::Rotate { .. } => {
                unreachable!("canvas / rotate are handled separately")
            }
        }
    }

    /// The new position of an `iw`×`ih` image layer in a `w`×`h` document.
    fn position(self, x: i32, y: i32, iw: u32, ih: u32, w: u32, h: u32) -> (i32, i32) {
        let (w, h, iw, ih) = (w as i32, h as i32, iw as i32, ih as i32);
        match self {
            Transform::Rot90 => (h - (y + ih), x),
            Transform::Rot180 => (w - (x + iw), h - (y + ih)),
            Transform::Rot270 => (y, w - (x + iw)),
            Transform::FlipH => (w - (x + iw), y),
            Transform::FlipV => (x, h - (y + ih)),
            Transform::Crop { x: cx, y: cy, .. } => (x - cx as i32, y - cy as i32),
            Transform::Resize { w: nw, h: nh, .. } => (
                (x as f64 * nw as f64 / w as f64).round() as i32,
                (y as f64 * nh as f64 / h as f64).round() as i32,
            ),
            Transform::Canvas { x: dx, y: dy, .. } => (x + dx, y + dy),
            Transform::Rotate { .. } => (x, y),
        }
    }
}

/// A point of a `w`×`h` document after the transform.
fn point(t: Transform, x: f32, y: f32, w: u32, h: u32) -> (f32, f32) {
    let (w, h) = (w as f32, h as f32);
    match t {
        Transform::Rot90 => (h - y, x),
        Transform::Rot180 => (w - x, h - y),
        Transform::Rot270 => (y, w - x),
        Transform::FlipH => (w - x, y),
        Transform::FlipV => (x, h - y),
        Transform::Crop { x: cx, y: cy, .. } => (x - cx as f32, y - cy as f32),
        Transform::Resize { w: nw, h: nh, .. } => (x * nw as f32 / w, y * nh as f32 / h),
        Transform::Canvas { x: dx, y: dy, .. } => (x + dx as f32, y + dy as f32),
        Transform::Rotate { centi, .. } => {
            Rot::new(w as u32, h as u32, centi as f32 / 100.0).fwd(x, y)
        }
    }
}

/// The size of an `iw`×`ih` image after resizing the document `w`×`h` → `nw`×`nh`.
fn scaled(iw: u32, ih: u32, w: u32, h: u32, nw: u32, nh: u32) -> (u32, u32) {
    let f = |v: u32, a: u32, b: u32| ((v as f64 * b as f64 / a as f64).round() as u32).max(1);
    (f(iw, w, nw), f(ih, h, nh))
}

/// The neighbouring pixel for the "edges" fill: the coordinate clamped to the old canvas bounds.
fn clamp_to(v: i64, n: u32) -> u32 {
    v.clamp(0, n as i64 - 1) as u32
}

fn mask(m: &Mask, t: Transform, w: u32, h: u32) -> Mask {
    let Some(g) = GrayImage::from_raw(m.width, m.height, (*m.data).clone()) else {
        return m.clone();
    };
    let out = match t {
        // The new canvas area takes the value of the nearest mask edge.
        Transform::Canvas {
            w: nw, h: nh, x, y, ..
        } => GrayImage::from_fn(nw.max(1), nh.max(1), |px, py| {
            *g.get_pixel(
                clamp_to(px as i64 - x as i64, g.width()),
                clamp_to(py as i64 - y as i64, g.height()),
            )
        }),
        Transform::Rotate { centi, .. } => {
            let r = Rot::new(w, h, centi as f32 / 100.0);
            let (nw, nh) = t.size(w, h);
            warp(&g, nw, nh, |x, y| r.inv(x, y), true)
        }
        _ => t.image(&g, w, h, FilterType::Triangle),
    };
    Mask {
        width: out.width(),
        height: out.height(),
        data: out.into_raw().into(),
    }
}

/// An image layer after rotation: the new picture and the position of its bounding rectangle.
fn rotate_image(img: &Image, x: i32, y: i32, r: &Rot) -> (Image, i32, i32) {
    let (iw, ih) = (img.width() as f32, img.height() as f32);
    let (x, y) = (x as f32, y as f32);
    let pts = [(x, y), (x + iw, y), (x + iw, y + ih), (x, y + ih)].map(|(a, b)| r.fwd(a, b));
    let lo = pts
        .iter()
        .fold((f32::MAX, f32::MAX), |a, p| (a.0.min(p.0), a.1.min(p.1)));
    let hi = pts
        .iter()
        .fold((f32::MIN, f32::MIN), |a, p| (a.0.max(p.0), a.1.max(p.1)));
    // A 1e-3 tolerance: a right angle must not add an extra row through sin / cos error.
    let (bx, by) = ((lo.0 + 1e-3).floor(), (lo.1 + 1e-3).floor());
    let bw = ((hi.0 - bx - 1e-3).ceil() as u32).max(1);
    let bh = ((hi.1 - by - 1e-3).ceil() as u32).max(1);
    let out = warp(
        img,
        bw,
        bh,
        |px, py| {
            let (sx, sy) = r.inv(px + bx, py + by);
            (sx - x, sy - y)
        },
        false,
    );
    (out, bx as i32, by as i32)
}

fn layers(ls: &mut [Layer], t: Transform, w: u32, h: u32) {
    let filter = match t {
        Transform::Resize { filter, .. } => filter.filter(),
        _ => FilterType::Triangle,
    };
    let (nw, nh) = t.size(w, h);
    // The linear part of the point mapping (the rest is a shift): keys move with the layers.
    let o = point(t, 0.0, 0.0, w, h);
    let (px, py) = (point(t, 1.0, 0.0, w, h), point(t, 0.0, 1.0, w, h));
    let lin = [
        [(px.0 - o.0) as f64, (py.0 - o.0) as f64],
        [(px.1 - o.1) as f64, (py.1 - o.1) as f64],
    ];
    let flip = matches!(t, Transform::FlipH | Transform::FlipV);
    for l in ls {
        layers(&mut l.filters, t, w, h);
        if let Some(m) = &mut l.mask {
            *m = mask(m, t, w, h);
        }
        let before = crate::free::key_basis(&l.kind);
        if let LayerKind::Effect(e) = &mut l.kind {
            // A moved effect result: its offset (fractions of the canvas) turns with the
            // canvas and keeps its size in pixels.
            let (sx, sy) = (w as f64 / nw as f64, h as f64 / nh as f64);
            let off = |x: f64, y: f64| {
                [
                    (lin[0][0] * x + lin[0][1] * y * h as f64 / w as f64) * sx,
                    (lin[1][0] * x * w as f64 / h as f64 + lin[1][1] * y) * sy,
                ]
            };
            let p = off(e.place.x as f64, e.place.y as f64);
            (e.place.x, e.place.y) = (p[0] as f32, p[1] as f32);
            e.place.clamp();
            // In the same units: x in widths, y in heights.
            let m = [
                [lin[0][0] * sx, lin[0][1] * h as f64 / w as f64 * sx],
                [lin[1][0] * w as f64 / h as f64 * sy, lin[1][1] * sy],
            ];
            map_xy_tracks(
                &mut e.motion.tracks,
                ("place.x", "place.y"),
                m,
                [0.0; 2],
                [0.0; 2],
            );
        }
        if let (Transform::Resize { w: nw, h: nh, .. }, Some(st)) = (t, &mut l.style) {
            let k = ((nw as f32 / w as f32) * (nh as f32 / h as f32)).sqrt();
            **st = st.scaled(k);
        }
        match &mut l.kind {
            LayerKind::Image(im) => {
                let outline = im.corners().map(|p| {
                    let (x, y) = point(t, p[0], p[1], w, h);
                    [x, y]
                });
                match t {
                    Transform::Rotate { centi, .. } => {
                        let r = Rot::new(w, h, centi as f32 / 100.0);
                        let (img, x, y) = rotate_image(&im.image, im.x, im.y, &r);
                        im.image = img.into();
                        (im.x, im.y) = (x, y);
                    }
                    _ => {
                        let (iw, ih) = im.image.dimensions();
                        let (x, y) = t.position(im.x, im.y, iw, ih, w, h);
                        // Crop and canvas do not cut an image layer: it only moves.
                        if !matches!(t, Transform::Crop { .. } | Transform::Canvas { .. }) {
                            im.image = (t.image(&im.image, w, h, filter)).into();
                        }
                        (im.x, im.y) = (x, y);
                    }
                }
                // The corners keep their order from the picture's own top left, so a flip
                // or a quarter turn shows in the outline as well.
                im.set_corners(outline);
            }
            LayerKind::Group { children, .. } => layers(children, t, w, h),
            LayerKind::Text(tx) => {
                // Text stays readable: the centre moves, the rotation is added,
                // on a flip only the angle is mirrored.
                (tx.x, tx.y) = point(t, tx.x, tx.y, w, h);
                tx.rotation = match t {
                    Transform::Rot90 => tx.rotation + 90.0,
                    Transform::Rot180 => tx.rotation + 180.0,
                    Transform::Rot270 => tx.rotation + 270.0,
                    Transform::Rotate { centi, .. } => tx.rotation + centi as f32 / 100.0,
                    Transform::FlipH | Transform::FlipV => -tx.rotation,
                    _ => tx.rotation,
                }
                .rem_euclid(360.0);
                if let Transform::Resize { w: nw, h: nh, .. } = t {
                    let k = ((nw as f32 / w as f32) * (nh as f32 / h as f32)).sqrt();
                    tx.size = (tx.size * k).max(1.0);
                    tx.box_width = tx.box_width.map(|b| b * k);
                }
            }
            LayerKind::Path(pl) => {
                // Nodes — as points, handles — as the difference of transformed points.
                for n in &mut pl.nodes {
                    let p = point(t, n.p[0], n.p[1], w, h);
                    let v = |d: [f32; 2]| {
                        let q = point(t, n.p[0] + d[0], n.p[1] + d[1], w, h);
                        [q.0 - p.0, q.1 - p.1]
                    };
                    (n.h_in, n.h_out) = (v(n.h_in), v(n.h_out));
                    n.p = [p.0, p.1];
                }
                if let Transform::Resize { w: nw, h: nh, .. } = t {
                    pl.width *= ((nw as f32 / w as f32) * (nh as f32 / h as f32)).sqrt();
                }
            }
            LayerKind::Effect(_) | LayerKind::Adjustment(_) => {}
        }
        if let (false, Some(b), Some(a)) =
            (l.tracks.is_empty(), before, crate::free::key_basis(&l.kind))
        {
            let (b, a) = (b.map(|v| v as f64), a.map(|v| v as f64));
            // The shift: where the stored position went, less its linear part.
            let c = [
                a[0] - lin[0][0] * b[0] - lin[0][1] * b[1],
                a[1] - lin[1][0] * b[0] - lin[1][1] * b[1],
            ];
            map_xy_tracks(&mut l.tracks, ("x", "y"), lin, c, [b[0], b[1]]);
            for tr in &mut l.tracks {
                let (add, mul) = match tr.target.as_str() {
                    "size" | "width" if b[2] > 0.0 => (0.0, a[2] / b[2]),
                    "rotation" if flip => (0.0, -1.0),
                    "rotation" => (a[3] - b[3], 1.0),
                    _ => continue,
                };
                map_keys(tr, mul, add);
            }
        }
    }
}

/// `v → v · mul + add` on every key (the handle slopes scale too).
fn map_keys(tr: &mut crate::anim::Track, mul: f64, add: f64) {
    for k in &mut tr.keys {
        k.v = k.v * mul + add;
        for e in [&mut k.ease_in, &mut k.ease_out] {
            if let crate::anim::Ease::Curve { slope, .. } = e {
                *slope *= mul;
            }
        }
    }
}

/// Position keys through `(x, y) → m · (x, y) + c`. A new coordinate that depends on one old
/// one takes that one's keys (a quarter turn swaps the X and Y keys); one that mixes both
/// (a free rotation) keeps its own key times, with the other coordinate at those times
/// (`stored` when it has no keys).
fn map_xy_tracks(
    tracks: &mut Vec<crate::anim::Track>,
    (tx, ty): (&str, &str),
    m: [[f64; 2]; 2],
    c: [f64; 2],
    stored: [f64; 2],
) {
    let find = |name: &str| tracks.iter().find(|t| t.target == name).cloned();
    let (old_x, old_y) = (find(tx), find(ty));
    if old_x.is_none() && old_y.is_none() {
        return;
    }
    let value = |tr: &Option<crate::anim::Track>, at: f32, i: usize| {
        tr.as_ref().and_then(|t| t.value(at)).unwrap_or(stored[i])
    };
    let make = |row: [f64; 2], c: f64, name: &str| -> Option<crate::anim::Track> {
        let (own, other, oi) = match (row[0] != 0.0, row[1] != 0.0) {
            (true, false) => (old_x.as_ref()?, None, 0),
            (false, true) => (old_y.as_ref()?, None, 1),
            _ => match (&old_x, &old_y) {
                (Some(x), _) => (x, Some(&old_y), 0),
                (None, Some(y)) => (y, Some(&old_x), 1),
                (None, None) => return None,
            },
        };
        let mut tr = own.clone();
        tr.target = name.into();
        let (mul, other_i) = (row[oi], 1 - oi);
        map_keys(&mut tr, mul, c);
        if let Some(o) = other {
            for k in &mut tr.keys {
                k.v += row[other_i] * value(o, k.t, other_i);
            }
        }
        Some(tr)
    };
    let (nx, ny) = (make(m[0], c[0], tx), make(m[1], c[1], ty));
    tracks.retain(|t| t.target != tx && t.target != ty);
    tracks.extend(nx);
    tracks.extend(ny);
}

/// The new source for "Canvas size".
fn canvas_source(src: &Image, nw: u32, nh: u32, x: i32, y: i32, fill: Fill) -> Image {
    let (w, h) = src.dimensions();
    let bg = match fill {
        Fill::Transparent => [0; 4],
        Fill::Color(c) => c,
        Fill::Edge => [0; 4],
    };
    Image::from_fn(nw, nh, |px, py| {
        let (sx, sy) = (px as i64 - x as i64, py as i64 - y as i64);
        let inside = sx >= 0 && sy >= 0 && sx < w as i64 && sy < h as i64;
        if inside || fill == Fill::Edge {
            *src.get_pixel(clamp_to(sx, w), clamp_to(sy, h))
        } else {
            image::Rgba(bg)
        }
    })
}

impl Document {
    /// A copy of the document after the transform.
    pub fn transformed(&self, t: Transform) -> Document {
        let (w, h) = (self.width, self.height);
        let t = match t {
            // Crop — within the document.
            Transform::Crop { x, y, w: cw, h: ch } => {
                let (x, y) = (x.min(w - 1), y.min(h - 1));
                Transform::Crop {
                    x,
                    y,
                    w: cw.clamp(1, w - x),
                    h: ch.clamp(1, h - y),
                }
            }
            Transform::Resize {
                w: nw,
                h: nh,
                filter,
            } => Transform::Resize {
                w: nw.max(1),
                h: nh.max(1),
                filter,
            },
            Transform::Canvas {
                w: nw,
                h: nh,
                x,
                y,
                fill,
            } => Transform::Canvas {
                w: nw.max(1),
                h: nh.max(1),
                x,
                y,
                fill,
            },
            // Rotate with crop — expand, then cut out the inscribed rectangle.
            Transform::Rotate {
                centi,
                fit: RotateFit::Crop,
            } => {
                let deg = centi as f32 / 100.0;
                let e = self.transformed(Transform::Rotate {
                    centi,
                    fit: RotateFit::Expand,
                });
                let (iw, ih) = inscribed(w, h, deg, w as f32, h as f32);
                // A 1 px inset from the edges — no semi-transparent fringe.
                let shrink = if centi % 9000 == 0 { 0.0 } else { 1.0 };
                let cw = ((iw - 2.0 * shrink).floor() as u32).max(1);
                let ch = ((ih - 2.0 * shrink).floor() as u32).max(1);
                let x = (e.width.saturating_sub(cw)) / 2;
                let y = (e.height.saturating_sub(ch)) / 2;
                return e.transformed(Transform::Crop { x, y, w: cw, h: ch });
            }
            t => t,
        };
        let source: Image = match t {
            Transform::Canvas {
                w: nw,
                h: nh,
                x,
                y,
                fill,
            } => canvas_source(&self.source, nw, nh, x, y, fill),
            Transform::Rotate { centi, .. } => {
                let r = Rot::new(w, h, centi as f32 / 100.0);
                let (nw, nh) = t.size(w, h);
                warp(&self.source, nw, nh, |x, y| r.inv(x, y), false)
            }
            Transform::Resize { filter, .. } => t.image(&self.source, w, h, filter.filter()),
            _ => t.image(&self.source, w, h, FilterType::Lanczos3),
        };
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

/// Replace the document entirely (transforms). The swap is symmetric.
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

    /// A 6×4 document: a source with unique pixels, a 2×1 image layer at (1, 2), a mask.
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
                frame: None,
                round: 0.0,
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

    /// The image layer pixel that was at (1, 2) in the document ends up at (px, py).
    fn layer_px_at(d: &Document, px: i32, py: i32) -> u8 {
        let (img, x, y) = img_layer(d);
        img.get_pixel((px - x) as u32, (py - y) as u32).0[0]
    }

    #[test]
    fn rotations_and_flips_move_everything_together() {
        let d = doc();
        // The source pixel (1, 2) and the first layer pixel (also at (1, 2)).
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
        // Four rotations — the same picture.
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
        let r = d.transformed(Transform::Resize {
            w: 12,
            h: 8,
            filter: Resample::Lanczos,
        });
        assert_eq!((r.width, r.height), (12, 8));
        let (img, x, y) = img_layer(&r);
        assert_eq!((img.width(), img.height(), x, y), (4, 2, 2, 4));
        assert_eq!(r.layers[0].mask.as_ref().unwrap().width, 12);
    }

    #[test]
    fn canvas_size_pads_crops_and_moves_layers() {
        let d = doc();
        let red = [255, 0, 0, 255];
        let c = d.transformed(Transform::Canvas {
            w: 10,
            h: 6,
            x: 2,
            y: 1,
            fill: Fill::Color(red),
        });
        assert_eq!((c.width, c.height), (10, 6));
        assert_eq!(c.source.get_pixel(0, 0).0, red);
        assert_eq!(c.source.get_pixel(2 + 3, 1 + 2).0[..2], [3, 2]);
        assert_eq!((img_layer(&c).1, img_layer(&c).2), (3, 3));
        let m = c.layers[0].mask.as_ref().unwrap();
        assert_eq!((m.width, m.height), (10, 6));
        // The mask edge is extended: (5, 0) → (7, 1) and to the right of it.
        assert_eq!(m.get(7, 1), 255);
        assert_eq!(m.get(9, 0), 255);
        // Edges: the new area is a copy of the edge pixels.
        let e = d.transformed(Transform::Canvas {
            w: 8,
            h: 4,
            x: 1,
            y: 0,
            fill: Fill::Edge,
        });
        assert_eq!(e.source.get_pixel(0, 3).0[..2], [0, 3]);
        assert_eq!(e.source.get_pixel(7, 0).0[..2], [5, 0]);
        // Transparent and a smaller canvas (a crop with a negative offset).
        let t = d.transformed(Transform::Canvas {
            w: 3,
            h: 3,
            x: -1,
            y: -1,
            fill: Fill::Transparent,
        });
        assert_eq!(t.source.get_pixel(0, 0).0, [1, 1, 0, 255]);
    }

    #[test]
    fn free_rotation_matches_quarter_turn_and_expands() {
        let d = doc();
        let r = d.transformed(Transform::Rotate {
            centi: 9000,
            fit: RotateFit::Expand,
        });
        let q = d.transformed(Transform::Rot90);
        assert_eq!((r.width, r.height), (4, 6));
        assert_eq!(r.source, q.source);
        assert_eq!(img_layer(&r).0.dimensions(), img_layer(&q).0.dimensions());
        assert_eq!(
            (img_layer(&r).1, img_layer(&r).2),
            (img_layer(&q).1, img_layer(&q).2)
        );
        // 30°: the canvas is wider, the corners transparent, the centre opaque.
        let big = Document::new(Image::from_pixel(100, 60, image::Rgba([9, 9, 9, 255])));
        let e = big.transformed(Transform::Rotate {
            centi: 3000,
            fit: RotateFit::Expand,
        });
        assert_eq!((e.width, e.height), rotated_size(100, 60, 30.0));
        assert!(e.width > 100 && e.height > 60);
        assert_eq!(e.source.get_pixel(0, 0).0[3], 0);
        assert_eq!(
            e.source.get_pixel(e.width / 2, e.height / 2).0,
            [9, 9, 9, 255]
        );
        // Crop: the aspect is kept, not a single transparent pixel.
        let c = big.transformed(Transform::Rotate {
            centi: -1250,
            fit: RotateFit::Crop,
        });
        assert!(c.width < 100 && c.height < 60);
        assert!(((c.width as f32 / c.height as f32) - 100.0 / 60.0).abs() < 0.05);
        assert!(c.source.pixels().all(|p| p.0[3] == 255));
    }

    #[test]
    fn inscribed_rect_fits() {
        assert_eq!(inscribed(100, 50, 0.0, 2.0, 1.0), (100.0, 50.0));
        let (w, h) = inscribed(100, 100, 45.0, 1.0, 1.0);
        assert!((w - 70.71).abs() < 0.05 && (h - w).abs() < 1e-3);
    }

    #[test]
    fn trim_finds_content() {
        let mut img = Image::from_pixel(10, 8, image::Rgba([255, 255, 255, 255]));
        img.put_pixel(3, 2, image::Rgba([0, 0, 0, 255]));
        img.put_pixel(6, 5, image::Rgba([250, 250, 250, 255]));
        assert_eq!(trim_bounds(&img, 8), Some((3, 2, 1, 1)));
        assert_eq!(trim_bounds(&img, 0), Some((3, 2, 4, 4)));
        let clear = Image::from_fn(6, 6, |x, y| {
            image::Rgba([
                0,
                0,
                0,
                if (2..4).contains(&x) && y == 1 {
                    255
                } else {
                    0
                },
            ])
        });
        assert_eq!(trim_bounds(&clear, 0), Some((2, 1, 2, 1)));
        assert_eq!(
            trim_bounds(&Image::from_pixel(4, 4, image::Rgba([1; 4])), 0),
            None
        );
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
