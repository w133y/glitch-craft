//! Retouching the pixels of a picture as in Photoshop: Dodge and Burn (lighten, darken) and
//! Liquify (push, twirl, pucker, bloat, restore). They work on the selected picture layer, on
//! the picture an effect is over, or on the document's own photo; one stroke is one history
//! step, a selection limits it.
use crate::mask_paint::falloff;
use crate::state::DocTab;
use gc_core::history::PixelPatch;
use gc_core::{Image, LayerId, LayerKind, Shared};
use rayon::prelude::*;
use std::sync::Arc;

/// Which tones Dodge and Burn change most.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tones {
    Shadows,
    Midtones,
    Highlights,
}

impl Tones {
    pub const ALL: [Tones; 3] = [Tones::Shadows, Tones::Midtones, Tones::Highlights];

    pub fn key(self) -> &'static str {
        match self {
            Tones::Shadows => "tones-shadows",
            Tones::Midtones => "tones-midtones",
            Tones::Highlights => "tones-highlights",
        }
    }

    /// The value 0–1 changed by `e`: above 0 — lighter, below — darker (−1 … 1).
    fn apply(self, v: f32, e: f32) -> f32 {
        const K: f32 = 1.0 / 3.0;
        match self {
            Tones::Highlights => v * (1.0 + e * K),
            Tones::Midtones => {
                let p = if e >= 0.0 {
                    1.0 / (1.0 + e)
                } else {
                    1.0 - e * 0.75
                };
                v.max(0.0).powf(p)
            }
            Tones::Shadows => {
                let f = e.abs() * K;
                if e >= 0.0 {
                    f + v - f * v
                } else {
                    ((v - f) / (1.0 - f)).max(0.0)
                }
            }
        }
        .clamp(0.0, 1.0)
    }
}

/// The brush of Dodge and Burn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToneOpts {
    /// Diameter, document pixels.
    pub size: f32,
    pub hardness: f32,
    /// How strongly one stroke changes the tones, 0–1.
    pub exposure: f32,
    pub tones: Tones,
    /// Keep the hue and do not clip to pure black or white.
    pub protect: bool,
}

impl Default for ToneOpts {
    fn default() -> Self {
        Self {
            size: 80.0,
            hardness: 0.0,
            exposure: 0.5,
            tones: Tones::Midtones,
            protect: true,
        }
    }
}

/// What the Liquify brush does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WarpMode {
    /// Push the pixels where the brush goes.
    Push,
    /// Turn them clockwise, or the other way with Alt.
    Twirl,
    /// Draw them to the centre.
    Pucker,
    /// Blow them out from the centre.
    Bloat,
    /// Bring back what was there.
    Restore,
}

impl WarpMode {
    pub const ALL: [WarpMode; 5] = [
        WarpMode::Push,
        WarpMode::Twirl,
        WarpMode::Pucker,
        WarpMode::Bloat,
        WarpMode::Restore,
    ];

    pub fn key(self) -> &'static str {
        match self {
            WarpMode::Push => "warp-push",
            WarpMode::Twirl => "warp-twirl",
            WarpMode::Pucker => "warp-pucker",
            WarpMode::Bloat => "warp-bloat",
            WarpMode::Restore => "warp-restore",
        }
    }

    /// Goes on while the button is held still.
    pub fn holds(self) -> bool {
        self != WarpMode::Push
    }
}

/// The brush of Liquify.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WarpOpts {
    pub mode: WarpMode,
    /// Diameter, document pixels.
    pub size: f32,
    /// 0 — the edge of the brush does little, 1 — nearly as much as its centre.
    pub hardness: f32,
    /// How fast it works, 0–1.
    pub strength: f32,
}

impl Default for WarpOpts {
    fn default() -> Self {
        Self {
            mode: WarpMode::Push,
            size: 160.0,
            hardness: 0.2,
            strength: 0.6,
        }
    }
}

/// Whose pixels are retouched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pixels {
    Layer(LayerId),
    /// The document's own photo.
    Source,
}

impl Pixels {
    fn layer(self) -> Option<LayerId> {
        match self {
            Pixels::Layer(id) => Some(id),
            Pixels::Source => None,
        }
    }
}

/// Why there is nothing to retouch: the translation key of the explanation.
pub type Refused = &'static str;

/// Dodge or Burn in progress.
struct Tone {
    base: Shared<Image>,
    cov: Vec<f32>,
    clip: Option<Vec<u8>>,
    opts: ToneOpts,
    /// 1 — lighter, −1 — darker.
    sign: f32,
    last: Option<[f32; 2]>,
}

fn luma(c: [f32; 3]) -> f32 {
    0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2]
}

