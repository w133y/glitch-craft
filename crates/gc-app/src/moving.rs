//! Moving with the mouse: which layers are under the pointer, dragging the selected ones (or
//! their copies) as one history step, moving the outline of a selection.
use crate::layer_ops::move_layer;
use crate::selection::in_polygon;
use crate::state::DocTab;
use gc_core::history::{Batch, Command, ReplaceLayer};
use gc_core::{Layer, LayerId, LayerKind};

/// The box of a layer in document pixels: four corners.
type Quad = [[f32; 2]; 4];

/// Layers being dragged: as they were, how far they are now, and whether they are copies made
/// for this drag.
pub(crate) struct Moving {
    before: Vec<Layer>,
    by: (i32, i32),
    copies: bool,
}

/// How faint a pixel still counts as a part of its layer for the pointer.
const SEEN: u8 = 26;

/// Whether there is something of the layer at `p` (document pixels). Effects and corrections
/// cover everything and are never "under the pointer".
fn hit(l: &Layer, p: [f32; 2]) -> bool {
    let at = |m: &gc_core::Mask| {
        let (x, y) = (p[0].floor(), p[1].floor());
        x < 0.0
            || y < 0.0
            || x >= m.width as f32
            || y >= m.height as f32
            || m.get(x as u32, y as u32) >= SEEN
    };
    if l.mask.as_ref().is_some_and(|m| !at(m)) {
        return false;
    }
    match &l.kind {
        LayerKind::Image(im) => {
            let (x, y) = (p[0].floor() - im.x as f32, p[1].floor() - im.y as f32);
            x >= 0.0
                && y >= 0.0
                && x < im.image.width() as f32
                && y < im.image.height() as f32
                && im.image.get_pixel(x as u32, y as u32)[3] >= SEEN
        }
        LayerKind::Text(t) => in_polygon(&gc_algos::typeset::corners(t), p),
        LayerKind::Path(path) => {
            let line = path.polyline();
            if path.fill.is_some() && path.closed && in_polygon(&line, p) {
                return true;
            }
            // A thin line is hard to hit exactly.
            let r = (path.width / 2.0).max(4.0);
            let ends = path.closed.then(|| [*line.last().unwrap_or(&p), line[0]]);
            path.stroke.is_some()
                && line
                    .windows(2)
                    .map(|w| [w[0], w[1]])
                    .chain(ends)
                    .any(|[a, b]| distance(a, b, p) <= r)
        }
        _ => false,
    }
}

