//! Photoshop-style edits of the selected layers: flipping them, clearing the selected area
//! (Delete with a selection) and erasing pixels of a picture layer with the eraser.
use crate::Shell;
use crate::mask_paint::{Brush, Stroke};
use crate::selection::{Modify, Selection};
use crate::state::DocTab;
use gc_core::free::{Frame, transform_layer};
use gc_core::history::{AddLayer, Batch, Command, ReplaceLayer, stroke_step};
use gc_core::{Document, Image, ImageLayer, Layer, LayerId, LayerKind, Mask};

/// An eraser stroke on a picture layer: the alpha channel is painted like a mask.
pub struct PixelStroke {
    pub id: LayerId,
    stroke: Stroke,
    alpha: Mask,
    /// The layer before the stroke (one history step at the end).
    before: Layer,
    /// The picture's place when the stroke started (document → its own pixels).
    origin: (i32, i32),
    last: Option<[f32; 2]>,
    radius: f32,
}

/// The box a layer can be flipped by: a picture, text or shape.
fn flip_frame(l: &Layer) -> Option<Frame> {
    let c = match &l.kind {
        LayerKind::Image(im) => im.corners(),
        LayerKind::Text(tx) => gc_algos::typeset::corners(tx),
        LayerKind::Path(p) => {
            let line = p.polyline();
            let first = *line.first()?;
            let (mut lo, mut hi) = (first, first);
            for q in &line {
                lo = [lo[0].min(q[0]), lo[1].min(q[1])];
                hi = [hi[0].max(q[0]), hi[1].max(q[1])];
            }
            let (w, h) = ((hi[0] - lo[0]).max(1.0), (hi[1] - lo[1]).max(1.0));
            return Some(Frame::rect(lo[0], lo[1], w, h));
        }
        _ => return None,
    };
    Some(Frame::from_corners(c))
}

/// The bounds of all layers a flip of `l` touches (itself, or what is in a group).
fn flip_bounds(l: &Layer, lo: &mut [f32; 2], hi: &mut [f32; 2]) {
    if let Some(f) = flip_frame(l) {
        for p in f.corners() {
            *lo = [lo[0].min(p[0]), lo[1].min(p[1])];
            *hi = [hi[0].max(p[0]), hi[1].max(p[1])];
        }
    }
    for c in l.children().into_iter().flatten() {
        flip_bounds(c, lo, hi);
    }
}

/// Move the box of `l` (and of what is in it, for a group) by `f`.
fn map_layer(l: &mut Layer, f: &dyn Fn(&Frame) -> Frame) {
    if let Some(from) = flip_frame(l) {
        *l = transform_layer(l, &from, &f(&from));
    }
    if let Some(ch) = l.children_mut() {
        for c in ch {
            map_layer(c, f);
        }
    }
}

/// The box mirrored across the line through `pivot`: the angle turns the other way and
/// one side of the box flips.
fn mirrored(from: &Frame, horizontal: bool, pivot: [f32; 2]) -> Frame {
    let mut to = Frame {
        center: from.center,
        half: from.half,
        angle: -from.angle,
    };
    if horizontal {
        to.center[0] = 2.0 * pivot[0] - from.center[0];
        to.half[0] = -from.half[0];
    } else {
        to.center[1] = 2.0 * pivot[1] - from.center[1];
        to.half[1] = -from.half[1];
    }
    to
}

/// The box turned clockwise by `deg` about `pivot`.
fn turned(from: &Frame, deg: f32, pivot: [f32; 2]) -> Frame {
    let (s, c) = deg.to_radians().sin_cos();
    let (dx, dy) = (from.center[0] - pivot[0], from.center[1] - pivot[1]);
    Frame {
        center: [pivot[0] + dx * c - dy * s, pivot[1] + dx * s + dy * c],
        half: from.half,
        angle: from.angle + deg,
    }
}

/// What an effect or adjustment layer acts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Everything below it.
    Below,
    /// Only the picture under it, where the picture has pixels.
    Picture,
    /// The picture under it and the empty canvas around it.
    PictureArea,
}