/// One pixel with exposure `e` (−1 … 1).
fn toned(px: [u8; 4], tones: Tones, e: f32, protect: bool) -> [u8; 4] {
    let c = [px[0], px[1], px[2]].map(|v| v as f32 / 255.0);
    let out = if protect {
        let l = luma(c);
        let to = tones.apply(l, e);
        // The tone changes, the colour stays: scaled, and drawn to the grey of the same tone
        // when a channel would clip.
        let scaled = if l > 1e-4 {
            c.map(|v| v * to / l)
        } else {
            [to; 3]
        };
        let max = scaled[0].max(scaled[1]).max(scaled[2]);
        if max > 1.0 && max > to {
            let k = (1.0 - to) / (max - to);
            scaled.map(|v| to + (v - to) * k)
        } else {
            scaled
        }
    } else {
        c.map(|v| tones.apply(v, e))
    };
    let b = out.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
    [b[0], b[1], b[2], px[3]]
}

/// The pixel box of a circle on a `w`×`h` picture (`None` — beside it).
fn circle_box(c: [f32; 2], r: f32, w: u32, h: u32) -> Option<[u32; 4]> {
    let lo = |v: f32| (v - r).floor().max(0.0) as u32;
    let hi = |v: f32, m: u32| ((v + r).ceil().max(0.0) as u32 + 1).min(m);
    let b = [lo(c[0]), lo(c[1]), hi(c[0], w), hi(c[1], h)];
    (b[0] < b[2] && b[1] < b[3]).then_some(b)
}

fn join(a: Option<[u32; 4]>, b: Option<[u32; 4]>) -> Option<[u32; 4]> {
    match (a, b) {
        (Some(a), Some(b)) => Some([
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ]),
        (a, b) => a.or(b),
    }
}

/// The points of a stroke from `a` (not included) to `b`, at most `step` apart.
fn dabs(a: Option<[f32; 2]>, b: [f32; 2], step: f32) -> Vec<[f32; 2]> {
    let Some(a) = a else { return vec![b] };
    let d = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
    let n = (d / step.max(0.5)).ceil().max(1.0) as usize;
    (1..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
        })
        .collect()
}

/// Rows `y0..y1` of the picture's bytes, to be written in parallel: (y, the row).
fn rows(
    img: &mut Image,
    y0: u32,
    y1: u32,
) -> impl IndexedParallelIterator<Item = (u32, &mut [u8])> {
    let w = img.width() as usize * 4;
    let raw: &mut [u8] = &mut *img;
    raw[y0 as usize * w..y1 as usize * w]
        .par_chunks_mut(w)
        .enumerate()
        .map(move |(i, r)| (y0 + i as u32, r))
}

impl Tone {
    /// Continue to `p` (the picture's own pixels). Strokes over one place do not pile up
    /// until the button is released.
    fn to(&mut self, img: &mut Shared<Image>, p: [f32; 2]) -> bool {
        let r = (self.opts.size / 2.0).max(0.5);
        let (w, h) = img.dimensions();
        let mut dirty = None;
        for c in dabs(self.last, p, r / 4.0) {
            let Some(b) = circle_box(c, r, w, h) else {
                continue;
            };
            dirty = join(dirty, Some(b));
            for y in b[1]..b[3] {
                for x in b[0]..b[2] {
                    let (dx, dy) = (x as f32 + 0.5 - c[0], y as f32 + 0.5 - c[1]);
                    let f = falloff((dx * dx + dy * dy).sqrt() / r, self.opts.hardness);
                    let v = &mut self.cov[(y * w + x) as usize];
                    *v = v.max(f);
                }
            }
        }
        self.last = Some(p);
        let Some([x0, y0, x1, y1]) = dirty else {
            return false;
        };
        let (base, cov, clip, o, sign) = (&self.base, &self.cov, &self.clip, self.opts, self.sign);
        rows(img, y0, y1).for_each(|(y, row)| {
            for x in x0..x1 {
                let i = (y * w + x) as usize;
                let mut e = cov[i];
                if let Some(c) = clip {
                    e *= c[i] as f32 / 255.0;
                }
                if e <= 0.0 {
                    continue;
                }
                let px = base.get_pixel(x, y).0;
                let v = toned(px, o.tones, sign * e * o.exposure, o.protect);
                row[x as usize * 4..x as usize * 4 + 4].copy_from_slice(&v);
            }
        });
        true
    }
}

/// Where every place of the picture takes its pixel from: the shift, on a grid of cells.
#[derive(Clone)]
struct Field {
    /// A cell, pixels.
    cell: f32,
    /// Nodes across and down.
    w: usize,
    h: usize,
    d: Vec<[f32; 2]>,
}

impl Field {
    fn new(w: u32, h: u32) -> Self {
        // Fine cells on small pictures; on large ones the field stays a few megabytes.
        let cell = if w as u64 * h as u64 <= 2_000_000 {
            2.0
        } else {
            4.0
        };
        let n = |v: u32| (v as f32 / cell).ceil() as usize + 1;
        Self {
            cell,
            w: n(w),
            h: n(h),
            d: vec![[0.0; 2]; n(w) * n(h)],
        }
    }

