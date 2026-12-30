//! Painting with the current colour: the brush (round, from soft to hard) and the pencil
//! (square, hard pixels). On a picture made of "pixels" of several pixels (a dithering or
//! mosaic effect with a pixel size above 1) the pencil can follow that grid: its size is then
//! in those big pixels and every one it touches is filled whole.
//!
//! A stroke paints the selected picture layer; on anything else it paints a new transparent
//! layer above it (made by the stroke, one history step with it). Within one stroke the
//! paint does not pile up where the dabs overlap (as in photo editors): each pixel takes the
//! strongest coverage it got, over what it was before the stroke.
use crate::mask_paint::falloff;
use crate::state::DocTab;
use gc_core::history::{AddLayer, Batch, stroke_step};
use gc_core::{Document, Image, ImageLayer, Layer, LayerId, LayerKind, Mask};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tip {
    /// The brush: a disc with a soft or hard edge.
    Round,
    /// The pencil: a square of whole pixels (or whole grid cells).
    Square,
}

/// The settings of the brush or the pencil.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaintOpts {
    /// The width: document pixels (the pencil on a grid — cells).
    pub size: f32,
    /// 0 — a soft edge, 1 — hard (the brush only).
    pub hardness: f32,
    /// How far dabs land off the line, as a share of the size (0 — on it, 2 — up to twice
    /// the size away).
    pub scatter: f32,
    /// 0–1.
    pub opacity: f32,
}

impl PaintOpts {
    pub const BRUSH: Self = Self {
        size: 24.0,
        hardness: 0.7,
        scatter: 0.0,
        opacity: 1.0,
    };
    pub const PENCIL: Self = Self {
        size: 1.0,
        hardness: 1.0,
        scatter: 0.0,
        opacity: 1.0,
    };
}

/// A grid of big "pixels": the cell size and where one of its corners is (document pixels).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grid {
    pub cell: (u32, u32),
    pub origin: (i64, i64),
}

impl Grid {
    /// Single pixels.
    pub const PIXELS: Grid = Grid::corner(1, 1);

    /// Cells of `w`×`h` from the top left corner of the canvas.
    pub const fn corner(w: u32, h: u32) -> Self {
        Self {
            cell: (w, h),
            origin: (0, 0),
        }
    }
}

/// The grid an effect layer draws its result on, if it draws in cells: from the canvas
/// corner, moved with the result. `Some(None)` — it draws in cells but off any whole-pixel
/// grid (its result is scaled).
fn effect_grid(l: &Layer, w: u32, h: u32) -> Option<Option<Grid>> {
    let LayerKind::Effect(e) = &l.kind else {
        return None;
    };
    let cell = gc_algos::render::effect_cell(e, 1.0)?;
    if e.place.scale != 1.0 {
        return Some(None);
    }
    // As `place_result` moves it: document x shows the result's floor(x + ½ − shift).
    let shift = |v: f32, size: u32| (v * size as f32 - 0.5).ceil() as i64;
    Some(Some(Grid {
        cell,
        origin: (shift(e.place.x, w), shift(e.place.y, h)),
    }))
}

/// The layers the pencil can take its grid from: effects and pictures.
fn gives_grid(l: &Layer) -> bool {
    matches!(l.kind, LayerKind::Effect(_) | LayerKind::Image(_))
}

/// The way to the layer `id`: at each level from the top one, the list and the place in it
/// (of the group it is in, the last one — of the layer itself).
fn path_to(ls: &[Layer], id: LayerId) -> Option<Vec<(&[Layer], usize)>> {
    ls.iter().enumerate().find_map(|(i, l)| {
        if l.id == id {
            return Some(vec![(ls, i)]);
        }
        let mut inner = path_to(l.children().map_or(&[][..], |c| &c[..]), id)?;
        inner.insert(0, (ls, i));
        Some(inner)
    })
}

/// The effects drawn over the layer at `ls[i]` (and so over it), the last drawn first: those
/// above it in its list — not the ones clipped to another layer — and, a level up, above the
/// group it is in.
fn effects_over<'a>(path: &[(&'a [Layer], usize)]) -> Vec<&'a Layer> {
    let mut out = Vec::new();
    for &(ls, i) in path {
        for j in (i + 1..ls.len()).rev() {
            let e = &ls[j];
            if !matches!(e.kind, LayerKind::Effect(_)) {
                continue;
            }
            // A clipped layer acts on the nearest one below it that is not clipped.
            let base = (0..j).rev().find(|&k| !ls[k].clip);
            if !e.clip || base == Some(i) {
                out.push(e);
            }
        }
    }
    out
}

/// The grid of big "pixels" of the layer `from` (`None` — the document's own picture), for
/// the pencil: that of an effect drawing in cells; for a picture — that of the last effect
/// drawn over it (above it in the layers, clipped or attached to it), else as its own pixels
/// show it (`pixels`, given the picture: its grid from its top left corner). `None` — single
/// pixels.
pub fn source_grid(
    doc: &Document,
    from: Option<LayerId>,
    pixels: &mut dyn FnMut(&Image) -> Option<Grid>,
) -> Option<Grid> {
    let Some(id) = from else {
        return pixels(&doc.source);
    };
    let path = path_to(&doc.layers, id)?;
    let &(ls, i) = path.last()?;
    let l = &ls[i];
    let (w, h) = (doc.width, doc.height);
    let LayerKind::Image(im) = &l.kind else {
        return effect_grid(l, w, h).flatten();
    };
    // The last drawn first: those over it in the layers, then those attached to it.
    let over = effects_over(&path);
    if let Some(g) = over
        .into_iter()
        .chain(l.filters.iter().rev())
        .filter(|f| f.visible)
        .find_map(|f| effect_grid(f, w, h))
    {
        return g;
    }
    if im.frame.is_some() {
        return None;
    }
    pixels(&im.image).map(|g| Grid {
        cell: g.cell,
        origin: (g.origin.0 + im.x as i64, g.origin.1 + im.y as i64),
    })
}

/// What one direction of a patch of picture shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Axis {
    /// Blocks `w` pixels wide; a block starts at `phase`.
    Blocks(u32, i64),
    /// Colour changes from pixel to pixel: no blocks.
    Plain,
    /// Too little changes to tell (a flat or smooth area).
    Unknown,
}

/// Neighbours this different (in some channel) are different colours; less is noise (JPEG)
/// or a smooth photo.
const STEP: u8 = 24;

fn differ(a: &image::Rgba<u8>, b: &image::Rgba<u8>) -> bool {
    (0..4).any(|i| a[i].abs_diff(b[i]) > STEP)
}