impl DocTab {
    /// What effect / adjustment layer `id` acts on, and the picture it may be limited to.
    pub fn scope(&self, id: LayerId) -> Option<(Scope, LayerId)> {
        if self.in_picture(id) {
            let pic = self.doc.locate(id)?.0?;
            let p = self.doc.find(pic)?;
            let s = if p.filters_everywhere {
                Scope::PictureArea
            } else {
                Scope::Picture
            };
            return Some((s, pic));
        }
        self.picture_below(id).map(|p| (Scope::Below, p))
    }

    /// Make effect / adjustment layer `id` act on everything below, or only on the picture
    /// under it (one history step; the layer stays selected).
    pub fn set_scope(&mut self, id: LayerId, to: Scope) -> bool {
        let Some((from, pic)) = self.scope(id) else {
            return false;
        };
        if from == to || self.check_locked(id) {
            return false;
        }
        self.commit_edit();
        let n = self.history.position();
        self.selected = Some(id);
        self.extra.clear();
        let moved = match (from, to) {
            (Scope::Below, _) => self.attach_down(),
            (_, Scope::Below) => self.detach(),
            _ => true,
        };
        let mut ok = moved;
        if moved && to != Scope::Below {
            let all = to == Scope::PictureArea;
            if let Some(mut p) = self
                .doc
                .find(pic)
                .cloned()
                .filter(|p| p.filters_everywhere != all)
            {
                p.filters_everywhere = all;
                ok = self.push(Box::new(ReplaceLayer::new(p, "Effect area")));
            }
        }
        self.history.squash_since(n, "Effect area");
        self.selected = Some(id);
        ok
    }

    /// Whether the selected layers have something a flip can turn over.
    pub fn can_flip(&self) -> bool {
        fn any(l: &Layer) -> bool {
            flip_frame(l).is_some() || l.children().is_some_and(|c| c.iter().any(any))
        }
        self.targets()
            .iter()
            .filter_map(|&id| self.doc.find(id))
            .any(any)
    }

    /// Flip the selected pictures, texts, shapes and groups horizontally or vertically about
    /// the middle of all of them (one history step). Text stays readable.
    pub fn flip_layers(&mut self, horizontal: bool) -> bool {
        self.move_layers_by("Flip", &|f, p| mirrored(f, horizontal, p))
    }

    /// Turn the selected pictures, texts, shapes and groups clockwise by `deg` about the
    /// middle of all of them (one history step).
    pub fn rotate_layers(&mut self, deg: f32) -> bool {
        self.move_layers_by("Rotate", &|f, p| turned(f, deg, p))
    }

    fn move_layers_by(&mut self, label: &str, f: &dyn Fn(&Frame, [f32; 2]) -> Frame) -> bool {
        self.commit_edit();
        let targets = self.targets();
        let ids = self.unlocked(targets);
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for &id in &ids {
            if let Some(l) = self.doc.find(id) {
                flip_bounds(l, &mut lo, &mut hi);
            }
        }
        if lo[0] > hi[0] {
            return false;
        }
        let pivot = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
        let cmds: Vec<Box<dyn Command>> = ids
            .iter()
            .filter_map(|&id| self.doc.find(id).cloned())
            .map(|mut l| {
                map_layer(&mut l, &|fr| f(fr, pivot));
                Box::new(ReplaceLayer::new(l, label)) as Box<dyn Command>
            })
            .collect();
        self.push(Box::new(Batch {
            label: label.into(),
            cmds,
        }))
    }

    /// Delete with a selection: the selected area of the selected layers is cleared — a
    /// picture loses those pixels, any other layer is hidden there by its mask. Without a
    /// selected layer the photo itself becomes a layer first (`photo_name`). The selection stays.
    pub fn clear_selected_area(&mut self, photo_name: &str) -> bool {
        self.commit_edit();
        let Some(sel) = self.selection.clone() else {
            return false;
        };
        let (w, h) = (self.doc.width, self.doc.height);
        let m = sel.mask(w, h);
        let targets = self.targets();
        let mut ids = self.unlocked(targets);
        if ids.is_empty() && self.selected.is_none() {
            match self.background_to_layer(photo_name) {
                Some(id) => ids = vec![id],
                None => return false,
            }
        }
        let cmds: Vec<Box<dyn Command>> = ids
            .iter()
            .filter_map(|&id| self.doc.find(id).cloned())
            .map(|mut l| {
                clear_area(&mut l, &m);
                Box::new(ReplaceLayer::new(l, "Clear")) as Box<dyn Command>
            })
            .collect();
        !cmds.is_empty()
            && self.push(Box::new(Batch {
                label: "Clear".into(),
                cmds,
            }))
    }