    /// The shift at a pixel place (between the nodes — in proportion).
    fn at(&self, p: [f32; 2]) -> [f32; 2] {
        let u = (p[0] / self.cell).clamp(0.0, (self.w - 1) as f32);
        let v = (p[1] / self.cell).clamp(0.0, (self.h - 1) as f32);
        let (i, j) = (u as usize, v as usize);
        let (i1, j1) = ((i + 1).min(self.w - 1), (j + 1).min(self.h - 1));
        let (fu, fv) = (u - i as f32, v - j as f32);
        let g = |i: usize, j: usize| self.d[j * self.w + i];
        let (a, b, c, d) = (g(i, j), g(i1, j), g(i, j1), g(i1, j1));
        [0, 1].map(|k| {
            (a[k] * (1.0 - fu) + b[k] * fu) * (1.0 - fv) + (c[k] * (1.0 - fu) + d[k] * fu) * fv
        })
    }

    /// The nodes under a circle: columns `x0..x1`, rows `y0..y1`.
    fn nodes(&self, c: [f32; 2], r: f32) -> Option<[usize; 4]> {
        let lo = |v: f32| ((v - r) / self.cell).floor().max(0.0) as usize;
        let hi = |v: f32, m: usize| (((v + r) / self.cell).ceil().max(0.0) as usize + 1).min(m);
        let b = [lo(c[0]), lo(c[1]), hi(c[0], self.w), hi(c[1], self.h)];
        (b[0] < b[2] && b[1] < b[3]).then_some(b)
    }

    /// Move what is under the circle: `from(q, f)` says where the pixel now at `q` comes from,
    /// `f` — how much the brush acts there. Returns the changed pixel box.
    fn warp(
        &mut self,
        c: [f32; 2],
        r: f32,
        weight: &(dyn Fn([f32; 2], f32) -> f32 + Sync),
        from: &(dyn Fn([f32; 2], f32) -> [f32; 2] + Sync),
        size: (u32, u32),
    ) -> Option<[u32; 4]> {
        let k = self.cell;
        let [x0, y0, x1, y1] = self.nodes(c, r)?;
        let new: Vec<Vec<[f32; 2]>> = (y0..y1)
            .into_par_iter()
            .map(|j| {
                (x0..x1)
                    .map(|i| {
                        let q = [i as f32 * k, j as f32 * k];
                        let d = ((q[0] - c[0]).powi(2) + (q[1] - c[1]).powi(2)).sqrt() / r;
                        let f = weight(q, d);
                        if f <= 0.0 {
                            return self.d[j * self.w + i];
                        }
                        let s = from(q, f);
                        let old = self.at(s);
                        [old[0] + s[0] - q[0], old[1] + s[1] - q[1]]
                    })
                    .collect()
            })
            .collect();
        for (j, row) in (y0..y1).zip(new) {
            self.d[j * self.w + x0..j * self.w + x1].copy_from_slice(&row);
        }
        circle_box(c, r + 2.0 * k, size.0, size.1)
    }

    /// Bring the shift back towards none.
    fn restore(&mut self, c: [f32; 2], r: f32, weight: &dyn Fn([f32; 2], f32) -> f32) {
        let k = self.cell;
        let Some([x0, y0, x1, y1]) = self.nodes(c, r) else {
            return;
        };
        for j in y0..y1 {
            for i in x0..x1 {
                let q = [i as f32 * k, j as f32 * k];
                let l = ((q[0] - c[0]).powi(2) + (q[1] - c[1]).powi(2)).sqrt() / r;
                if l < 1.0 {
                    let f = 1.0 - weight(q, l).clamp(0.0, 1.0);
                    let d = &mut self.d[j * self.w + i];
                    *d = [d[0] * f, d[1] * f];
                    if d[0].abs() < 0.02 && d[1].abs() < 0.02 {
                        *d = [0.0; 2];
                    }
                }
            }
        }
    }
}

fn cubic_weights(t: f32) -> [f32; 4] {
    let (t2, t3) = (t * t, t * t * t);
    [
        -0.5 * t + t2 - 0.5 * t3,
        1.0 - 2.5 * t2 + 1.5 * t3,
        0.5 * t + 2.0 * t2 - 1.5 * t3,
        -0.5 * t2 + 0.5 * t3,
    ]
}