/// From `changes[k]` — in how many of `lines` lines the colour changes between pixel
/// `start + k − 1` and `start + k` — the block width and where blocks start.
fn axis(changes: &[u32], start: i64, lines: u32) -> Axis {
    let total: u32 = changes.iter().sum();
    let edge = (lines / 20).max(1);
    let edges = changes.iter().filter(|&&c| c >= edge).count();
    if total < lines {
        return Axis::Unknown;
    }
    let n = changes.len();
    // The narrowest block that explains the changes: nearly all of them on its edges, and
    // nearly every one of its edges in the patch with some change (a block twice as wide
    // explains them too, but half its edges would be inside blocks, with none; two blocks
    // side by side the same colour all along the patch happen, so not quite every one).
    for w in 2..=64usize {
        if n < 2 * w {
            continue;
        }
        let mut by = vec![0u32; w];
        for (k, &c) in changes.iter().enumerate().skip(1) {
            by[(start as usize + k) % w] += c;
        }
        let (phase, &on) = by.iter().enumerate().max_by_key(|e| e.1).expect("w ≥ 2");
        // Off the grid: all changes but those on the two strongest lines that are edges of
        // the picture (where another one, or the background, begins), not those of a finer
        // grid (half, a third… as wide) — that one is what the patch shows then.
        let finer = |x: usize| (2..w).any(|d| w % d == 0 && x % d == phase % d);
        let mut edges: Vec<u32> = (1..n)
            .map(|k| (start as usize + k, changes[k]))
            .filter(|&(x, _)| x % w != phase && !finer(x))
            .map(|(_, c)| c)
            .collect();
        edges.sort_unstable_by(|a, b| b.cmp(a));
        let off = total - on - edges.iter().take(2).sum::<u32>();
        let slots: Vec<usize> = (1..n)
            .filter(|k| (start as usize + k) % w == phase)
            .collect();
        let hit = slots.iter().filter(|&&k| changes[k] > 0).count();
        // In a small patch one edge with none is already 1/6: let one go when there are
        // four or more (a block twice as wide still leaves half of them empty).
        let hit_enough =
            hit as f32 >= slots.len() as f32 * 0.85 || (slots.len() >= 4 && hit + 1 >= slots.len());
        if off as f32 <= total as f32 * 0.08 && slots.len() >= 2 && hit_enough {
            return Axis::Blocks(w as u32, phase as i64);
        }
    }
    if edges as f32 >= n as f32 * 0.7 {
        Axis::Plain
    } else {
        Axis::Unknown
    }
}

/// What the patch of `img` within `r` pixels of `c` shows in each direction.
fn look(img: &Image, c: (i64, i64), r: i64) -> (Axis, Axis) {
    let (w, h) = (img.width() as i64, img.height() as i64);
    let (x0, x1) = ((c.0 - r).max(0), (c.0 + r).min(w));
    let (y0, y1) = ((c.1 - r).max(0), (c.1 + r).min(h));
    if x1 - x0 < 4 || y1 - y0 < 4 {
        return (Axis::Unknown, Axis::Unknown);
    }
    let px = |x: i64, y: i64| img.get_pixel(x as u32, y as u32);
    let cols: Vec<u32> = (x0..x1)
        .map(|x| {
            if x == x0 {
                return 0;
            }
            (y0..y1).filter(|&y| differ(px(x - 1, y), px(x, y))).count() as u32
        })
        .collect();
    let rows: Vec<u32> = (y0..y1)
        .map(|y| {
            if y == y0 {
                return 0;
            }
            (x0..x1).filter(|&x| differ(px(x, y - 1), px(x, y))).count() as u32
        })
        .collect();
    (
        axis(&cols, x0, (y1 - y0) as u32),
        axis(&rows, y0, (x1 - x0) as u32),
    )
}

/// The grid of big pixels seen in `img` around `p` (an already dithered picture, whatever
/// made it), looked for close to `p` first — another picture next to it can have another
/// grid — and further out where it is flat.
#[cfg(test)]
pub fn detect(img: &Image, p: [f32; 2]) -> Option<Grid> {
    seen(img, p).ok().flatten()
}

/// `Ok(Some)` — blocks seen, `Ok(None)` — clearly single pixels, `Err` — cannot tell.
fn seen(img: &Image, p: [f32; 2]) -> Result<Option<Grid>, ()> {
    let c = (p[0].floor() as i64, p[1].floor() as i64);
    for r in [16, 32, 64, 128] {
        match look(img, c, r) {
            (Axis::Blocks(w, x), Axis::Blocks(h, y)) => {
                // Big pixels are square: where whole rows (columns) of blocks repeat in the
                // patch, one direction looks twice (three times…) as coarse as it is.
                // Cells that are not (symbols) keep their two sizes.
                let side = w.min(h);
                let cell = if w.max(h) % side == 0 {
                    (side, side)
                } else {
                    (w, h)
                };
                return Ok(Some(Grid {
                    cell,
                    origin: (x, y),
                }));
            }
            (Axis::Plain, _) | (_, Axis::Plain) => return Ok(None),
            _ => {}
        }
    }
    Err(())
}

/// The grid of big "pixels" a picture shows, from its top left corner, looked for in its
/// middle and then its quarters (a flat part tells nothing). `None` — single pixels.
pub fn picture_grid(img: &Image) -> Option<Grid> {
    let (w, h) = (img.width() as f32, img.height() as f32);
    [
        (0.5, 0.5),
        (0.25, 0.25),
        (0.75, 0.25),
        (0.25, 0.75),
        (0.75, 0.75),
    ]
    .into_iter()
    .find_map(|(fx, fy)| seen(img, [w * fx, h * fy]).ok())
    .flatten()
}

impl DocTab {
    /// Takes the selected layer as the one the pencil follows, if it is an effect or a
    /// picture (not a layer the brush or pencil made); nothing selected — the document's own
    /// picture.
    pub fn note_pencil_source(&mut self) {
        match self.selected {
            None => self.pencil_from = None,
            Some(id) if self.paint_made.contains(&id) || self.pencil_from == Some(id) => {}
            Some(id) => {
                if self.doc.find(id).is_some_and(gives_grid) {
                    self.pencil_from = Some(id);
                }
            }
        }
    }
}

/// The grid seen in a picture, by the picture's address and size.
pub(crate) type SeenGrid = ((usize, (u32, u32)), Option<Grid>);

impl crate::Shell {
    /// The big pixels the pencil follows in the active document — those of the last picture
    /// or effect selected — and that layer's name (empty — the document's own picture).
    /// `None` — single pixels.
    pub fn pencil_grid_now(&mut self) -> Option<(Grid, String)> {
        let mut cache = self.pencil_cache.take();
        let t = self.tab()?;
        // What a picture shows is looked for once per picture (its pixels change — another).
        let mut pixels = |img: &Image| {
            let key = (img as *const Image as usize, img.dimensions());
            match cache {
                Some((k, g)) if k == key => g,
                _ => {
                    let g = picture_grid(img);
                    cache = Some((key, g));
                    g
                }
            }
        };
        let grid = source_grid(&t.doc, t.pencil_from, &mut pixels);
        let name = t
            .pencil_from
            .and_then(|id| t.doc.find(id))
            .map_or_else(String::new, |l| l.name.clone());
        self.pencil_cache = cache;
        grid.map(|g| (g, name))
    }
}