    /// Start an eraser stroke on the selected picture layer (`false` — it is not a picture).
    pub(crate) fn begin_pixel_stroke(&mut self, brush: Brush) -> Option<PixelStroke> {
        let id = self.selected?;
        let l = self.doc.find(id)?;
        let LayerKind::Image(im) = &l.kind else {
            return None;
        };
        let (iw, ih) = im.image.dimensions();
        let alpha = Mask {
            width: iw,
            height: ih,
            data: im.image.pixels().map(|p| p[3]).collect::<Vec<_>>().into(),
        };
        let origin = (im.x, im.y);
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
        Some(PixelStroke {
            id,
            stroke: Stroke::new(&alpha, 0, brush).with_clip(clip),
            alpha,
            before: l.clone(),
            origin,
            last: None,
            radius: brush.radius,
        })
    }

    /// Continue an eraser stroke to document point `p`: only the touched box is written back.
    pub(crate) fn pixel_stroke_to(&mut self, ps: &mut PixelStroke, p: [f32; 2]) {
        let q = [p[0] - ps.origin.0 as f32, p[1] - ps.origin.1 as f32];
        ps.stroke.to(&mut ps.alpha, q);
        let a = ps.last.unwrap_or(q);
        ps.last = Some(q);
        let r = ps.radius + 2.0;
        let Some(LayerKind::Image(im)) = self.doc.find_mut(ps.id).map(|l| &mut l.kind) else {
            return;
        };
        let (iw, ih) = im.image.dimensions();
        if (iw, ih) != (ps.alpha.width, ps.alpha.height) {
            return;
        }
        let x0 = (a[0].min(q[0]) - r).floor().max(0.0) as u32;
        let y0 = (a[1].min(q[1]) - r).floor().max(0.0) as u32;
        let x1 = ((a[0].max(q[0]) + r).ceil().max(0.0) as u32).min(iw);
        let y1 = ((a[1].max(q[1]) + r).ceil().max(0.0) as u32).min(ih);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let img = &mut *im.image;
        for y in y0..y1 {
            for x in x0..x1 {
                img.get_pixel_mut(x, y)[3] = ps.alpha.get(x, y);
            }
        }
        self.changed();
    }

    /// Finish an eraser stroke: one history step.
    pub(crate) fn end_pixel_stroke(&mut self, ps: PixelStroke) {
        let now = self.doc.find(ps.id);
        if let Some(step) = now.and_then(|now| stroke_step(ps.before, now, "Erase")) {
            self.history.record(step);
        }
    }
}

/// The box around everything a mask covers at all: (x, y, width, height).
fn coverage_bounds(m: &Mask) -> Option<(u32, u32, u32, u32)> {
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    for y in 0..m.height {
        for x in 0..m.width {
            if m.get(x, y) > 0 {
                (x0, y0) = (x0.min(x), y0.min(y));
                (x1, y1) = (x1.max(x), y1.max(y));
            }
        }
    }
    (x0 <= x1).then(|| (x0, y0, x1 - x0 + 1, y1 - y0 + 1))
}

/// Where the selection is, as a picture cut out of `pixel(x, y)` (document pixels): the
/// image of the selection's box and its place.
fn cut_out(m: &Mask, pixel: impl Fn(u32, u32) -> image::Rgba<u8>) -> Option<(Image, i32, i32)> {
    let (bx, by, bw, bh) = coverage_bounds(m)?;
    let img = Image::from_fn(bw, bh, |x, y| {
        let (dx, dy) = (bx + x, by + y);
        let mut p = pixel(dx, dy);
        p[3] = ((p[3] as u16 * m.get(dx, dy) as u16 + 127) / 255) as u8;
        p
    });
    Some((img, bx as i32, by as i32))
}

impl DocTab {
    /// Select → Modify: expand, contract or feather the selection.
    pub fn modify_selection(&mut self, m: Modify) -> bool {
        let (w, h) = (self.doc.width, self.doc.height);
        let Some(sel) = &self.selection else {
            return false;
        };
        self.selection = sel.modified(m, w, h);
        true
    }