/// The picture at a place between pixels (a sharp cubic curve, colours weighed by opacity);
/// beyond the edges — the edge pixels.
fn sample(img: &Image, x: f32, y: f32) -> [u8; 4] {
    let (w, h) = (img.width() as i32, img.height() as i32);
    let (x, y) = (x.clamp(0.0, (w - 1) as f32), y.clamp(0.0, (h - 1) as f32));
    let (ix, iy) = (x.floor() as i32, y.floor() as i32);
    let (wx, wy) = (cubic_weights(x - ix as f32), cubic_weights(y - iy as f32));
    let raw = img.as_raw();
    let mut acc = [0f32; 4];
    for (j, &fy) in wy.iter().enumerate() {
        let yy = (iy + j as i32 - 1).clamp(0, h - 1);
        for (i, &fx) in wx.iter().enumerate() {
            let xx = (ix + i as i32 - 1).clamp(0, w - 1);
            let o = ((yy * w + xx) * 4) as usize;
            let a = raw[o + 3] as f32 * fx * fy;
            acc[0] += raw[o] as f32 * a;
            acc[1] += raw[o + 1] as f32 * a;
            acc[2] += raw[o + 2] as f32 * a;
            acc[3] += a;
        }
    }
    if acc[3] < 0.5 {
        return [0; 4];
    }
    let c = |v: f32| (v / acc[3]).round().clamp(0.0, 255.0) as u8;
    [
        c(acc[0]),
        c(acc[1]),
        c(acc[2]),
        acc[3].round().clamp(0.0, 255.0) as u8,
    ]
}

/// What Liquify has done to a picture so far: strokes go on from here without blurring it
/// again and again, and "Restore" knows the beginning.
#[derive(Clone)]
pub struct Warped {
    on: Pixels,
    base: Shared<Image>,
    /// The [`mark`] of the picture it began with, and of the one it left.
    marks: [u64; 2],
    field: Arc<Field>,
}

/// Whether there is something to reset, and what it was found for: the version of the document
/// and the selected layer.
pub(crate) type WarpSeen = ((u64, Option<LayerId>), bool);

/// Tells pictures apart by their pixels: undo brings back the same pixels, not the same memory.
fn mark(img: &Image) -> u64 {
    const K: u64 = 0x517c_c1b7_2722_0a95;
    let mix = |h: u64, v: u64| (h.rotate_left(5) ^ v).wrapping_mul(K);
    let size = mix(img.width() as u64, img.height() as u64);
    let raw: &[u8] = img.as_raw();
    raw.par_chunks(1 << 16)
        .enumerate()
        .map(|(i, part)| {
            let (words, rest) = part.as_chunks::<8>();
            let h = words
                .iter()
                .fold(mix(size, i as u64), |h, &w| mix(h, u64::from_le_bytes(w)));
            let h = rest.iter().fold(h, |h, &b| mix(h, b as u64));
            h ^ (h >> 29)
        })
        .reduce(|| size, u64::wrapping_add)
}

/// Remembered states: undo goes back through them.
const WARPED: usize = 12;

struct Warp {
    base: Shared<Image>,
    /// The [`mark`] of `base`.
    start: u64,
    field: Field,
    clip: Option<Vec<u8>>,
    opts: WarpOpts,
    /// Alt: the other way.
    back: bool,
    last: Option<[f32; 2]>,
}

impl Warp {
    /// Continue to `p` over `dt` seconds.
    fn to(&mut self, img: &mut Shared<Image>, p: [f32; 2], dt: f32) -> bool {
        let (w, h) = img.dimensions();
        let o = self.opts;
        let r = (o.size / 2.0).max(2.0 * self.field.cell);
        let clip = self.clip.take();
        let (hard, base) = (o.hardness * 0.9, o.strength);
        let weight = |q: [f32; 2], d: f32| {
            let f = falloff(d, hard);
            match &clip {
                Some(c) if f > 0.0 => {
                    let x = (q[0] as u32).min(w - 1);
                    let y = (q[1] as u32).min(h - 1);
                    f * c[(y * w + x) as usize] as f32 / 255.0
                }
                _ => f,
            }
        };
        let mut dirty = None;
        match o.mode {
            WarpMode::Push => {
                let mut a = self.last.unwrap_or(p);
                for c in dabs(self.last, p, (r / 8.0).max(1.0)) {
                    let v = [(c[0] - a[0]) * base, (c[1] - a[1]) * base];
                    a = c;
                    if v == [0.0; 2] {
                        continue;
                    }
                    let from = move |q: [f32; 2], f: f32| [q[0] - v[0] * f, q[1] - v[1] * f];
                    dirty = join(dirty, self.field.warp(c, r, &weight, &from, (w, h)));
                }
            }
            WarpMode::Restore => {
                let k = 1.0 - (-dt * 8.0 * base).exp();
                for c in dabs(self.last, p, r / 3.0) {
                    self.field.restore(c, r, &|q, d| weight(q, d) * k);
                    dirty = join(dirty, circle_box(c, r + 2.0 * self.field.cell, w, h));
                }
            }
            mode => {
                let way = if self.back { -1.0 } else { 1.0 };
                let places = dabs(self.last, p, r / 3.0);
                let dt = dt / places.len() as f32;
                for c in places {
                    let from = move |q: [f32; 2], f: f32| {
                        let v = [q[0] - c[0], q[1] - c[1]];
                        let t = match mode {
                            WarpMode::Twirl => {
                                let (s, co) = (-way * f * base * dt * 3.0).sin_cos();
                                [v[0] * co - v[1] * s, v[0] * s + v[1] * co]
                            }
                            _ => {
                                let sign = if mode == WarpMode::Pucker { 1.0 } else { -1.0 };
                                let k = 1.0 + sign * way * f * base * dt * 1.5;
                                [v[0] * k, v[1] * k]
                            }
                        };
                        [c[0] + t[0], c[1] + t[1]]
                    };
                    dirty = join(dirty, self.field.warp(c, r, &weight, &from, (w, h)));
                }
            }
        }
        self.clip = clip;
        self.last = Some(p);
        let Some(b) = dirty else { return false };
        self.draw(img, b);
        true
    }