/// The square the pencil covers around `c`: `n` pixels — or `n` cells of the grid — wide,
/// on whole pixels (cells). Document pixels: x0, y0, x1, y1 (the end excluded).
pub fn square_at(c: [f32; 2], n: f32, g: Grid) -> [i64; 4] {
    let n = n.round().max(1.0);
    let (cw, ch) = (g.cell.0.max(1) as f32, g.cell.1.max(1) as f32);
    let (ox, oy) = (g.origin.0 as f32, g.origin.1 as f32);
    let i0 = ((c[0] - ox) / cw - n / 2.0).round();
    let j0 = ((c[1] - oy) / ch - n / 2.0).round();
    [
        (ox + i0 * cw) as i64,
        (oy + j0 * ch) as i64,
        (ox + (i0 + n) * cw) as i64,
        (oy + (j0 + n) * ch) as i64,
    ]
}

/// `color` with opacity `a` over the straight-alpha pixel `b`.
fn over(b: [u8; 4], color: [u8; 3], a: f32) -> [u8; 4] {
    let ba = b[3] as f32 / 255.0;
    let oa = a + ba * (1.0 - a);
    if oa <= 0.0 {
        return [0; 4];
    }
    let ch = |i: usize| {
        let v = (color[i] as f32 * a + b[i] as f32 * ba * (1.0 - a)) / oa;
        v.round().clamp(0.0, 255.0) as u8
    };
    [ch(0), ch(1), ch(2), (oa * 255.0).round() as u8]
}

/// One stroke on one picture.
/// The stroke as painted so far, in its colour, for the canvas to show over the last
/// finished picture at once — the effects above the layer, its opacity and blending come with
/// the render that has the stroke in it (then this goes). Squares of [`OVERLAY_TILE`]
/// document pixels; those changed since they were last shown — in `dirty`.
#[derive(Default)]
pub struct PaintOverlay {
    pub tiles: std::collections::HashMap<(i64, i64), Image>,
    pub dirty: std::collections::HashSet<(i64, i64)>,
    /// The document generation with the whole stroke in it (set when the stroke ends).
    pub until: u64,
    /// How much of the paint the picture under it already has (0–255), by the same squares.
    shown: std::collections::HashMap<(i64, i64), Vec<u8>>,
}

pub const OVERLAY_TILE: u32 = 256;

impl PaintOverlay {
    /// Paint `color` with opacity `a` (0–1) at document pixel (x, y).
    fn put(&mut self, x: i64, y: i64, color: [u8; 3], a: f32) {
        let t = OVERLAY_TILE as i64;
        let key = (x.div_euclid(t), y.div_euclid(t));
        let tile = self
            .tiles
            .entry(key)
            .or_insert_with(|| Image::new(OVERLAY_TILE, OVERLAY_TILE));
        let (u, v) = (x.rem_euclid(t) as u32, y.rem_euclid(t) as u32);
        let had = self
            .shown
            .get(&key)
            .map_or(0.0, |s| s[(v * OVERLAY_TILE + u) as usize] as f32 / 255.0);
        // Over the paint that is there: as much as is missing.
        let a = if had < 1.0 {
            (a - had) / (1.0 - had)
        } else {
            0.0
        };
        let a = (a.clamp(0.0, 1.0) * 255.0).round() as u8;
        tile.put_pixel(u, v, image::Rgba([color[0], color[1], color[2], a]));
        self.dirty.insert(key);
    }

    /// The picture under it has everything painted so far (a pause in the stroke): only what
    /// is painted next goes over it, or soft paint would be there twice.
    pub fn taken(&mut self) {
        let n = (OVERLAY_TILE * OVERLAY_TILE) as usize;
        for (key, tile) in self.tiles.drain() {
            let had = self.shown.entry(key).or_insert_with(|| vec![0; n]);
            for (h, p) in had.iter_mut().zip(tile.pixels()) {
                let (a, b) = (*h as u32, p[3] as u32);
                *h = (a + b - (a * b + 127) / 255) as u8;
            }
        }
        self.dirty.clear();
    }
}

pub struct Dabs {
    tip: Tip,
    opts: PaintOpts,
    color: [u8; 3],
    /// The grid (1×1 cells — single pixels).
    grid: Grid,
    /// Where the picture's top left pixel is in the document.
    origin: (i32, i32),
    before: Image,
    cov: Vec<f32>,
    /// The selection in the picture's own pixels, 0–255.
    clip: Option<Vec<u8>>,
    last: Option<[f32; 2]>,
    rng: u64,
    /// Whether any pixel was painted.
    pub touched: bool,
    /// What was painted, for the canvas (see [`PaintOverlay`]).
    pub overlay: PaintOverlay,
}

impl Dabs {
    pub fn new(
        img: &Image,
        origin: (i32, i32),
        tip: Tip,
        opts: PaintOpts,
        color: [u8; 3],
        grid: Option<Grid>,
        seed: u64,
    ) -> Self {
        Self {
            tip,
            opts,
            color,
            grid: grid.unwrap_or(Grid::PIXELS),
            origin,
            before: img.clone(),
            cov: vec![0.0; (img.width() as usize) * (img.height() as usize)],
            clip: None,
            last: None,
            rng: seed | 1,
            touched: false,
            overlay: PaintOverlay::default(),
        }
    }

    /// Limit the stroke to `clip` (the picture's size, 0–255).
    pub fn with_clip(mut self, clip: Option<Mask>) -> Self {
        self.clip = clip
            .filter(|c| c.data.len() == self.cov.len())
            .map(|c| (*c.data).clone());
        self
    }

    /// The width of a dab in document pixels.
    fn width(&self) -> f32 {
        match self.tip {
            Tip::Round => self.opts.size.max(1.0),
            Tip::Square => {
                let (cw, ch) = self.grid.cell;
                self.opts.size.round().max(1.0) * cw.min(ch) as f32
            }
        }
    }

    fn random(&mut self) -> f32 {
        // xorshift64*: the same stroke scatters the same way (a seed per stroke).
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        (self.rng.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 40) as f32 / (1u64 << 24) as f32
    }

    /// Paint `f` (0–1) at the picture's pixel (x, y).
    fn put(&mut self, img: &mut Image, x: i64, y: i64, mut f: f32) {
        let (w, h) = img.dimensions();
        if x < 0 || y < 0 || x >= w as i64 || y >= h as i64 {
            return;
        }
        let i = (y as usize) * (w as usize) + x as usize;
        if let Some(c) = &self.clip {
            f *= c[i] as f32 / 255.0;
        }
        if f <= self.cov[i] {
            return;
        }
        self.cov[i] = f;
        let b = self.before.get_pixel(x as u32, y as u32).0;
        let a = f * self.opts.opacity;
        img.put_pixel(x as u32, y as u32, image::Rgba(over(b, self.color, a)));
        let (ox, oy) = (self.origin.0 as i64, self.origin.1 as i64);
        self.overlay.put(x + ox, y + oy, self.color, a);
        self.touched = true;
    }