    /// Add a picture layer above the selected one (or above the photo), one history step
    /// together with `before` (e.g. the cut that made it).
    fn add_picture(
        &mut self,
        name: &str,
        (img, x, y): (Image, i32, i32),
        before: Vec<Box<dyn Command>>,
    ) -> Option<LayerId> {
        let id = self.doc.alloc_id();
        let (parent, index) = if self.selected.is_some() {
            self.insert_point(false)
        } else {
            (None, 0)
        };
        let layer = Layer::new(
            id,
            name,
            LayerKind::Image(ImageLayer {
                image: img.into(),
                x,
                y,
                frame: None,
                round: 0.0,
            }),
        );
        let mut cmds = before;
        cmds.push(Box::new(AddLayer::new(parent, index, layer)));
        self.push(Box::new(Batch {
            label: name.into(),
            cmds,
        }))
        .then(|| {
            self.selected = Some(id);
            self.extra.clear();
            id
        })
    }
}

impl Shell {
    /// Select → Layer pixels: the visible shape of the selected picture, text or shape
    /// becomes the selection (Ctrl+click on a thumbnail in Photoshop).
    pub fn select_layer_pixels(&mut self) -> bool {
        let Some(t) = self.tab() else { return false };
        let Some(mut l) = t.selected.and_then(|id| t.doc.find(id)).cloned() else {
            return false;
        };
        if !matches!(
            l.kind,
            LayerKind::Image(_) | LayerKind::Text(_) | LayerKind::Path(_)
        ) {
            let msg = self.tr("msg-pixels-layer-only");
            self.notify(msg, false);
            return false;
        }
        // The layer alone, as it is shaped (not its mask, style or effects).
        (l.visible, l.opacity, l.mask, l.style, l.clip, l.falloff) =
            (true, 1.0, None, None, false, None);
        l.blend = gc_core::BlendMode::Normal;
        l.filters.clear();
        l.tracks.clear();
        let (w, h) = (t.doc.width, t.doc.height);
        let doc = Document {
            width: w,
            height: h,
            source: Image::new(w, h).into(),
            layers: vec![l],
            next_id: t.doc.next_id,
            anim: t.doc.anim,
        };
        let img = self.render_now(&doc);
        let sel = Selection::from_coverage(w, h, img.pixels().map(|p| p[3]).collect());
        let found = sel.is_some();
        self.with_tab(|t| t.selection = sel);
        found
    }

    /// Layer via copy / via cut (Ctrl+J / Ctrl+Shift+J with a selection): what is selected
    /// becomes a new picture layer. It comes from the selected picture layer, from the photo
    /// when no layer is selected, and from the picture as it looks otherwise (a cut then
    /// hides the area of the selected layer).
    pub fn layer_via(&mut self, cut: bool) -> bool {
        let Some(t) = self.tab() else { return false };
        let Some(sel) = &t.selection else {
            return false;
        };
        let (w, h) = (t.doc.width, t.doc.height);
        let m = sel.mask(w, h);
        let layer = t.selected.and_then(|id| t.doc.find(id));
        if layer.is_some_and(|l| l.locked) && cut {
            self.with_tab(|t| t.notice = Some(crate::layer_ops::LOCKED_NOTICE));
            return false;
        }
        let part = match layer.map(|l| &l.kind) {
            Some(LayerKind::Image(im)) => cut_out(&m, |x, y| {
                let (lx, ly) = (x as i64 - im.x as i64, y as i64 - im.y as i64);
                if lx >= 0
                    && ly >= 0
                    && (lx as u32) < im.image.width()
                    && (ly as u32) < im.image.height()
                {
                    *im.image.get_pixel(lx as u32, ly as u32)
                } else {
                    image::Rgba([0; 4])
                }
            }),
            None => cut_out(&m, |x, y| *t.doc.source.get_pixel(x, y)),
            Some(_) => {
                let shown = self.render_now(&t.doc);
                cut_out(&m, |x, y| *shown.get_pixel(x, y))
            }
        };
        let Some(part) = part else { return false };
        let name = self.tr(if cut {
            "layer-via-cut"
        } else {
            "layer-via-copy"
        });
        let photo = self.tr("layer-photo");
        let mut done = false;
        self.with_tab(|t| {
            let mut before: Vec<Box<dyn Command>> = Vec::new();
            if cut {
                if t.selected.is_none() && t.background_to_layer(&photo).is_none() {
                    return;
                }
                if let Some(mut l) = t.selected.and_then(|id| t.doc.find(id)).cloned() {
                    clear_area(&mut l, &m);
                    before.push(Box::new(ReplaceLayer::new(l, "Cut")));
                }
            }
            done = t.add_picture(&name, part, before).is_some();
        });
        done
    }