    /// The changed box again from the picture as it was.
    fn draw(&self, img: &mut Shared<Image>, [x0, y0, x1, y1]: [u32; 4]) {
        let (base, field) = (&self.base, &self.field);
        rows(img, y0, y1).for_each(|(y, row)| {
            for x in x0..x1 {
                let d = field.at([x as f32, y as f32]);
                let v = if d == [0.0; 2] {
                    base.get_pixel(x, y).0
                } else {
                    sample(base, x as f32 + d[0], y as f32 + d[1])
                };
                row[x as usize * 4..x as usize * 4 + 4].copy_from_slice(&v);
            }
        });
    }
}

enum Kind {
    Tone(Tone),
    Warp(Warp),
}

/// A retouching stroke in progress.
pub struct Retouch {
    on: Pixels,
    /// The picture before the stroke.
    before: Shared<Image>,
    origin: [f32; 2],
    kind: Kind,
    label: &'static str,
    changed: bool,
}

impl DocTab {
    /// Whose pixels a retouching stroke would change: the selected picture; the picture the
    /// selected effect is over; otherwise the document's photo.
    pub fn retouch_target(&self) -> Result<Pixels, Refused> {
        let photo = || {
            if self.video.is_some() {
                Err("msg-retouch-video")
            } else if self.doc.source.pixels().all(|p| p[3] == 0) {
                Err("msg-retouch-pixels")
            } else {
                Ok(Pixels::Source)
            }
        };
        let Some(id) = self.selected else {
            return photo();
        };
        if self.in_picture(id)
            && let Some((Some(p), _)) = self.doc.locate(id)
            && matches!(self.doc.find(p).map(|l| &l.kind), Some(LayerKind::Image(_)))
        {
            return Ok(Pixels::Layer(p));
        }
        match self.doc.find(id).map(|l| &l.kind) {
            Some(LayerKind::Image(_)) => Ok(Pixels::Layer(id)),
            Some(LayerKind::Effect(_) | LayerKind::Adjustment(_)) => {
                let below = self.picture_below(id).filter(|&p| {
                    matches!(self.doc.find(p).map(|l| &l.kind), Some(LayerKind::Image(_)))
                });
                below.map_or_else(photo, |p| Ok(Pixels::Layer(p)))
            }
            Some(_) => Err("msg-retouch-pixels"),
            None => photo(),
        }
    }

    fn pixels(&self, on: Pixels) -> Option<(&Shared<Image>, (i32, i32))> {
        match on {
            Pixels::Source => Some((&self.doc.source, (0, 0))),
            Pixels::Layer(id) => match &self.doc.find(id)?.kind {
                LayerKind::Image(im) => Some((&im.image, (im.x, im.y))),
                _ => None,
            },
        }
    }

    fn pixels_mut(&mut self, on: Pixels) -> Option<&mut Shared<Image>> {
        match on {
            Pixels::Source => Some(&mut self.doc.source),
            Pixels::Layer(id) => match &mut self.doc.find_mut(id)?.kind {
                LayerKind::Image(im) => Some(&mut im.image),
                _ => None,
            },
        }
    }

    /// The selection in a picture's own pixels (its top left pixel is at `origin`).
    pub(crate) fn clip_for(&self, origin: (i32, i32), w: u32, h: u32) -> Option<Vec<u8>> {
        let m = self
            .selection
            .as_ref()?
            .mask(self.doc.width, self.doc.height);
        let mut out = vec![0u8; w as usize * h as usize];
        for y in 0..h {
            let dy = y as i64 + origin.1 as i64;
            if dy < 0 || dy >= m.height as i64 {
                continue;
            }
            for x in 0..w {
                let dx = x as i64 + origin.0 as i64;
                if dx >= 0 && dx < m.width as i64 {
                    out[(y * w + x) as usize] = m.get(dx as u32, dy as u32);
                }
            }
        }
        Some(out)
    }