    /// One dab centred at document point `c`.
    fn dab(&mut self, img: &mut Image, c: [f32; 2]) {
        let (ox, oy) = (self.origin.0 as i64, self.origin.1 as i64);
        match self.tip {
            Tip::Round => {
                let r = (self.opts.size / 2.0).max(0.5);
                let hard = self.opts.hardness.clamp(0.0, 1.0);
                let (x0, x1) = ((c[0] - r).floor() as i64, (c[0] + r).ceil() as i64);
                let (y0, y1) = ((c[1] - r).floor() as i64, (c[1] + r).ceil() as i64);
                for y in y0..=y1 {
                    for x in x0..=x1 {
                        let (dx, dy) = (x as f32 + 0.5 - c[0], y as f32 + 0.5 - c[1]);
                        let f = falloff((dx * dx + dy * dy).sqrt() / r, hard);
                        if f > 0.0 {
                            self.put(img, x - ox, y - oy, f);
                        }
                    }
                }
            }
            Tip::Square => {
                let [x0, y0, x1, y1] = square_at(c, self.opts.size, self.grid);
                // Only the part on the picture.
                let (w, h) = (img.width() as i64, img.height() as i64);
                for y in y0.max(oy)..y1.min(oy + h) {
                    for x in x0.max(ox)..x1.min(ox + w) {
                        self.put(img, x - ox, y - oy, 1.0);
                    }
                }
            }
        }
    }

    /// A dab at `c`, moved off it at random when scattering.
    fn scattered(&mut self, img: &mut Image, c: [f32; 2]) {
        let s = self.opts.scatter.max(0.0) * self.width();
        let c = if s > 0.0 {
            let (a, d) = (
                self.random() * std::f32::consts::TAU,
                self.random().sqrt() * s,
            );
            [c[0] + a.cos() * d, c[1] + a.sin() * d]
        } else {
            c
        };
        self.dab(img, c);
    }

    /// Continue the stroke to document point `p`.
    pub fn to(&mut self, img: &mut Image, p: [f32; 2]) {
        let Some(a) = self.last else {
            self.scattered(img, p);
            self.last = Some(p);
            return;
        };
        let w = self.width();
        // Close enough for a smooth line (no gaps between squares); scattered dabs are
        // sparser, or they would only blur into a band.
        let step = match (self.opts.scatter > 0.0, self.tip) {
            (true, _) => (w * 0.5).max(1.0),
            (false, Tip::Round) => (w * 0.12).max(0.5),
            (false, Tip::Square) => (self.grid.cell.0.min(self.grid.cell.1) as f32 * 0.5).max(0.5),
        };
        let d = ((p[0] - a[0]).powi(2) + (p[1] - a[1]).powi(2)).sqrt();
        if d < step {
            return;
        }
        let n = (d / step).floor() as usize;
        for i in 1..=n {
            let t = i as f32 * step / d;
            self.scattered(img, [a[0] + (p[0] - a[0]) * t, a[1] + (p[1] - a[1]) * t]);
        }
        let t = n as f32 * step / d;
        self.last = Some([a[0] + (p[0] - a[0]) * t, a[1] + (p[1] - a[1]) * t]);
    }
}

/// A stroke in progress on a document.
pub struct PaintStroke {
    id: LayerId,
    dabs: Dabs,
    /// The layer before the stroke; `None` — the stroke made it, at (parent, index).
    before: Option<Layer>,
    made_at: (Option<LayerId>, usize),
    /// The layer selected before the stroke made a new one.
    was_selected: Option<LayerId>,
}

impl DocTab {
    /// Start a stroke of the brush (`Tip::Round`) or the pencil. The selected picture layer
    /// is painted; otherwise a new layer named `name` above the selected one. `grid`: the big
    /// pixels the pencil follows (those where the stroke starts, see
    /// [`Shell::pencil_grid_at`](crate::Shell::pencil_grid_at); the whole stroke keeps them).
    /// `false` — nothing can be painted (the picture layer is locked or transformed).
    pub fn begin_paint(
        &mut self,
        tip: Tip,
        opts: PaintOpts,
        color: gc_palette::Rgb,
        grid: Option<Grid>,
        name: &str,
    ) -> bool {
        self.commit_edit();
        self.end_stroke();
        let was_selected = self.selected;
        let cell = grid.filter(|_| tip == Tip::Square);
        let target = self.selected.and_then(|id| match &self.doc.find(id)?.kind {
            // Rounded corners of a turned picture follow its outline: rasterize it first.
            LayerKind::Image(im) => Some((id, im.frame.is_none() || im.round == 0.0)),
            _ => None,
        });
        let (id, before) = match target {
            Some((id, plain)) => {
                if self.check_locked(id) || !plain {
                    return false;
                }
                (id, self.doc.find(id).cloned())
            }
            None => {
                let (w, h) = (self.doc.width, self.doc.height);
                let id = self.doc.alloc_id();
                let layer = Layer::new(
                    id,
                    name,
                    LayerKind::Image(ImageLayer {
                        image: Image::new(w, h).into(),
                        x: 0,
                        y: 0,
                        frame: None,
                        round: 0.0,
                    }),
                );
                let (parent, index) = self.insert_point(false);
                if self.doc.insert(parent, index, layer).is_err() {
                    return false;
                }
                self.selected = Some(id);
                self.paint_made.insert(id);
                (id, None)
            }
        };
        let made_at = self.doc.locate(id).unwrap_or((None, self.doc.layers.len()));
        let Some(LayerKind::Image(im)) = self.doc.find(id).map(|l| &l.kind) else {
            return false;
        };
        let origin = (im.x, im.y);
        let (iw, ih) = im.image.dimensions();
        // The selection, cut to the picture's own pixels.
        let clip = self.selection.as_ref().map(|s| {
            let m = s.mask(self.doc.width, self.doc.height);
            let mut c = Mask::filled(iw, ih, 0);
            for y in 0..ih {
                for x in 0..iw {
                    let (dx, dy) = (x as i64 + origin.0 as i64, y as i64 + origin.1 as i64);
                    if dx >= 0 && dy >= 0 && (dx as u32) < m.width && (dy as u32) < m.height {
                        c.set(x, y, m.get(dx as u32, dy as u32));
                    }
                }
            }
            c
        });
        let seed = (self.generation << 16) ^ id;
        let dabs = Dabs::new(
            &im.image,
            origin,
            tip,
            opts,
            [color.0, color.1, color.2],
            cell,
            seed,
        )
        .with_clip(clip);
        self.paint = Some(PaintStroke {
            id,
            dabs,
            before,
            made_at,
            was_selected,
        });
        self.changed();
        true
    }