    /// Edit → Fill: the selection (or the whole picture) in the current colour, as a new layer.
    pub fn fill_selection(&mut self) -> bool {
        let Some(t) = self.tab() else { return false };
        let (w, h) = (t.doc.width, t.doc.height);
        let m = match &t.selection {
            Some(s) => s.mask(w, h),
            None => Mask::filled(w, h, 255),
        };
        let c = self.color;
        let Some(part) = cut_out(&m, |_, _| image::Rgba([c.0, c.1, c.2, 255])) else {
            return false;
        };
        let name = self.tr("layer-fill");
        let mut done = false;
        self.with_tab(|t| done = t.add_picture(&name, part, Vec::new()).is_some());
        done
    }
}

/// Clear the area `m` (document size) of a layer: pixels of a picture, a mask otherwise.
fn clear_area(l: &mut Layer, m: &Mask) {
    let keep = |a: u8, s: u8| ((a as u16 * (255 - s as u16) + 127) / 255) as u8;
    if let LayerKind::Image(im) = &mut l.kind {
        let (x0, y0) = (im.x as i64, im.y as i64);
        let img = &mut *im.image;
        let (iw, ih) = img.dimensions();
        for y in 0..ih {
            let dy = y as i64 + y0;
            if dy < 0 || dy >= m.height as i64 {
                continue;
            }
            for x in 0..iw {
                let dx = x as i64 + x0;
                if dx < 0 || dx >= m.width as i64 {
                    continue;
                }
                let s = m.get(dx as u32, dy as u32);
                if s > 0 {
                    let p = img.get_pixel_mut(x, y);
                    p[3] = keep(p[3], s);
                }
            }
        }
        return;
    }
    let mut mask = l
        .mask
        .take()
        .filter(|k| (k.width, k.height) == (m.width, m.height))
        .unwrap_or_else(|| Mask::filled(m.width, m.height, 255));
    let data: Vec<u8> = mask
        .data
        .iter()
        .zip(m.data.iter())
        .map(|(&a, &s)| keep(a, s))
        .collect();
    mask.data = data.into();
    l.mask = Some(mask);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::selection::{Selection, Shape};
    use gc_core::{Document, Image, ImageLayer};

    fn doc_with_picture() -> (DocTab, LayerId) {
        let mut t = DocTab::new(
            Document::new(Image::from_pixel(100, 60, image::Rgba([10, 20, 30, 255]))),
            "t.png",
        );
        let img = Image::from_fn(40, 20, |x, _| image::Rgba([(x * 6) as u8, 0, 0, 255]));
        let id = t.add_layer(
            LayerKind::Image(ImageLayer {
                image: img.into(),
                x: 10,
                y: 10,
                frame: None,
                round: 0.0,
            }),
            "pic",
        );
        (t, id)
    }

    fn pic(t: &DocTab, id: LayerId) -> &ImageLayer {
        match &t.doc.find(id).unwrap().kind {
            LayerKind::Image(im) => im,
            _ => panic!(),
        }
    }

    #[test]
    fn flip_mirrors_the_picture_in_place() {
        let (mut t, id) = doc_with_picture();
        assert!(t.can_flip());
        assert!(t.flip_layers(true));
        let im = pic(&t, id);
        assert_eq!((im.x, im.y, im.image.dimensions()), (10, 10, (40, 20)));
        // The red ramp now rises to the left.
        assert!(im.image.get_pixel(0, 5)[0] > im.image.get_pixel(39, 5)[0]);
        assert_eq!(im.frame, None);
        t.undo();
        let im = pic(&t, id);
        assert!(im.image.get_pixel(0, 5)[0] < im.image.get_pixel(39, 5)[0]);
        assert!(t.flip_layers(false));
        assert_eq!(pic(&t, id).image.dimensions(), (40, 20));
        // A quarter turn about its middle: 20×40 at the same centre (30, 20).
        assert!(t.rotate_layers(90.0));
        let im = pic(&t, id);
        assert_eq!((im.x, im.y, im.image.dimensions()), (20, 0, (20, 40)));
        // An odd angle leaves the outline turned with the picture.
        assert!(t.rotate_layers(30.0));
        assert!(pic(&t, id).frame.is_some());
    }

    #[test]
    fn delete_clears_the_selected_pixels_of_a_picture() {
        let (mut t, id) = doc_with_picture();
        t.selection = Some(Selection::new(
            Shape::Rect {
                a: [0.0, 0.0],
                b: [30.0, 60.0],
            },
            0.0,
        ));
        assert!(t.clear_selected_area("Photo"));
        let im = pic(&t, id);
        // Document x 10..30 → the picture's 0..20 is gone, the rest stays.
        assert_eq!(im.image.get_pixel(5, 5)[3], 0);
        assert_eq!(im.image.get_pixel(25, 5)[3], 255);
        assert!(t.selection.is_some());
        t.undo();
        assert_eq!(pic(&t, id).image.get_pixel(5, 5)[3], 255);
    }

    #[test]
    fn delete_masks_an_effect_and_lifts_the_photo_when_nothing_is_selected() {
        let (mut t, _) = doc_with_picture();
        let fx = t.add_effect("thermal");
        let sel = Selection::new(
            Shape::Rect {
                a: [0.0, 0.0],
                b: [50.0, 60.0],
            },
            0.0,
        );
        t.selection = Some(sel.clone());
        assert!(t.clear_selected_area("Photo"));
        let m = t.doc.find(fx).unwrap().mask.clone().unwrap();
        assert_eq!((m.get(10, 10), m.get(80, 10)), (0, 255));
        // Nothing selected: the photo becomes a layer and loses the area.
        t.selected = None;
        t.extra.clear();
        t.selection = Some(sel);
        assert!(t.clear_selected_area("Photo"));
        let photo = t.selected.unwrap();
        let im = pic(&t, photo);
        assert_eq!(
            (im.image.get_pixel(10, 10)[3], im.image.get_pixel(80, 10)[3]),
            (0, 255)
        );
    }

    #[test]
    fn an_effect_can_be_limited_to_the_picture_under_it() {
        let (mut t, pic) = doc_with_picture();
        let fx = t.add_effect("thermal");
        assert_eq!(t.scope(fx), Some((Scope::Below, pic)));
        assert!(t.set_scope(fx, Scope::Picture));
        assert_eq!(t.scope(fx), Some((Scope::Picture, pic)));
        assert_eq!(t.doc.find(pic).unwrap().filters.len(), 1);
        assert!(t.set_scope(fx, Scope::PictureArea));
        assert!(t.doc.find(pic).unwrap().filters_everywhere);
        assert!(t.set_scope(fx, Scope::Below));
        assert_eq!(t.scope(fx), Some((Scope::Below, pic)));
        assert!(t.doc.find(pic).unwrap().filters.is_empty());
        // Each change is one step back.
        t.undo();
        assert_eq!(t.scope(fx), Some((Scope::PictureArea, pic)));
        t.undo();
        t.undo();
        assert_eq!(t.scope(fx), Some((Scope::Below, pic)));
    }

    #[test]
    fn the_eraser_removes_pixels_of_a_picture() {
        let (mut t, id) = doc_with_picture();
        let b = Brush {
            radius: 4.0,
            hardness: 1.0,
            flow: 1.0,
        };
        let mut ps = t.begin_pixel_stroke(b).unwrap();
        t.pixel_stroke_to(&mut ps, [20.0, 20.0]);
        t.pixel_stroke_to(&mut ps, [40.0, 20.0]);
        t.end_pixel_stroke(ps);
        let im = pic(&t, id);
        // Document (20..40, 20) → the picture's (10..30, 10).
        assert_eq!(im.image.get_pixel(10, 10)[3], 0);
        assert_eq!(im.image.get_pixel(25, 10)[3], 0);
        assert_eq!(im.image.get_pixel(25, 1)[3], 255);
        t.undo();
        assert_eq!(pic(&t, id).image.get_pixel(25, 10)[3], 255);
    }
}