    fn begin_retouch(
        &mut self,
        label: &'static str,
        kind: impl FnOnce(&DocTab, Pixels, &Shared<Image>, Option<Vec<u8>>) -> Kind,
    ) -> Result<(), Refused> {
        self.commit_edit();
        self.end_stroke();
        let on = self.retouch_target()?;
        if let Pixels::Layer(id) = on
            && self.is_locked(id)
        {
            return Err(crate::layer_ops::LOCKED_NOTICE);
        }
        let Some((img, origin)) = self.pixels(on) else {
            return Err("msg-retouch-pixels");
        };
        let img = img.clone();
        let (w, h) = img.dimensions();
        if w == 0 || h == 0 {
            return Err("msg-retouch-pixels");
        }
        let kind = kind(self, on, &img, self.clip_for(origin, w, h));
        self.retouch = Some(Retouch {
            on,
            before: img,
            origin: [origin.0 as f32, origin.1 as f32],
            kind,
            label,
            changed: false,
        });
        Ok(())
    }

    /// Start lightening (`lighter`) or darkening.
    pub fn begin_tone(&mut self, opts: ToneOpts, lighter: bool) -> Result<(), Refused> {
        let label = if lighter { "Dodge" } else { "Burn" };
        self.begin_retouch(label, |_, _, img, clip| {
            Kind::Tone(Tone {
                base: img.clone(),
                cov: vec![0.0; img.width() as usize * img.height() as usize],
                clip,
                opts,
                sign: if lighter { 1.0 } else { -1.0 },
                last: None,
            })
        })
    }

    /// The Liquify state this picture is in (`None` — not touched by it).
    fn warped(&self, on: Pixels, img: &Image) -> Option<&Warped> {
        let mut here = self.warped.iter().rev().filter(|s| s.on == on).peekable();
        here.peek()?;
        let now = mark(img);
        here.find(|s| s.marks[1] == now)
    }

    /// Start a Liquify stroke; `back` — the other way (twirl, pucker ↔ bloat).
    pub fn begin_warp(&mut self, opts: WarpOpts, back: bool) -> Result<(), Refused> {
        self.begin_retouch("Liquify", |t, on, img, clip| {
            let known = t.warped(on, img);
            Kind::Warp(Warp {
                start: known.map_or_else(|| mark(img), |s| s.marks[0]),
                base: known.map_or_else(|| img.clone(), |s| s.base.clone()),
                field: known.map_or_else(
                    || Field::new(img.width(), img.height()),
                    |s| (*s.field).clone(),
                ),
                clip,
                opts,
                back,
                last: None,
            })
        })
    }

    /// Continue the stroke to document point `p`; `dt` — seconds since the last call.
    pub fn retouch_to(&mut self, p: [f32; 2], dt: f32) {
        let Some(mut r) = self.retouch.take() else {
            return;
        };
        let q = [p[0] - r.origin[0], p[1] - r.origin[1]];
        if let Some(img) = self.pixels_mut(r.on) {
            let done = match &mut r.kind {
                Kind::Tone(t) => t.to(img, q),
                Kind::Warp(w) => w.to(img, q, dt),
            };
            if done {
                r.changed = true;
                self.changed();
            }
        }
        self.retouch = Some(r);
    }

    /// Finish the stroke: one history step.
    pub(crate) fn end_retouch(&mut self) {
        let Some(r) = self.retouch.take() else { return };
        if !r.changed {
            return;
        }
        let Some((img, _)) = self.pixels(r.on) else {
            return;
        };
        let step = PixelPatch::diff(r.on.layer(), &r.before, img, r.label);
        if let Kind::Warp(w) = r.kind {
            let marks = [w.start, mark(img)];
            self.warped.push(Warped {
                on: r.on,
                base: w.base,
                marks,
                field: Arc::new(w.field),
            });
            if self.warped.len() > WARPED {
                self.warped.remove(0);
            }
        }
        if r.on == Pixels::Source {
            self.source_gen += 1;
            self.generation += 1;
        }
        if let Some(step) = step {
            self.history.record(Box::new(step));
        }
    }

    /// Whether Liquify has changed the picture it would work on.
    pub fn can_reset_warp(&self) -> bool {
        if self.warped.is_empty() {
            return false;
        }
        // It reads all the pixels and is asked every frame: once for a state of the document.
        let key = (self.generation, self.selected);
        if let Some((k, can)) = self.warp_seen.get()
            && (k == key || self.retouch.is_some())
        {
            return can;
        }
        let can = self
            .retouch_target()
            .ok()
            .and_then(|on| self.warped(on, self.pixels(on)?.0))
            .is_some_and(|s| s.marks[0] != s.marks[1]);
        self.warp_seen.set(Some((key, can)));
        can
    }