    /// Continue the stroke to document point `p`.
    pub fn paint_to(&mut self, p: [f32; 2]) {
        let Some(ps) = &mut self.paint else { return };
        let Some(LayerKind::Image(im)) = self.doc.find_mut(ps.id).map(|l| &mut l.kind) else {
            return;
        };
        ps.dabs.to(&mut im.image, p);
        // Paint may be beyond the outline of a turned picture: its box is the picture's
        // rectangle from now on.
        if ps.dabs.touched {
            im.frame = None;
        }
        self.changed();
    }

    /// The stroke being painted, or the last one until the render with it is shown.
    pub fn paint_overlay_mut(&mut self) -> Option<&mut PaintOverlay> {
        match &mut self.paint {
            Some(ps) => Some(&mut ps.dabs.overlay),
            None => self.paint_overlay.as_mut(),
        }
    }

    /// Finish a stroke: one history step (with the layer it made, if it made one).
    pub(crate) fn end_paint(&mut self) {
        let Some(mut ps) = self.paint.take() else {
            return;
        };
        // Shown until the render with the whole stroke arrives.
        let mut overlay = std::mem::take(&mut ps.dabs.overlay);
        overlay.until = self.generation;
        self.paint_overlay = ps.dabs.touched.then_some(overlay);
        match ps.before {
            Some(before) => {
                let now = self.doc.find(ps.id);
                if let Some(step) = now.and_then(|now| stroke_step(before, now, "Paint")) {
                    self.history.record(step);
                }
            }
            None if !ps.dabs.touched => {
                // Nothing landed on the picture: no empty layer is left behind.
                let _ = self.doc.remove(ps.id);
                self.selected = ps.was_selected;
                self.changed();
            }
            None => {
                let Some(now) = self.doc.find(ps.id).cloned() else {
                    return;
                };
                let (parent, index) = ps.made_at;
                self.history.record(Box::new(Batch {
                    label: "Paint".into(),
                    cmds: vec![Box::new(AddLayer::new(parent, index, now))],
                }));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clear(w: u32, h: u32) -> Image {
        Image::new(w, h)
    }

    const RED: [u8; 3] = [220, 30, 30];

    /// What is painted is there to show at once (in document pixels, across tiles), and stays
    /// after the stroke until the render with the whole stroke — or an undo.
    #[test]
    fn the_stroke_is_shown_at_once_until_the_render_with_it() {
        let src = Image::from_pixel(600, 300, image::Rgba([90, 90, 90, 255]));
        let mut t = DocTab::new(Document::new(src), "x.png");
        t.add_layer(
            LayerKind::Image(ImageLayer {
                image: Image::from_pixel(200, 100, image::Rgba([0, 0, 0, 255])).into(),
                x: 230,
                y: 20,
                frame: None,
                round: 0.0,
            }),
            "Photo",
        );
        let pen = PaintOpts {
            size: 4.0,
            opacity: 0.5,
            ..PaintOpts::PENCIL
        };
        let red = gc_palette::Rgb(RED[0], RED[1], RED[2]);
        assert!(t.begin_paint(Tip::Square, pen, red, None, "Paint"));
        t.paint_to([240.0, 30.0]);
        t.paint_to([280.0, 30.0]);
        let o = t.paint_overlay_mut().expect("shown while painting");
        // Both sides of the tile edge at x = 256.
        let px = |o: &PaintOverlay, x: i64, y: i64| {
            let s = OVERLAY_TILE as i64;
            o.tiles.get(&(x.div_euclid(s), y.div_euclid(s))).map(|t| {
                t.get_pixel(x.rem_euclid(s) as u32, y.rem_euclid(s) as u32)
                    .0
            })
        };
        assert_eq!(px(o, 240, 30), Some([RED[0], RED[1], RED[2], 128]));
        assert_eq!(px(o, 270, 30), Some([RED[0], RED[1], RED[2], 128]));
        assert_eq!(px(o, 240, 60).map(|p| p[3]), Some(0), "only where painted");
        assert!(o.dirty.contains(&(0, 0)) && o.dirty.contains(&(1, 0)));
        o.dirty.clear();
        t.end_stroke();
        let o = t.paint_overlay.as_ref().expect("kept after the stroke");
        assert_eq!(o.until, t.generation, "until the render of this generation");
        assert!(px(o, 240, 30).is_some());
        t.undo();
        assert!(t.paint_overlay.is_none(), "an undo takes it away");
    }

    #[test]
    fn the_pencil_paints_whole_square_pixels() {
        let mut img = clear(20, 20);
        let o = PaintOpts {
            size: 3.0,
            ..PaintOpts::PENCIL
        };
        let mut d = Dabs::new(&img, (0, 0), Tip::Square, o, RED, None, 1);
        d.to(&mut img, [10.2, 10.7]);
        let painted: Vec<(u32, u32)> = img
            .enumerate_pixels()
            .filter(|p| p.2[3] > 0)
            .map(|p| (p.0, p.1))
            .collect();
        assert_eq!(painted.len(), 9);
        assert!(
            painted
                .iter()
                .all(|&(x, y)| (9..12).contains(&x) && (9..12).contains(&y))
        );
        assert!(
            img.pixels()
                .filter(|p| p[3] > 0)
                .all(|p| p.0 == [220, 30, 30, 255])
        );
        // A line has no gaps.
        let mut line = clear(40, 5);
        let mut d = Dabs::new(&line, (0, 0), Tip::Square, PaintOpts::PENCIL, RED, None, 1);
        d.to(&mut line, [2.5, 2.5]);
        d.to(&mut line, [37.5, 2.5]);
        assert!((2..=37).all(|x| line.get_pixel(x, 2)[3] == 255));
    }

    #[test]
    fn on_a_grid_the_pencil_fills_whole_cells() {
        // A 4×4 grid: one cell around the point, aligned to the grid from the corner.
        let mut img = clear(32, 32);
        let mut d = Dabs::new(
            &img,
            (0, 0),
            Tip::Square,
            PaintOpts::PENCIL,
            RED,
            Some(Grid::corner(4, 4)),
            1,
        );
        d.to(&mut img, [9.0, 13.5]);
        for y in 0..32 {
            for x in 0..32 {
                let inside = (8..12).contains(&x) && (12..16).contains(&y);
                assert_eq!(img.get_pixel(x, y)[3] == 255, inside, "({x}, {y})");
            }
        }
        // On a picture placed off the grid the cells stay on the document's grid.
        let mut img = clear(16, 16);
        let mut d = Dabs::new(
            &img,
            (2, 2),
            Tip::Square,
            PaintOpts::PENCIL,
            RED,
            Some(Grid::corner(4, 4)),
            1,
        );
        d.to(&mut img, [9.0, 9.0]);
        // Document cell 8..12 → the picture's 6..10.
        assert_eq!(img.get_pixel(6, 6)[3], 255);
        assert_eq!(img.get_pixel(9, 9)[3], 255);
        assert_eq!(img.get_pixel(5, 6)[3], 0);
        assert_eq!(img.get_pixel(10, 9)[3], 0);
    }

    #[test]
    fn the_brush_is_round_and_soft_and_does_not_pile_up() {
        let mut img = clear(60, 60);
        let o = PaintOpts {
            size: 30.0,
            hardness: 0.2,
            opacity: 0.5,
            ..PaintOpts::BRUSH
        };
        let mut d = Dabs::new(&img, (0, 0), Tip::Round, o, RED, None, 1);
        d.to(&mut img, [30.0, 30.0]);
        d.to(&mut img, [30.5, 30.0]);
        d.to(&mut img, [30.0, 30.0]);
        let a = |x, y| img.get_pixel(x, y)[3];
        assert_eq!(a(30, 30), 128, "half opacity, not more after going over");
        assert!(a(41, 30) > 0 && a(41, 30) < a(34, 30), "a soft edge");
        assert_eq!(a(30, 46), 0, "round: nothing past the radius");
        assert_eq!(a(42, 42), 0, "round: not the corners of its box");
    }

    #[test]
    fn scattered_dabs_leave_the_line() {
        let paint = |scatter: f32| {
            let mut img = clear(200, 100);
            let o = PaintOpts {
                size: 4.0,
                scatter,
                ..PaintOpts::PENCIL
            };
            let mut d = Dabs::new(&img, (0, 0), Tip::Square, o, RED, None, 7);
            d.to(&mut img, [20.0, 50.0]);
            d.to(&mut img, [180.0, 50.0]);
            let rows: Vec<u32> = img
                .enumerate_pixels()
                .filter(|p| p.2[3] > 0)
                .map(|p| p.1)
                .collect();
            (*rows.iter().min().unwrap(), *rows.iter().max().unwrap())
        };
        assert_eq!(paint(0.0), (48, 51));
        let (top, bottom) = paint(2.0);
        assert!(top < 46 && bottom > 53, "{top}..{bottom}");
        assert!(top >= 50 - 11 && bottom <= 50 + 11, "within twice the size");
    }

    fn dither(doc: &mut Document, name: &str, px: u32) -> Layer {
        let mut fx = gc_core::EffectInstance::new("floyd-steinberg");
        fx.dpi_scale = px;
        Layer::new(doc.alloc_id(), name, LayerKind::Effect(Box::new(fx)))
    }

    fn photo(doc: &mut Document, name: &str, x: i32, w: u32, h: u32) -> Layer {
        let img = Image::from_pixel(w, h, image::Rgba([90, 90, 90, 255]));
        Layer::new(
            doc.alloc_id(),
            name,
            LayerKind::Image(ImageLayer {
                image: img.into(),
                x,
                y: 0,
                frame: None,
                round: 0.0,
            }),
        )
    }

    /// The grid of `from` as the pencil gets it: cell and where cells start (modulo).
    fn grid_of(doc: &Document, from: Option<LayerId>) -> Option<((u32, u32), i64, i64)> {
        let g = source_grid(doc, from, &mut picture_grid)?;
        let (w, h) = (g.cell.0 as i64, g.cell.1 as i64);
        Some((g.cell, g.origin.0.rem_euclid(w), g.origin.1.rem_euclid(h)))
    }

    /// The pencil follows the last picture or effect selected, wherever it is in the frame;
    /// the layers painting made do not change it.
    #[test]
    fn the_pencil_follows_the_last_picture_or_effect_selected() {
        let mut t = DocTab::new(Document::new(blocks(64, 40, 3, (1, 2), 5)), "x.png");
        let g = |t: &DocTab| grid_of(&t.doc, t.pencil_from);
        let pick = |t: &mut DocTab, id: Option<LayerId>| {
            t.selected = id;
            t.note_pencil_source();
        };
        // Nothing selected: the document's own (already dithered) picture.
        pick(&mut t, None);
        assert_eq!(g(&t), Some(((3, 3), 1, 2)));
        let everywhere = dither(&mut t.doc, "Whole frame", 2);
        // Picture A: an effect on it alone; B: an effect clipped to it; C: dithered as it is.
        let mut a = photo(&mut t.doc, "A", 0, 30, 40);
        a.filters.push(dither(&mut t.doc, "A dither", 4));
        let b = photo(&mut t.doc, "B", 32, 32, 40);
        let mut on_b = dither(&mut t.doc, "B dither", 6);
        on_b.clip = true;
        let c = Layer::new(
            t.doc.alloc_id(),
            "C",
            LayerKind::Image(ImageLayer {
                image: blocks(40, 40, 5, (0, 0), 9).into(),
                x: 7,
                y: 3,
                frame: None,
                round: 0.0,
            }),
        );
        let ids = [everywhere.id, a.id, b.id, on_b.id, c.id];
        t.doc.layers = vec![everywhere, a, b, on_b, c];
        let cell = |t: &DocTab| g(t).map(|g| g.0);
        pick(&mut t, Some(ids[0]));
        assert_eq!(cell(&t), Some((2, 2)), "the effect on the whole frame");
        pick(&mut t, Some(ids[1]));
        assert_eq!(cell(&t), Some((4, 4)), "A, by its effect");
        pick(&mut t, Some(ids[2]));
        assert_eq!(cell(&t), Some((6, 6)), "B, by the effect clipped to it");
        pick(&mut t, Some(ids[4]));
        assert_eq!(
            g(&t),
            Some(((5, 5), 7 % 5, 3)),
            "C, by its pixels, where it is"
        );
        // An effect layer over them all (not clipped): what is drawn last on each photo.
        let mut top = dither(&mut t.doc, "Over all", 7);
        if let LayerKind::Effect(e) = &mut top.kind {
            e.place.x = 3.0 / 64.0;
        }
        let top_id = top.id;
        t.doc.layers.push(top);
        for (id, name) in [(ids[1], "A"), (ids[2], "B"), (ids[4], "C")] {
            pick(&mut t, Some(id));
            assert_eq!(
                g(&t),
                Some(((7, 7), 3, 0)),
                "{name} under the effect on top"
            );
        }
        // In a group: the effect over the group is over the photo too.
        let a = t.doc.layers.remove(1);
        let group = Layer::new(
            t.doc.alloc_id(),
            "Group",
            LayerKind::Group {
                children: vec![a],
                isolated: false,
            },
        );
        t.doc.layers.insert(1, group);
        pick(&mut t, Some(ids[1]));
        assert_eq!(cell(&t), Some((7, 7)), "A in a group");
        // Hidden — each photo's own again.
        t.doc.find_mut(top_id).unwrap().visible = false;
        assert_eq!(cell(&t), Some((4, 4)), "A");
        pick(&mut t, Some(ids[4]));
        assert_eq!(cell(&t), Some((5, 5)), "C");
        // Painting makes a layer and selects it: the pencil keeps the grid it had.
        pick(&mut t, Some(ids[0]));
        let red = gc_palette::Rgb(220, 30, 30);
        assert!(t.begin_paint(Tip::Square, PaintOpts::PENCIL, red, None, "Paint"));
        t.paint_to([20.0, 20.0]);
        t.end_stroke();
        assert!(!ids.contains(&t.selected.unwrap()));
        t.note_pencil_source();
        assert_eq!(cell(&t), Some((2, 2)));
        // B with its effect hidden is a flat picture: single pixels.
        t.doc.find_mut(ids[3]).unwrap().visible = false;
        pick(&mut t, Some(ids[2]));
        assert_eq!(g(&t), None);
    }

    /// A picture dithered in `cell`-pixel blocks starting at `phase` (two colours, at random).
    fn blocks(w: u32, h: u32, cell: u32, phase: (u32, u32), seed: u32) -> Image {
        Image::from_fn(w, h, |x, y| {
            let (i, j) = ((x + cell - phase.0) / cell, (y + cell - phase.1) / cell);
            let mut v = i.wrapping_mul(73_856_093) ^ j.wrapping_mul(19_349_663) ^ seed;
            v ^= v >> 13;
            v = v.wrapping_mul(0x5bd1_e995);
            v ^= v >> 15;
            if v & 1 == 0 {
                image::Rgba([20, 20, 30, 255])
            } else {
                image::Rgba([230, 220, 200, 255])
            }
        })
    }

    #[test]
    fn the_grid_is_seen_in_an_already_dithered_picture() {
        let img = blocks(120, 90, 5, (3, 2), 1);
        let g = detect(&img, [60.0, 45.0]).expect("seen");
        assert_eq!(g.cell, (5, 5));
        assert_eq!((g.origin.0.rem_euclid(5), g.origin.1.rem_euclid(5)), (3, 2));
        // Slightly noisy, as after JPEG: still seen.
        let noisy = Image::from_fn(120, 90, |x, y| {
            let p = img.get_pixel(x, y).0;
            let n = ((x * 7 + y * 13) % 9) as u8;
            image::Rgba([p[0].saturating_add(n), p[1].saturating_sub(n), p[2], 255])
        });
        assert_eq!(detect(&noisy, [60.0, 45.0]).map(|g| g.cell), Some((5, 5)));
    }

    #[test]
    fn two_dithered_pictures_side_by_side_each_have_their_own_grid() {
        let left = blocks(80, 80, 4, (1, 0), 2);
        let right = blocks(80, 80, 7, (5, 3), 3);
        let img = Image::from_fn(160, 80, |x, y| {
            if x < 80 {
                *left.get_pixel(x, y)
            } else {
                *right.get_pixel(x - 80, y)
            }
        });
        let l = detect(&img, [30.0, 40.0]).expect("left");
        assert_eq!((l.cell, l.origin.0.rem_euclid(4)), ((4, 4), 1));
        let r = detect(&img, [125.0, 40.0]).expect("right");
        // The right picture starts at 80: its blocks at 80 + 5 + 7k.
        assert_eq!((r.cell, r.origin.0.rem_euclid(7)), ((7, 7), (80 + 5) % 7));
        assert_eq!(r.origin.1.rem_euclid(7), 3);
    }

    /// Two already-dithered pictures placed at odd spots, over an effect on the whole frame:
    /// on the rendered canvas the pencil square at any point is exactly one big pixel of the
    /// picture under it.
    /// Two already-dithered pictures placed at odd spots, over an effect on the whole frame:
    /// with either selected, the pencil square is exactly one big pixel of it on the canvas.
    #[test]
    fn the_pencil_square_is_one_big_pixel_of_each_placed_picture() {
        let mut doc = Document::new(Image::from_pixel(220, 120, image::Rgba([0, 0, 0, 255])));
        let everywhere = dither(&mut doc, "Whole frame", 3);
        let mut placed = |name: &str, img: Image, x: i32, y: i32| {
            Layer::new(
                doc.alloc_id(),
                name,
                LayerKind::Image(ImageLayer {
                    image: img.into(),
                    x,
                    y,
                    frame: None,
                    round: 0.0,
                }),
            )
        };
        let p = placed("P", blocks(90, 90, 5, (2, 4), 7), 13, 7);
        let q = placed("Q", blocks(96, 88, 8, (3, 6), 11), 117, 21);
        let (p_id, q_id) = (p.id, q.id);
        doc.layers = vec![everywhere, p, q];
        let shown = gc_algos::Renderer::new(64 << 20).render(&doc).image;
        for (id, x0, y0, w, h, cell) in [(p_id, 13, 7, 90, 90, 5), (q_id, 117, 21, 96, 88, 8)] {
            let g = source_grid(&doc, Some(id), &mut picture_grid).expect("a grid");
            assert_eq!(g.cell, (cell, cell));
            for k in 0..40u32 {
                // Inside the picture, the square wholly on it.
                let x = x0 + cell as i32 + (k * 37 % (w - 2 * cell)) as i32;
                let y = y0 + cell as i32 + (k * 53 % (h - 2 * cell)) as i32;
                let at = [x as f32 + 0.5, y as f32 + 0.5];
                let [sx0, sy0, sx1, sy1] = square_at(at, 1.0, g);
                assert!(
                    sx0 <= x as i64 && (x as i64) < sx1,
                    "the square holds the point"
                );
                assert!(sy0 <= y as i64 && (y as i64) < sy1);
                let c = *shown.get_pixel(sx0 as u32, sy0 as u32);
                for yy in sy0..sy1 {
                    for xx in sx0..sx1 {
                        assert_eq!(*shown.get_pixel(xx as u32, yy as u32), c, "{at:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn smooth_photos_and_fine_dither_have_no_grid() {
        let smooth = Image::from_fn(100, 100, |x, y| {
            image::Rgba([(x * 2) as u8, (y * 2) as u8, 90, 255])
        });
        assert_eq!(detect(&smooth, [50.0, 50.0]), None);
        let fine = blocks(100, 100, 1, (0, 0), 4);
        assert_eq!(detect(&fine, [50.0, 50.0]), None);
    }

    /// On real dithering by the app's own effects what is seen agrees with the effect.
    #[test]
    fn what_is_seen_in_real_dithering_agrees_with_the_effect() {
        for (algo, px) in [("floyd-steinberg", 6), ("atkinson", 4), ("bayer-matrix", 3)] {
            let src = crate::samples::Sample::ALL[0].image(360, 240);
            let mut doc = Document::new(src);
            let mut l = dither(&mut doc, "Dither", px);
            if let LayerKind::Effect(e) = &mut l.kind {
                e.algo_id = algo.into();
            }
            doc.layers.push(l);
            let img = gc_algos::Renderer::new(64 << 20).render(&doc).image;
            let (mut seen, mut right) = (0, 0);
            for k in 0..200u32 {
                let p = [(20 + (k * 37) % 320) as f32, (20 + (k * 53) % 200) as f32];
                if let Some(g) = detect(&img, p) {
                    seen += 1;
                    let ok = g.cell == (px, px)
                        && g.origin.0.rem_euclid(px as i64) == 0
                        && g.origin.1.rem_euclid(px as i64) == 0;
                    right += ok as u32;
                }
            }
            assert!(seen >= 140, "{algo}: seen at {seen} of 200 points");
            assert_eq!(right, seen, "{algo}: {right} of {seen} right");
        }
    }

    /// The grid found is the one the renderer really draws: every cell of it is one colour.
    #[test]
    fn the_grid_found_is_the_one_drawn() {
        let mut doc = Document::new(Image::new(48, 36));
        let grad = Image::from_fn(26, 22, |x, y| {
            let v = (x * 9 + y * 5) as u8;
            image::Rgba([v, 255 - v, v / 2, 255])
        });
        let mut pic = Layer::new(
            doc.alloc_id(),
            "Moved picture",
            LayerKind::Image(ImageLayer {
                image: grad.into(),
                x: 3,
                y: 5,
                frame: None,
                round: 0.0,
            }),
        );
        pic.filters.push(dither(&mut doc, "Dither", 4));
        doc.layers.push(pic);
        let mut moved = dither(&mut doc, "Moved result", 3);
        if let LayerKind::Effect(e) = &mut moved.kind {
            e.place.x = 2.0 / 48.0;
        }
        let mut whole = doc.clone();
        whole.layers = vec![moved];
        for doc in [&doc, &whole] {
            let from = doc.layers.last().map(|l| l.id);
            let g = source_grid(doc, from, &mut picture_grid).expect("a grid");
            let img = gc_algos::Renderer::new(64 << 20).render(doc).image;
            let (cw, ch) = (g.cell.0 as i64, g.cell.1 as i64);
            let mut cells = 0;
            for j in -1..12 {
                for i in -1..16 {
                    let (x0, y0) = (g.origin.0 + i * cw, g.origin.1 + j * ch);
                    // Cells wholly on the picture (and on the canvas).
                    let on = |x: i64, y: i64| {
                        doc.layers[0].filters.is_empty()
                            || ((3..29).contains(&x) && (5..27).contains(&y))
                    };
                    let inside = (x0..x0 + cw).all(|x| {
                        (y0..y0 + ch).all(|y| x >= 2 && y >= 0 && x < 48 && y < 36 && on(x, y))
                    });
                    if !inside {
                        continue;
                    }
                    cells += 1;
                    let first = img.get_pixel(x0 as u32, y0 as u32);
                    for y in y0..y0 + ch {
                        for x in x0..x0 + cw {
                            assert_eq!(
                                img.get_pixel(x as u32, y as u32),
                                first,
                                "cell at ({x0}, {y0}) of {g:?}"
                            );
                        }
                    }
                }
            }
            assert!(cells > 10, "{cells} cells checked");
        }
    }

    #[test]
    fn a_moved_result_moves_its_grid() {
        let mut doc = Document::new(Image::new(40, 40));
        let mut fx = dither(&mut doc, "Moved", 4);
        if let LayerKind::Effect(e) = &mut fx.kind {
            // 2 px to the right: cells start at 2, 6, 10…
            e.place.x = 0.05;
        }
        doc.layers.push(fx);
        let from = Some(doc.layers[0].id);
        let g = source_grid(&doc, from, &mut picture_grid).unwrap();
        assert_eq!(g.origin, (2, 0));
        assert_eq!(square_at([9.0, 9.0], 1.0, g), [6, 8, 10, 12]);
        // Scaled: no whole-pixel grid, the pencil paints single pixels.
        if let LayerKind::Effect(e) = &mut doc.layers[0].kind {
            e.place.scale = 1.5;
        }
        assert_eq!(source_grid(&doc, from, &mut picture_grid), None);
    }

    #[test]
    fn a_stroke_paints_a_new_layer_in_one_undo_step() {
        let src = Image::from_pixel(40, 30, image::Rgba([10, 20, 30, 255]));
        let mut t = DocTab::new(Document::new(src), "x.png");
        let mut fx = gc_core::EffectInstance::new("floyd-steinberg");
        fx.dpi_scale = 5;
        t.add_layer(LayerKind::Effect(Box::new(fx)), "Dither");
        let fx_id = t.selected.unwrap();
        let g = source_grid(&t.doc, Some(fx_id), &mut picture_grid);
        assert_eq!(g, Some(Grid::corner(5, 5)));
        let red = gc_palette::Rgb(220, 30, 30);
        assert!(t.begin_paint(Tip::Square, PaintOpts::PENCIL, red, g, "Paint"));
        t.paint_to([12.0, 12.0]);
        t.end_stroke();
        assert_eq!(t.doc.layers.len(), 2, "a layer above the effect");
        let id = t.selected.unwrap();
        assert_ne!(id, fx_id);
        let LayerKind::Image(im) = &t.doc.find(id).unwrap().kind else {
            panic!("a picture layer")
        };
        let painted = im.image.pixels().filter(|p| p[3] == 255).count();
        assert_eq!(painted, 25, "one whole 5×5 cell");
        assert_eq!(im.image.get_pixel(10, 10)[3], 255);
        assert_eq!(im.image.get_pixel(15, 15)[3], 0);
        // The next stroke paints the same layer.
        assert!(t.begin_paint(Tip::Round, PaintOpts::BRUSH, red, g, "Paint"));
        t.paint_to([30.0, 20.0]);
        t.end_stroke();
        assert_eq!(t.doc.layers.len(), 2);
        t.undo();
        assert_eq!(t.doc.layers.len(), 2);
        t.undo();
        assert_eq!(t.doc.layers.len(), 1, "the made layer goes with its stroke");
        t.redo();
        assert_eq!(t.doc.layers.len(), 2);
        // A stroke beside the picture leaves no empty layer.
        t.selected = Some(fx_id);
        assert!(t.begin_paint(Tip::Round, PaintOpts::BRUSH, red, None, "Paint"));
        t.paint_to([-200.0, -200.0]);
        t.end_stroke();
        assert_eq!(t.doc.layers.len(), 2);
    }

    #[test]
    fn paint_the_picture_already_has_is_not_added_again() {
        let mut o = PaintOverlay::default();
        o.put(5, 5, [255, 0, 0], 0.5);
        assert_eq!(o.tiles[&(0, 0)].get_pixel(5, 5).0[3], 128);
        o.taken();
        assert!(o.tiles.is_empty() && o.dirty.is_empty());
        // The same coverage again — nothing more; a stronger one — the rest of it.
        o.put(5, 5, [255, 0, 0], 0.5);
        assert_eq!(o.tiles[&(0, 0)].get_pixel(5, 5).0[3], 0);
        o.put(5, 5, [255, 0, 0], 0.75);
        let a = o.tiles[&(0, 0)].get_pixel(5, 5).0[3] as f32 / 255.0;
        assert!((1.0 - 0.5 * (1.0 - a) - 0.75).abs() < 0.01, "{a}");
        o.taken();
        o.put(5, 5, [255, 0, 0], 0.75);
        assert!(o.tiles[&(0, 0)].get_pixel(5, 5).0[3] <= 1);
    }
}