fn distance(a: [f32; 2], b: [f32; 2], p: [f32; 2]) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len = dx * dx + dy * dy;
    let t = if len > 0.0 {
        (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (a[0] + dx * t - p[0]).hypot(a[1] + dy * t - p[1])
}

fn movable(l: &Layer) -> bool {
    matches!(
        l.kind,
        LayerKind::Image(_) | LayerKind::Text(_) | LayerKind::Path(_)
    )
}

impl DocTab {
    /// The pictures, texts and shapes seen at a place, the topmost first (hidden and locked
    /// ones are passed through).
    pub fn layers_at(&self, p: [f32; 2]) -> Vec<LayerId> {
        fn go(ls: &[Layer], p: [f32; 2], out: &mut Vec<LayerId>) {
            for l in ls.iter().rev().filter(|l| l.visible && !l.locked) {
                if let LayerKind::Group { children, .. } = &l.kind {
                    go(children, p, out);
                } else if l.opacity > 0.0 && hit(l, p) {
                    out.push(l.id);
                }
            }
        }
        let mut out = Vec::new();
        go(&self.doc.layers, p, &mut out);
        out
    }

    /// Start dragging the selected layers (a group — what is in it); with `copy` (the word added
    /// to the names) — their copies. `false` — there is nothing to drag, or it is locked.
    pub fn begin_move(&mut self, copy: Option<&str>) -> bool {
        self.commit_edit();
        let mut ids = Vec::new();
        for id in self.targets() {
            if self.check_locked(id) {
                return false;
            }
            let Some(l) = self.doc.find(id) else { continue };
            match &l.kind {
                LayerKind::Group { .. } => l.walk(&mut |x| {
                    if movable(x) {
                        ids.push(x.id);
                    }
                }),
                LayerKind::Effect(_) => ids.push(id),
                _ if movable(l) => ids.push(id),
                _ => {}
            }
        }
        if ids.is_empty() {
            return false;
        }
        if let Some(word) = copy {
            self.duplicate_targets(word);
            // The copies are selected now: they are what moves.
            return self.begin_move(None) && {
                if let Some(m) = &mut self.moving {
                    m.copies = true;
                }
                true
            };
        }
        self.moving = Some(Moving {
            before: ids
                .into_iter()
                .filter_map(|id| self.doc.find(id).cloned())
                .collect(),
            by: (0, 0),
            copies: false,
        });
        true
    }

    /// The layers being dragged.
    pub fn moving_ids(&self) -> Vec<LayerId> {
        self.moving
            .iter()
            .flat_map(|m| m.before.iter().map(|l| l.id))
            .collect()
    }

    /// The box around what is being dragged, as it was at the start.
    pub fn moving_bounds(
        &self,
        corners: impl Fn(&DocTab, &Layer) -> Option<Quad>,
    ) -> Option<([f32; 2], [f32; 2])> {
        let mut b: Option<([f32; 2], [f32; 2])> = None;
        for l in &self.moving.as_ref()?.before {
            for p in corners(self, l)? {
                let (lo, hi) = b.unwrap_or((p, p));
                b = Some((
                    [lo[0].min(p[0]), lo[1].min(p[1])],
                    [hi[0].max(p[0]), hi[1].max(p[1])],
                ));
            }
        }
        b
    }

    /// Put the dragged layers `dx`, `dy` pixels from where they were.
    pub fn move_to(&mut self, dx: i32, dy: i32) {
        let (w, h) = (self.doc.width, self.doc.height);
        let Some(m) = &mut self.moving else { return };
        if m.by == (dx, dy) {
            return;
        }
        m.by = (dx, dy);
        for l in &m.before {
            let mut now = l.clone();
            move_layer(&mut now, dx, dy, w, h);
            if let Some(slot) = self.doc.find_mut(l.id) {
                *slot = now;
            }
        }
        self.changed();
    }

    /// The drag is over: one history step (a copy — one step with its making).
    pub fn end_move(&mut self) {
        let Some(m) = self.moving.take() else { return };
        if m.by == (0, 0) {
            return;
        }
        let label = match &m.before[..] {
            [l] => match l.kind {
                LayerKind::Image(_) => "Move image",
                LayerKind::Text(_) => "Move text",
                LayerKind::Path(_) => "Move path",
                _ => "Move effect",
            },
            _ => "Move layers",
        };
        let mut cmds: Vec<Box<dyn Command>> = m
            .before
            .into_iter()
            .map(|l| Box::new(ReplaceLayer::new(l, label)) as Box<dyn Command>)
            .collect();
        let cmd = if cmds.len() == 1 {
            cmds.remove(0)
        } else {
            Box::new(Batch {
                label: label.into(),
                cmds,
            })
        };
        if m.copies {
            self.history.attach(cmd);
        } else {
            self.history.record(cmd);
        }
    }

    /// Move the outline of the selection (not what is selected).
    pub fn move_selection(&mut self, by: [f32; 2]) {
        if by != [0.0; 2]
            && let Some(s) = &self.selection
        {
            self.selection = Some(s.moved(by[0], by[1]));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::selection::{Selection, Shape};
    use gc_core::{Document, Image};

    /// Two pictures 20×20 at (10, 10) and (20, 20); the second is on top, its left half clear.
    fn two() -> (DocTab, LayerId, LayerId) {
        let mut t = DocTab::new(Document::new(Image::new(100, 80)), "t");
        let full = Image::from_pixel(20, 20, image::Rgba([200, 30, 30, 255]));
        let half = Image::from_fn(20, 20, |x, _| {
            image::Rgba([30, 200, 30, if x < 10 { 0 } else { 255 }])
        });
        let a = t.place_image(full, "a");
        let b = t.place_image(half, "b");
        for (id, x) in [(a, 10), (b, 20)] {
            if let Some(LayerKind::Image(im)) = t.doc.find_mut(id).map(|l| &mut l.kind) {
                (im.x, im.y) = (x, x);
            }
        }
        (t, a, b)
    }

    fn at(t: &DocTab, id: LayerId) -> (i32, i32) {
        match &t.doc.find(id).unwrap().kind {
            LayerKind::Image(im) => (im.x, im.y),
            _ => panic!("a picture"),
        }
    }

    #[test]
    fn the_pointer_finds_what_is_seen_there() {
        let (mut t, a, b) = two();
        assert_eq!(t.layers_at([12.0, 12.0]), [a]);
        // Over the clear half of the upper one is the lower one.
        assert_eq!(t.layers_at([25.0, 25.0]), [a]);
        assert_eq!(t.layers_at([35.0, 35.0]), [b]);
        assert!(t.layers_at([70.0, 70.0]).is_empty());
        // Effects cover everything and are not picked; a hidden or locked layer is not either.
        t.add_effect("atkinson");
        assert_eq!(t.layers_at([35.0, 35.0]), [b]);
        t.set_visible(b, false);
        assert!(t.layers_at([35.0, 35.0]).is_empty());
    }

    #[test]
    fn dragging_several_layers_is_one_step() {
        let (mut t, a, b) = two();
        t.select_only(a);
        t.toggle_selected(b);
        let n = t.history.labels().len();
        assert!(t.begin_move(None));
        for x in 1..=9 {
            t.move_to(x, -x);
        }
        t.end_move();
        assert_eq!((at(&t, a), at(&t, b)), ((19, 1), (29, 11)));
        assert_eq!(t.history.labels()[n..], ["Move layers"]);
        t.undo();
        assert_eq!((at(&t, a), at(&t, b)), ((10, 10), (20, 20)));
        // Back to where it was: no step.
        let n = t.history.labels().len();
        t.begin_move(None);
        t.move_to(4, 4);
        t.move_to(0, 0);
        t.end_move();
        assert_eq!(t.history.labels().len(), n);
        assert_eq!(at(&t, a), (10, 10));
    }

    #[test]
    fn a_dragged_copy_is_one_step_and_a_group_moves_whole() {
        let (mut t, a, b) = two();
        t.select_only(a);
        assert!(t.begin_move(Some("copy")));
        t.move_to(30, 0);
        t.end_move();
        let copy = t.selected.unwrap();
        assert_ne!(copy, a);
        assert_eq!((at(&t, a), at(&t, copy)), ((10, 10), (40, 10)));
        t.undo();
        assert!(t.doc.find(copy).is_none(), "the copy goes with its move");
        t.select_only(a);
        t.toggle_selected(b);
        t.group_targets("g");
        assert!(t.begin_move(None));
        t.move_to(5, 6);
        t.end_move();
        assert_eq!((at(&t, a), at(&t, b)), ((15, 16), (25, 26)));
        t.toggle_lock();
        assert!(!t.begin_move(None), "locked");
    }

    #[test]
    fn a_selection_moves_without_its_pixels() {
        let (mut t, ..) = two();
        let rect = Shape::Rect {
            a: [10.0, 10.0],
            b: [30.0, 20.0],
        };
        for sel in [
            Selection::new(rect.clone(), 0.0),
            // The same as pixels.
            {
                let m = Selection::new(rect, 0.0).mask(100, 80);
                let area = crate::selection::PixelArea::new(100, 80, m.data.to_vec());
                Selection::new(Shape::Pixels(std::sync::Arc::new(area)), 0.0)
            },
        ] {
            assert!(sel.contains([15.0, 15.0]) && !sel.contains([5.0, 15.0]));
            t.selection = Some(sel);
            t.move_selection([-15.0, 40.0]);
            let s = t.selection.clone().unwrap();
            assert!(s.contains([14.0, 55.0]) && s.contains([1.0, 51.0]));
            assert!(!s.contains([16.0, 55.0]) && !s.contains([15.0, 15.0]));
            let sum = s.mask(100, 80).data.iter().map(|&v| v as u32).sum::<u32>() / 255;
            assert_eq!(sum, 150, "what went past the edge is cut");
        }
    }
}