    /// The picture as it was before Liquify (one history step).
    pub fn reset_warp(&mut self) -> bool {
        self.commit_edit();
        let Ok(on) = self.retouch_target() else {
            return false;
        };
        let Some(base) = self
            .pixels(on)
            .and_then(|(img, _)| self.warped(on, img))
            .map(|s| s.base.clone())
        else {
            return false;
        };
        if on.layer().is_some_and(|id| self.check_locked(id)) {
            return false;
        }
        let Some((img, _)) = self.pixels(on) else {
            return false;
        };
        let Some(step) = PixelPatch::diff(on.layer(), &base, img, "Reset liquify") else {
            return false;
        };
        let src = self.doc.source.clone();
        let ok = self.push(Box::new(step));
        self.source_swapped(&src);
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::selection::{Selection, Shape};
    use gc_core::Document;

    fn photo() -> Image {
        Image::from_fn(120, 80, |x, y| {
            let v = if (x / 8 + y / 8) % 2 == 0 { 90 } else { 150 };
            image::Rgba([v, v / 2, 200 - v, 255])
        })
    }

    fn tab() -> DocTab {
        DocTab::new(Document::new(photo()), "t")
    }

    fn sum(img: &Image, r: [u32; 4]) -> u64 {
        let mut s = 0;
        for y in r[1]..r[3] {
            for x in r[0]..r[2] {
                s += img.get_pixel(x, y).0[..3]
                    .iter()
                    .map(|&v| v as u64)
                    .sum::<u64>();
            }
        }
        s
    }

    #[test]
    fn dodge_lightens_and_burn_darkens_the_photo_in_one_step() {
        let mut t = tab();
        let o = ToneOpts {
            size: 30.0,
            hardness: 1.0,
            ..Default::default()
        };
        let before = t.doc.source.clone();
        t.begin_tone(o, true).unwrap();
        t.retouch_to([30.0, 40.0], 0.0);
        t.retouch_to([60.0, 40.0], 0.0);
        let once = sum(&t.doc.source, [28, 38, 62, 42]);
        // Back over the same place: nothing piles up within a stroke.
        t.retouch_to([30.0, 40.0], 0.0);
        assert_eq!(sum(&t.doc.source, [28, 38, 62, 42]), once);
        t.end_stroke();
        let area = [28, 38, 62, 42];
        assert!(once > sum(&before, area));
        assert_eq!(t.doc.source.get_pixel(110, 10), before.get_pixel(110, 10));
        assert_eq!(t.history.labels(), ["Dodge"]);
        assert!(t.doc.layers.is_empty(), "the photo itself is painted");
        t.undo();
        assert_eq!(*t.doc.source, *before);
        t.begin_tone(o, false).unwrap();
        t.retouch_to([40.0, 40.0], 0.0);
        t.end_stroke();
        assert!(sum(&t.doc.source, [38, 38, 42, 42]) < sum(&before, [38, 38, 42, 42]));
    }

    #[test]
    fn tones_pick_shadows_or_highlights_and_protection_keeps_the_hue() {
        let change = |v: f32, t: Tones, e: f32| (t.apply(v, e) - v).abs();
        assert!(change(0.1, Tones::Shadows, 0.6) > change(0.9, Tones::Shadows, 0.6));
        assert!(change(0.9, Tones::Highlights, -0.6) > change(0.1, Tones::Highlights, -0.6));
        for t in Tones::ALL {
            for v in [0.0, 0.2, 0.5, 0.8, 1.0] {
                assert!(t.apply(v, 0.7) >= v - 1e-6 && t.apply(v, -0.7) <= v + 1e-6);
                assert_eq!(t.apply(v, 0.0), v);
            }
        }
        // A saturated red gets lighter and stays a red.
        let [r, g, b, a] = toned([230, 40, 40, 77], Tones::Midtones, 0.9, true);
        assert!(
            r > 230 && g > 40 && g.abs_diff(b) <= 1 && r > g + 40,
            "{r} {g} {b}"
        );
        assert_eq!(a, 77);
        // Black does not turn into anything but grey.
        let [r, g, b, _] = toned([0, 0, 0, 255], Tones::Shadows, 0.9, true);
        assert!(r > 0 && r == g && g == b);
    }

    #[test]
    fn retouching_goes_to_the_picture_under_the_effect_and_stays_in_the_selection() {
        let mut t = tab();
        let id = t.place_image(photo(), "pic");
        let fx = t.add_effect("atkinson");
        assert_eq!(t.selected, Some(fx));
        assert_eq!(t.retouch_target(), Ok(Pixels::Layer(id)));
        t.selection = Some(Selection::new(
            Shape::Rect {
                a: [0.0, 0.0],
                b: [60.0, 80.0],
            },
            0.0,
        ));
        t.begin_tone(
            ToneOpts {
                size: 40.0,
                hardness: 1.0,
                ..Default::default()
            },
            true,
        )
        .unwrap();
        t.retouch_to([60.0, 40.0], 0.0);
        t.end_stroke();
        let LayerKind::Image(im) = &t.doc.find(id).unwrap().kind else {
            panic!()
        };
        let p = photo();
        assert_ne!(im.image.get_pixel(55, 40), p.get_pixel(55, 40));
        assert_eq!(im.image.get_pixel(65, 40), p.get_pixel(65, 40));
        assert_eq!(*t.doc.source, p, "the photo is left alone");
        // Text has no pixels to retouch; a locked picture refuses.
        t.add_text("T", "abc", [10.0, 10.0]);
        assert_eq!(t.retouch_target(), Err("msg-retouch-pixels"));
        t.selected = Some(id);
        t.toggle_lock();
        assert!(t.begin_warp(WarpOpts::default(), false).is_err());
    }

    /// A white dot on black.
    fn dot(at: (u32, u32)) -> DocTab {
        let img = Image::from_fn(120, 80, |x, y| {
            let on = x.abs_diff(at.0) <= 2 && y.abs_diff(at.1) <= 2;
            image::Rgba(if on { [255; 4] } else { [0, 0, 0, 255] })
        });
        DocTab::new(Document::new(img), "t")
    }

    /// The centre of the light.
    fn light(img: &Image) -> ([f32; 2], f32) {
        let (mut s, mut c) = (0.0, [0.0; 2]);
        for (x, y, p) in img.enumerate_pixels() {
            let v = p[0] as f32;
            s += v;
            c = [c[0] + v * x as f32, c[1] + v * y as f32];
        }
        ([c[0] / s, c[1] / s], s / 255.0)
    }

    fn warp(mode: WarpMode) -> WarpOpts {
        WarpOpts {
            mode,
            size: 60.0,
            hardness: 0.5,
            strength: 1.0,
        }
    }

    #[test]
    fn push_moves_the_pixels_along_the_brush() {
        let mut t = dot((40, 40));
        let before = t.doc.source.clone();
        t.begin_warp(warp(WarpMode::Push), false).unwrap();
        t.retouch_to([40.0, 40.0], 0.0);
        t.retouch_to([60.0, 40.0], 0.0);
        t.end_stroke();
        let (c, _) = light(&t.doc.source);
        assert!(
            (c[0] - 60.0).abs() < 4.0 && (c[1] - 40.0).abs() < 0.5,
            "{c:?}"
        );
        // Far from the brush not a pixel differs.
        assert_eq!(t.doc.source.get_pixel(115, 75), before.get_pixel(115, 75));
        // The second stroke goes on from the first; reset brings the very same pixels back.
        assert!(t.can_reset_warp());
        t.begin_warp(warp(WarpMode::Push), false).unwrap();
        t.retouch_to([60.0, 40.0], 0.0);
        t.retouch_to([60.0, 55.0], 0.0);
        t.end_stroke();
        let (c, _) = light(&t.doc.source);
        assert!((c[1] - 54.0).abs() < 4.0, "{c:?}");
        assert!(t.reset_warp());
        assert_eq!(*t.doc.source, *before);
        assert!(!t.can_reset_warp());
        assert_eq!(t.history.labels(), ["Liquify", "Liquify", "Reset liquify"]);
        // Undo to the first stroke: it is still known where the picture comes from.
        t.undo();
        t.undo();
        assert!(t.can_reset_warp());
        t.undo();
        assert_eq!(*t.doc.source, *before);
        assert!(!t.can_reset_warp());
    }

    #[test]
    fn bloat_pucker_twirl_and_restore() {
        let hold = |t: &mut DocTab, m: WarpMode, back: bool, at: [f32; 2], n: usize| {
            t.begin_warp(warp(m), back).unwrap();
            for _ in 0..n {
                t.retouch_to(at, 0.05);
            }
            t.end_stroke();
        };
        let area = |t: &DocTab| light(&t.doc.source).1;
        let was = area(&dot((60, 40)));
        let mut t = dot((60, 40));
        hold(&mut t, WarpMode::Bloat, false, [60.0, 40.0], 10);
        assert!(area(&t) > was * 1.5, "{} > {was}", area(&t));
        let mut t = dot((60, 40));
        hold(&mut t, WarpMode::Pucker, false, [60.0, 40.0], 10);
        assert!(area(&t) < was * 0.7, "{} < {was}", area(&t));
        // Alt turns one into the other.
        let mut t = dot((60, 40));
        hold(&mut t, WarpMode::Pucker, true, [60.0, 40.0], 10);
        assert!(area(&t) > was * 1.5);
        // A dot to the right of the centre goes down: clockwise.
        let mut t = dot((70, 40));
        hold(&mut t, WarpMode::Twirl, false, [60.0, 40.0], 8);
        let (c, _) = light(&t.doc.source);
        assert!(c[1] > 43.0 && c[0] < 70.0, "{c:?}");
        // Restore brings it back.
        hold(&mut t, WarpMode::Restore, false, [60.0, 40.0], 60);
        let (c, _) = light(&t.doc.source);
        assert!(
            (c[0] - 70.0).abs() < 0.6 && (c[1] - 40.0).abs() < 0.6,
            "{c:?}"
        );
    }

    #[test]
    fn sampling_on_whole_pixels_is_exact() {
        let p = photo();
        for (x, y) in [(0, 0), (17, 33), (119, 79)] {
            assert_eq!(sample(&p, x as f32, y as f32), p.get_pixel(x, y).0);
        }
    }
}
