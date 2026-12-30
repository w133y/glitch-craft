//! App state without UI: documents, selection, layer actions through history, opening/saving.
use crate::around::{Around, AroundStep, Mail, PenDraft};
use crate::canvas::View;
use crate::mask_paint::{Brush, Stroke};
use crate::selection::Selection;
use gc_core::history::{AddLayer, Command, History, MaskPatch, MoveLayer, ReplaceLayer};
use gc_core::{
    Adjustments, Document, EffectInstance, Layer, LayerId, LayerKind, doc::reassign_ids, project,
};
use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

pub const HISTORY_LIMIT: usize = 100;

/// The translation key for a history step label ("Add layer" → "hist-add-layer").
pub fn history_key(label: &str) -> String {
    format!("hist-{}", label.to_lowercase().replace(' ', "-"))
}

/// A series of changes to one layer (e.g. dragging a slider) as one history step.
#[derive(Default)]
pub struct EditSession {
    snapshot: Option<Layer>,
    label: &'static str,
}

impl EditSession {
    pub fn is_open(&self) -> bool {
        self.snapshot.is_some()
    }
}

pub struct DocTab {
    /// A process-unique tab id.
    pub uid: u64,
    pub doc: Document,
    pub history: History,
    /// The `.gcraft` project file, if saved/opened.
    pub path: Option<PathBuf>,
    pub title: String,
    pub dirty: bool,
    /// The primary selected layer (its properties are shown).
    pub selected: Option<LayerId>,
    /// Additionally selected layers (Ctrl / Shift); without `selected`.
    pub extra: BTreeSet<LayerId>,
    /// Collapsed groups in the layer panel.
    pub collapsed: HashSet<LayerId>,
    /// The translation key of an explanation for the status bar (e.g. "layer locked").
    pub notice: Option<&'static str>,
    pub view: View,
    /// Incremented on every document change (for background rendering).
    pub generation: u64,
    /// Incremented when the source changes (a video frame).
    pub source_gen: u64,
    /// How many times `generation` grew only from a playback frame (animation, video), not
    /// from an edit: the difference is the "edit generation" (see `edits`).
    frames: u64,
    pub edit: EditSession,
    /// The active selection (the area for the next effect / mask).
    pub selection: Option<Selection>,
    /// The path the pen is drawing.
    pub pen: Option<PenDraft>,
    /// The last removed selection (Ctrl+Shift+D brings it back).
    pub last_selection: Option<Selection>,
    /// The selection and the pen draft as of the last look (see [`DocTab::observe`]), the
    /// number of history steps then, and where undo leaves the state to restore.
    seen: Arc<Around>,
    seen_steps: u64,
    mail: Mail,
    /// A mask brush stroke in progress: (layer, stroke, mask created by this stroke — a snapshot of the layer without it).
    stroke: Option<(LayerId, Stroke, Option<Layer>)>,
    /// An eraser stroke on a picture layer's own pixels.
    pixel: Option<crate::edit_ops::PixelStroke>,
    /// A stroke of Dodge, Burn or Liquify, and what Liquify has done so far.
    pub(crate) retouch: Option<crate::retouch::Retouch>,
    pub(crate) warped: Vec<crate::retouch::Warped>,
    pub(crate) warp_seen: std::cell::Cell<Option<crate::retouch::WarpSeen>>,
    /// Layers being dragged with the Move tool.
    pub(crate) moving: Option<crate::moving::Moving>,
    /// Where the last brush stroke ended: a click with Shift goes straight from there.
    pub last_dab: Option<[f32; 2]>,
    /// A brush or pencil stroke in colour.
    pub(crate) paint: Option<crate::paint::PaintStroke>,
    /// The last stroke, shown over the picture until the render with it arrives.
    pub(crate) paint_overlay: Option<crate::paint::PaintOverlay>,
    /// The last picture or effect selected: the pencil follows its big pixels (`None` — the
    /// document's own picture).
    pub pencil_from: Option<gc_core::LayerId>,
    /// Layers the brush, the pencil or "New empty layer" made: selecting them keeps the grid
    /// the pencil follows.
    pub(crate) paint_made: std::collections::HashSet<gc_core::LayerId>,
    /// A video source: `doc.source` is the current frame.
    pub video: Option<crate::video::VideoTab>,
    /// A reduced playback frame (proxy) that replaces `doc.source` in rendering.
    pub proxy: Option<std::sync::Arc<gc_core::Image>>,
    /// Photo animation playback.
    pub anim: crate::anim::AnimPlayer,
}

impl DocTab {
    pub fn new(doc: Document, title: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            uid: NEXT.fetch_add(1, Ordering::Relaxed),
            doc,
            history: History::new(HISTORY_LIMIT),
            path: None,
            title: title.into(),
            dirty: false,
            selected: None,
            extra: BTreeSet::new(),
            collapsed: HashSet::new(),
            notice: None,
            view: View::default(),
            generation: 1,
            source_gen: 1,
            frames: 0,
            edit: EditSession::default(),
            selection: None,
            pen: None,
            last_selection: None,
            seen: Default::default(),
            seen_steps: 0,
            mail: Default::default(),
            stroke: None,
            pixel: None,
            retouch: None,
            warped: Vec::new(),
            warp_seen: Default::default(),
            moving: None,
            last_dab: None,
            paint: None,
            paint_overlay: None,
            pencil_from: None,
            paint_made: Default::default(),
            video: None,
            proxy: None,
            anim: Default::default(),
        }
    }

    /// Mark the document as modified.
    pub fn changed(&mut self) {
        self.dirty = true;
        self.generation += 1;
    }

    /// The generation without playback frame changes: it grows only from document edits. The try-on
    /// is tied to it, so playback does not cancel it.
    pub fn edits(&self) -> u64 {
        self.generation - self.frames
    }

    /// A different frame is shown (animation or video): re-render, but this is not an edit.
    fn new_frame(&mut self) {
        self.generation += 1;
        self.frames += 1;
    }

    /// The next photo animation playback frame.
    pub fn advance_anim(&mut self, k: u32) {
        if self.anim.frame != k {
            self.anim.frame = k;
            self.new_frame();
        }
    }

    /// A new video frame as the document source.
    pub fn set_video_frame(&mut self, img: impl Into<gc_core::Shared<gc_core::Image>>) {
        self.set_source(img);
        self.frames += 1;
    }

    /// The source changed (a video frame): re-render without the "unsaved" mark.
    /// A photo with animated layers (animation is not applied in video).
    pub fn is_animated(&self) -> bool {
        self.video.is_none() && gc_algos::anim::is_animated(&self.doc)
    }

    /// The document at the current animation frame (without animation — the document itself).
    pub fn doc_now(&self) -> Document {
        let mut d = self.doc.clone();
        if self.is_animated() {
            gc_algos::anim::apply_frame(&mut d.layers, d.anim, self.anim.frame);
        }
        d
    }

    /// Show animation frame `k`.
    pub fn seek_anim(&mut self, k: u32) {
        let a = self.doc.anim;
        let before = self.anim.frame;
        self.anim.seek(&a, k);
        if self.anim.frame != before {
            self.new_frame();
        }
    }

    /// Change the duration / frame rate (a history step).
    pub fn set_animation(&mut self, a: gc_core::Animation) -> bool {
        if a == self.doc.anim {
            return false;
        }
        let ok = self.push(Box::new(gc_core::history::SetAnimation(a)));
        let k = self.anim.frame % self.doc.anim.frames();
        self.seek_anim(k);
        ok
    }

    pub fn set_source(&mut self, img: impl Into<gc_core::Shared<gc_core::Image>>) {
        self.doc.source = img.into();
        self.proxy = None;
        self.generation += 1;
        self.source_gen += 1;
    }

    /// Show a reduced playback frame (the document source stays the previous one).
    pub fn set_proxy(&mut self, img: std::sync::Arc<gc_core::Image>) {
        self.proxy = Some(img);
        self.new_frame();
        self.source_gen += 1;
    }

    pub(crate) fn fix_selection(&mut self) {
        // The selected layer is gone (deleted / never existed) — select the top one.
        if self.selected.is_none_or(|id| self.doc.find(id).is_none()) {
            self.selected = self.doc.layers.last().map(|l| l.id);
        }
        let (doc, sel) = (&self.doc, self.selected);
        self.extra
            .retain(|&id| Some(id) != sel && doc.find(id).is_some());
    }

    /// Run a command, recording it in history.
    pub fn push(&mut self, cmd: Box<dyn Command>) -> bool {
        self.commit_edit();
        let ok = self.history.push(cmd, &mut self.doc).is_ok();
        if ok {
            self.changed();
            self.fix_selection();
        }
        ok
    }

    /// A change of the selection or of the pen draft since the last look becomes a history step.
    /// One that came with a change of the document (an effect took the selection as its mask)
    /// joins that step. Called when the mouse is up: a drag is one step.
    pub fn observe(&mut self) {
        let steps = self.history.records();
        if !self.seen.is(&self.pen, &self.selection) {
            let now = Arc::new(Around {
                pen: self.pen.clone(),
                selection: self.selection.clone(),
            });
            if let (Some(old), None) = (&self.seen.selection, &now.selection) {
                self.last_selection = Some(old.clone());
            }
            let step = AroundStep::new(self.seen.clone(), now.clone(), self.mail.clone());
            if steps == self.seen_steps {
                self.history.record(Box::new(step));
            } else {
                self.history.attach(Box::new(step));
            }
            self.seen = now;
        }
        self.seen_steps = self.history.records();
    }

    /// Move through the history, and restore the selection and the pen draft of that moment.
    fn travel(&mut self, go: impl FnOnce(&mut History, &mut Document)) {
        self.commit_edit();
        self.observe();
        let dims = (self.doc.width, self.doc.height);
        let src = self.doc.source.clone();
        go(&mut self.history, &mut self.doc);
        if self.history.take_touched() {
            self.paint_overlay = None;
            self.changed();
            self.fix_selection();
            self.refit_if_resized(dims);
            self.source_swapped(&src);
        }
        let mail = self.mail.lock().expect("mail").take();
        if let Some(a) = mail {
            self.pen = a.pen.clone();
            self.selection = a.selection.clone();
        }
        self.seen = Arc::new(Around {
            pen: self.pen.clone(),
            selection: self.selection.clone(),
        });
    }

    pub fn undo(&mut self) {
        self.travel(|h, d| {
            let _ = h.undo(d);
        });
    }

    pub fn redo(&mut self) {
        self.travel(|h, d| {
            let _ = h.redo(d);
        });
    }

    pub fn jump(&mut self, n: usize) {
        self.travel(|h, d| {
            let _ = h.jump(n, d);
        });
    }

    /// The document size changed (a transform / its undo) — fit again.
    fn refit_if_resized(&mut self, before: (u32, u32)) {
        if before != (self.doc.width, self.doc.height) {
            self.view.fit_pending = true;
            self.selection = None;
        }
    }

    /// A history step replaced the photo (a transform, its undo) — update the caches that
    /// depend on it (the original for comparison, the histogram, layer thumbnails).
    pub(crate) fn source_swapped(&mut self, before: &gc_core::Shared<gc_core::Image>) {
        if !gc_core::Shared::ptr_eq(before, &self.doc.source) {
            self.source_gen += 1;
        }
    }

    /// Rotate, flip, crop or resize the document (one history step).
    /// Not available for video: frames come at the original size.
    pub fn transform(&mut self, t: gc_core::transform::Transform, label: &str) -> bool {
        self.transform_chain(&[t], label)
    }

    /// Several transforms in a row as one history step (crop with straighten).
    pub fn transform_chain(&mut self, ts: &[gc_core::transform::Transform], label: &str) -> bool {
        if self.video.is_some() || ts.is_empty() {
            return false;
        }
        self.commit_edit();
        let dims = (self.doc.width, self.doc.height);
        let src = self.doc.source.clone();
        let mut doc = self.doc.transformed(ts[0]);
        for &t in &ts[1..] {
            doc = doc.transformed(t);
        }
        let ok = self.push(Box::new(gc_core::transform::ReplaceDocument {
            doc,
            label: label.into(),
        }));
        if ok {
            self.refit_if_resized(dims);
            self.source_swapped(&src);
            self.view.fit_pending = true;
        }
        ok
    }

    /// "Layer from background": the photo becomes an ordinary image layer at the bottom
    /// (it can be moved, hidden, transformed, aligned), the canvas under it is transparent.
    /// One history step. Not for video (the source is the playing frame) and not when the
    /// background is already transparent.
    pub fn background_to_layer(&mut self, name: &str) -> Option<LayerId> {
        if self.video.is_some() || self.doc.source.pixels().all(|p| p[3] == 0) {
            return None;
        }
        self.commit_edit();
        let src = self.doc.source.clone();
        let mut doc = self.doc.clone();
        let id = doc.alloc_id();
        let layer = Layer::new(
            id,
            name,
            LayerKind::Image(gc_core::ImageLayer {
                image: src.clone(),
                x: 0,
                y: 0,
                frame: None,
                round: 0.0,
            }),
        );
        doc.layers.insert(0, layer);
        doc.source = gc_core::Image::new(doc.width, doc.height).into();
        let ok = self.push(Box::new(gc_core::transform::ReplaceDocument {
            doc,
            label: "Layer from background".into(),
        }));
        if !ok {
            return None;
        }
        self.source_swapped(&src);
        self.selected = Some(id);
        self.extra.clear();
        Some(id)
    }

    /// A new selection: replace the existing one, add to it or subtract from it.
    pub fn set_selection(&mut self, sel: Selection, op: crate::selection::SelOp) {
        let (w, h) = (self.doc.width, self.doc.height);
        self.selection = Selection::combine(self.selection.as_ref(), op, sel, w, h);
    }

    /// Selection bounds (x, y, width, height) in document pixels.
    pub fn selection_bounds(&self) -> Option<(u32, u32, u32, u32)> {
        let m = self
            .selection
            .as_ref()?
            .mask(self.doc.width, self.doc.height);
        let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
        for y in 0..m.height {
            for x in 0..m.width {
                if m.get(x, y) > 127 {
                    (x0, y0) = (x0.min(x), y0.min(y));
                    (x1, y1) = (x1.max(x), y1.max(y));
                }
            }
        }
        (x0 <= x1).then(|| (x0, y0, x1 - x0 + 1, y1 - y0 + 1))
    }

    /// Call before a live change of layer `id` from the UI: the first call of a series remembers the layer's
    /// state before the changes (one snapshot per series, no cloning every frame).
    pub fn begin_edit(&mut self, id: LayerId) {
        self.begin_edit_as(id, "Edit");
    }

    /// Like `begin_edit`, with a custom history step label.
    pub fn begin_edit_as(&mut self, id: LayerId, label: &'static str) {
        if self
            .edit
            .snapshot
            .as_ref()
            .is_some_and(|s| s.id != id || self.edit.label != label)
        {
            self.commit_edit();
        }
        if self.edit.snapshot.is_none() {
            self.edit.snapshot = self.doc.find(id).cloned();
            self.edit.label = label;
        }
        self.changed();
    }

    /// Finish a series of changes: one history step (if the layer really changed).
    pub fn commit_edit(&mut self) {
        self.end_move();
        let Some(before) = self.edit.snapshot.take() else {
            return;
        };
        if self.doc.find(before.id).is_some_and(|now| *now != before) {
            self.history
                .record(Box::new(ReplaceLayer::new(before, self.edit.label)));
        }
    }

    /// The parent group and position for inserting a new layer: above the selected one or at the top.
    /// Above a picture's filter only another `filter` goes; anything else goes above the picture.
    pub(crate) fn insert_point(&self, filter: bool) -> (Option<LayerId>, usize) {
        match self.selected.and_then(|id| self.doc.locate(id)) {
            Some((Some(p), _)) if !filter && self.doc.find(p).is_some_and(|l| !l.is_group()) => {
                let (pp, pi) = self.doc.locate(p).expect("the picture is in the document");
                (pp, pi + 1)
            }
            Some((parent, i)) => (parent, i + 1),
            None => (None, self.doc.layers.len()),
        }
    }

    pub fn add_layer(&mut self, kind: LayerKind, name: &str) -> LayerId {
        self.add_layer_masked(kind, name, None)
    }

    /// A new layer above the selected one (the mask is part of the history command).
    pub fn add_layer_masked(
        &mut self,
        kind: LayerKind,
        name: &str,
        mask: Option<gc_core::Mask>,
    ) -> LayerId {
        let id = self.doc.alloc_id();
        let mut layer = Layer::new(id, name, kind);
        let (parent, index) = self.insert_point(layer.is_filter());
        layer.mask = mask;
        self.push(Box::new(AddLayer::new(parent, index, layer)));
        self.selected = Some(id);
        id
    }

    pub fn add_effect(&mut self, algo_id: &str) -> LayerId {
        self.add_effect_masked(algo_id, None)
    }

    fn add_effect_masked(&mut self, algo_id: &str, mask: Option<gc_core::Mask>) -> LayerId {
        let name = gc_algos::get(algo_id).map_or(algo_id, |e| e.meta().name);
        let mut inst = EffectInstance::new(algo_id);
        inst.params = default_params(algo_id);
        self.add_layer_masked(LayerKind::Effect(Box::new(inst)), name, mask)
    }

    /// Add an effect as a new layer above the selected one (with a selection — only in that area).
    /// Existing layers are never replaced; the algorithm changes only explicitly (`replace_algorithm`).
    pub fn apply_effect(&mut self, algo_id: &str) -> LayerId {
        self.apply_addition(&Addition::Effect(algo_id.into()))
    }

    /// Add ready-made layers (a preset) as a group above the selected one; with a selection the group gets a mask.
    pub fn add_group(&mut self, name: &str, layers: Vec<Layer>) -> LayerId {
        self.apply_addition(&Addition::Group {
            name: name.into(),
            layers,
        })
    }

    /// Apply an addition: one history step; the selection becomes a mask and is removed.
    pub fn apply_addition(&mut self, a: &Addition) -> LayerId {
        if let Addition::Style(st) = a {
            let id = self.selected.unwrap_or_default();
            self.set_style(id, Some((**st).clone()));
            return id;
        }
        let layer = make_addition(a, self.selection.as_ref(), &mut self.doc);
        let id = layer.id;
        let (parent, index) = self.insert_point(layer.is_filter());
        self.push(Box::new(AddLayer::new(parent, index, layer)));
        self.selected = Some(id);
        self.selection = None;
        id
    }

    /// A copy of the document with an addition — for a try-on (history and the document do not change).
    pub fn preview_addition(&self, a: &Addition) -> Document {
        let mut doc = self.doc.clone();
        if let Addition::Style(st) = a {
            if let Some(l) = self.selected.and_then(|id| doc.find_mut(id)) {
                l.style = Some(st.clone());
            }
            return doc;
        }
        let layer = make_addition(a, self.selection.as_ref(), &mut doc);
        let (parent, index) = self.insert_point(layer.is_filter());
        let _ = AddLayer::new(parent, index, layer).apply(&mut doc);
        doc
    }

    fn replace_selected(&mut self, label: &str, f: impl FnOnce(&mut Layer, &Document)) -> bool {
        let Some(id) = self.selected else {
            return false;
        };
        if self.check_locked(id) {
            return false;
        }
        let Some(mut layer) = self.doc.find(id).cloned() else {
            return false;
        };
        f(&mut layer, &self.doc);
        self.push(Box::new(ReplaceLayer::new(layer, label)))
    }

    /// The palette of the selected effect layer (one history step).
    pub fn set_effect_palette(&mut self, p: &gc_palette::Palette) -> bool {
        let is_effect = self
            .selected
            .and_then(|id| self.doc.find(id))
            .is_some_and(|l| matches!(l.kind, LayerKind::Effect(_)));
        is_effect
            && self.replace_selected("Palette", |l, _| {
                if let LayerKind::Effect(e) = &mut l.kind {
                    e.palette = p.clone();
                }
            })
    }

    /// A mask for the selected layer from the current selection.
    pub fn mask_from_selection(&mut self) {
        let Some(sel) = self.selection.clone() else {
            return;
        };
        if self.replace_selected("Mask", |l, d| l.mask = Some(sel.mask(d.width, d.height))) {
            self.selection = None;
        }
    }

    pub fn invert_mask(&mut self) {
        let has = self
            .selected
            .and_then(|id| self.doc.find(id))
            .is_some_and(|l| l.mask.is_some());
        if has {
            self.replace_selected("Invert mask", |l, _| {
                if let Some(m) = &mut l.mask {
                    m.data.iter_mut().for_each(|v| *v = 255 - *v);
                }
            });
        }
    }

    pub fn remove_mask(&mut self) {
        let has = self
            .selected
            .and_then(|id| self.doc.find(id))
            .is_some_and(|l| l.mask.is_some());
        if has {
            self.replace_selected("Delete mask", |l, _| l.mask = None);
        }
    }

    /// Start a stroke on the selected layer's mask: `reveal` — brush (show the effect), otherwise eraser.
    /// A layer without a mask gets a new one: for the brush — empty (the effect only where painted), for the eraser — full.
    pub fn begin_stroke(&mut self, reveal: bool, brush: Brush) -> bool {
        self.commit_edit();
        self.end_stroke();
        let Some(id) = self.selected else {
            return false;
        };
        if self.check_locked(id) {
            return false;
        }
        // The eraser on a picture takes its pixels away (a mask hides anything else).
        if !reveal && let Some(ps) = self.begin_pixel_stroke(brush) {
            self.pixel = Some(ps);
            return true;
        }
        let (w, h) = (self.doc.width, self.doc.height);
        let Some(layer) = self.doc.find_mut(id) else {
            return false;
        };
        let created = if layer.mask.is_none() {
            let snapshot = layer.clone();
            layer.mask = Some(gc_core::Mask::filled(w, h, if reveal { 0 } else { 255 }));
            Some(snapshot)
        } else {
            None
        };
        let mask = layer.mask.as_ref().expect("mask");
        let clip = self.selection.as_ref().map(|s| s.mask(w, h));
        let stroke = Stroke::new(mask, if reveal { 255 } else { 0 }, brush).with_clip(clip);
        self.stroke = Some((id, stroke, created));
        self.changed();
        true
    }

    pub fn stroke_to(&mut self, p: [f32; 2]) {
        if let Some(mut ps) = self.pixel.take() {
            self.pixel_stroke_to(&mut ps, p);
            self.pixel = Some(ps);
            return;
        }
        let Some((id, stroke, _)) = &mut self.stroke else {
            return;
        };
        if let Some(m) = self.doc.find_mut(*id).and_then(|l| l.mask.as_mut()) {
            stroke.to(m, p);
            self.changed();
        }
    }

    pub fn stroking(&self) -> bool {
        self.stroke.is_some()
            || self.pixel.is_some()
            || self.paint.is_some()
            || self.retouch.is_some()
    }

    /// Finish a stroke: one history step.
    pub fn end_stroke(&mut self) {
        self.end_paint();
        self.end_retouch();
        if let Some(ps) = self.pixel.take() {
            self.end_pixel_stroke(ps);
        }
        let Some((id, stroke, created)) = self.stroke.take() else {
            return;
        };
        if let Some(before_layer) = created {
            self.history
                .record(Box::new(ReplaceLayer::new(before_layer, "Paint mask")));
        } else if let Some(after) = self.doc.find(id).and_then(|l| l.mask.as_ref()) {
            let patch = MaskPatch::diff(id, &stroke.before, after);
            if !patch.tiles.is_empty() {
                self.history.record(Box::new(patch));
            }
        }
    }

    pub fn add_adjustment(&mut self, name: &str) -> LayerId {
        self.add_layer(LayerKind::Adjustment(Adjustments::default()), name)
    }

    /// The lens tool: an adjustment layer with a ready blend (one history step).
    pub fn add_lens_tool(&mut self, tool: crate::ui::falloff::LensTool, name: &str) -> LayerId {
        let (adj, falloff) = tool.layer();
        let id = self.doc.alloc_id();
        let (parent, index) = self.insert_point(true);
        let mut layer = Layer::new(id, name, LayerKind::Adjustment(adj));
        layer.falloff = Some(falloff);
        self.push(Box::new(AddLayer::new(parent, index, layer)));
        self.selected = Some(id);
        id
    }

    /// Raise (`up = true`) or lower the selected layer among its siblings.
    pub fn move_selected(&mut self, up: bool) {
        let Some(id) = self.selected else { return };
        if self.check_locked(id) {
            return;
        }
        let Some((parent, index)) = self.doc.locate(id) else {
            return;
        };
        let len = match parent {
            None => self.doc.layers.len(),
            Some(p) => self
                .doc
                .find(p)
                .and_then(|l| l.children())
                .map_or(0, |c| c.len()),
        };
        let to = if up { index + 1 } else { index.wrapping_sub(1) };
        if to < len {
            self.push(Box::new(MoveLayer::new(id, parent, to)));
        }
    }

    /// Replace the algorithm of the selected effect layer (parameters — the new algorithm's defaults).
    pub fn replace_algorithm(&mut self, algo_id: &str) {
        let Some(id) = self.selected else { return };
        if self.check_locked(id) {
            return;
        }
        let Some(mut layer) = self.doc.find(id).cloned() else {
            return;
        };
        let LayerKind::Effect(e) = &mut layer.kind else {
            return;
        };
        let old_name = gc_algos::get(&e.algo_id).map(|x| x.meta().name);
        let new_name = gc_algos::get(algo_id).map_or(algo_id, |x| x.meta().name);
        if old_name == Some(layer.name.as_str()) {
            layer.name = new_name.into();
        }
        e.algo_id = algo_id.into();
        e.params = default_params(algo_id);
        self.push(Box::new(ReplaceLayer::new(layer, "Replace algo")));
    }
}

/// A full set of effect parameters with default values.
pub fn default_params(algo_id: &str) -> gc_core::params::ParamMap {
    gc_algos::get(algo_id).map_or_else(Default::default, |e| {
        gc_core::params::sanitize(e.meta().controls, &Default::default())
    })
}

#[derive(Debug)]
pub struct OpenError(pub String);

/// Open an image or a `.gcraft` project. Returns the tab and warnings.
/// What the effect / preset gallery adds.
#[derive(Clone, Debug, PartialEq)]
pub enum Addition {
    Effect(String),
    /// A ready layer (an own effect from the resources folder).
    Layer(Box<Layer>),
    Group {
        name: String,
        layers: Vec<Layer>,
    },
    /// A style for the selected layer (not a new layer).
    Style(Box<gc_core::LayerStyle>),
}

/// The addition layer with new ids in `doc` and a mask from the selection.
fn make_addition(a: &Addition, selection: Option<&Selection>, doc: &mut Document) -> Layer {
    let mut layer = match a {
        Addition::Effect(algo) => {
            let id = doc.alloc_id();
            let name = gc_algos::get(algo).map_or(algo.as_str(), |e| e.meta().name);
            let mut inst = EffectInstance::new(algo);
            inst.params = default_params(algo);
            Layer::new(id, name, LayerKind::Effect(Box::new(inst)))
        }
        Addition::Layer(l) => {
            let mut layers = vec![(**l).clone()];
            let mut next = doc.next_id;
            reassign_ids(&mut layers, &mut || {
                next += 1;
                next - 1
            });
            doc.next_id = next;
            layers.remove(0)
        }
        Addition::Group { name, layers } => {
            let mut layers = layers.clone();
            let mut next = doc.next_id;
            reassign_ids(&mut layers, &mut || {
                next += 1;
                next - 1
            });
            doc.next_id = next;
            let id = doc.alloc_id();
            Layer::new(
                id,
                name,
                LayerKind::Group {
                    children: layers,
                    isolated: false,
                },
            )
        }
        Addition::Style(_) => unreachable!("a style is applied to the selected layer"),
    };
    layer.mask = selection.map(|s| s.mask(doc.width, doc.height));
    layer
}

pub fn open_path(path: &Path) -> Result<(DocTab, Vec<String>), OpenError> {
    let title = path
        .file_name()
        .map_or_else(|| "untitled".into(), |n| n.to_string_lossy().to_string());
    let is_project = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("gcraft"));
    if is_project {
        let f = std::fs::File::open(path).map_err(|e| OpenError(e.to_string()))?;
        let (mut doc, mut warnings) =
            project::load(std::io::BufReader::new(f)).map_err(|e| OpenError(e.to_string()))?;
        warnings.extend(gc_algos::sanitize_layers(&mut doc.layers));
        let mut tab = DocTab::new(doc, &title);
        tab.path = Some(path.to_path_buf());
        tab.selected = tab.doc.layers.last().map(|l| l.id);
        Ok((tab, warnings))
    } else if gc_core::psd::is_psd_path(path) || gc_core::ora::is_ora_path(path) {
        // A Photoshop or OpenRaster document opens with its layers; saving makes a .gcraft
        // project of it.
        let (mut doc, mut warnings) = if gc_core::ora::is_ora_path(path) {
            gc_core::ora::open(path).map_err(|e| OpenError(e.to_string()))?
        } else {
            gc_core::psd::open(path).map_err(|e| OpenError(e.to_string()))?
        };
        warnings.extend(gc_algos::sanitize_layers(&mut doc.layers));
        let mut tab = DocTab::new(doc, &title);
        tab.selected = tab.doc.layers.last().map(|l| l.id);
        Ok((tab, warnings))
    } else {
        let img = image::open(path)
            .map_err(|e| OpenError(e.to_string()))?
            .to_rgba8();
        Ok((DocTab::new(Document::new(img), &title), Vec::new()))
    }
}

pub fn save_project(tab: &mut DocTab, path: &Path) -> Result<(), String> {
    tab.commit_edit();
    let f = std::fs::File::create(path).map_err(|e| e.to_string())?;
    project::save(&tab.doc, std::io::BufWriter::new(f)).map_err(|e| e.to_string())?;
    tab.path = Some(path.to_path_buf());
    tab.title = path
        .file_name()
        .map_or_else(|| tab.title.clone(), |n| n.to_string_lossy().to_string());
    tab.dirty = false;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gc_core::Image;

    fn tab() -> DocTab {
        DocTab::new(Document::new(Image::new(8, 8)), "t")
    }

    #[test]
    fn background_becomes_a_layer_with_the_same_picture_and_undoes() {
        let photo = Image::from_fn(16, 10, |x, y| {
            image::Rgba([x as u8 * 15, y as u8 * 20, 90, 255])
        });
        let mut t = DocTab::new(Document::new(photo.clone()), "t");
        t.add_effect("atkinson");
        let render = |t: &DocTab| gc_algos::Renderer::new(0).render(&t.doc).image;
        let before = render(&t);
        let id = t.background_to_layer("Photo").expect("converted");
        assert_eq!(t.selected, Some(id));
        assert_eq!(t.doc.layers.len(), 2);
        match &t.doc.layers[0].kind {
            LayerKind::Image(im) => assert_eq!((im.x, im.y, &*im.image), (0, 0, &photo)),
            _ => panic!("the bottom layer is the photo"),
        }
        assert!(t.doc.source.pixels().all(|p| p[3] == 0));
        assert_eq!(render(&t), before, "the picture does not change");
        // Already transparent: nothing to convert.
        assert!(t.background_to_layer("Photo").is_none());
        t.undo();
        assert_eq!(t.doc.layers.len(), 1);
        assert_eq!(*t.doc.source, photo);
    }

    #[test]
    fn layer_actions_and_undo() {
        let mut t = tab();
        let a = t.add_effect("atkinson");
        let b = t.add_adjustment("adj");
        assert_eq!(
            t.doc.layers.iter().map(|l| l.id).collect::<Vec<_>>(),
            [a, b]
        );
        assert_eq!(t.doc.layers[0].name, "Atkinson");
        t.selected = Some(a);
        t.move_selected(true);
        assert_eq!(t.doc.layers[1].id, a);
        t.duplicate_targets("copy");
        assert_eq!(t.doc.layers.len(), 3);
        assert_eq!(t.doc.layers[2].name, "Atkinson copy");
        let dup = t.selected.unwrap();
        assert!(dup != a && dup != b);
        t.group_targets("G");
        assert_eq!(t.doc.layers[2].children().unwrap()[0].id, dup);
        t.delete_targets();
        assert_eq!(t.doc.layers.len(), 2);
        assert!(t.selected.is_some());
        let labels = t.history.labels();
        assert_eq!(labels.len(), 6, "{labels:?}");
        for _ in 0..6 {
            t.undo();
        }
        assert!(t.doc.layers.is_empty());
        for _ in 0..6 {
            t.redo();
        }
        assert_eq!(t.doc.layers.len(), 2);
    }

    #[test]
    fn edit_session_merges_drag_into_one_step() {
        let mut t = tab();
        let id = t.add_effect("atkinson");
        let steps = t.history.position();
        for i in 0..10 {
            t.begin_edit(id);
            t.doc.find_mut(id).unwrap().opacity = i as f32 / 10.0;
        }
        assert!(t.edit.is_open());
        t.commit_edit();
        assert_eq!(t.history.position(), steps + 1);
        assert_eq!(t.history.labels().last().unwrap(), "Edit");
        t.undo();
        assert_eq!(t.doc.find(id).unwrap().opacity, 1.0);
        // A change returned to its original state does not create a step.
        t.begin_edit(id);
        t.commit_edit();
        assert_eq!(t.history.position(), steps);
    }

    #[test]
    fn replace_algorithm_keeps_custom_names() {
        let mut t = tab();
        let id = t.add_effect("atkinson");
        t.replace_algorithm("stucki");
        assert_eq!(t.doc.find(id).unwrap().name, "Stucki");
        t.doc.find_mut(id).unwrap().name = "Mine".into();
        t.replace_algorithm("burkes");
        assert_eq!(t.doc.find(id).unwrap().name, "Mine");
    }

    #[test]
    fn open_save_round_trip_and_errors() {
        let dir = std::env::temp_dir().join(format!("gc-app-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = dir.join("a.png");
        Image::from_pixel(5, 4, image::Rgba([9, 8, 7, 255]))
            .save(&png)
            .unwrap();
        let (mut t, w) = open_path(&png).unwrap();
        assert!(w.is_empty());
        assert_eq!((t.doc.width, t.title.as_str()), (5, "a.png"));
        t.add_effect("bayer-matrix");
        assert!(t.dirty);
        let proj = dir.join("a.gcraft");
        save_project(&mut t, &proj).unwrap();
        assert!(!t.dirty);
        let (back, _) = open_path(&proj).unwrap();
        assert_eq!(back.doc, t.doc);
        let bad = dir.join("bad.png");
        std::fs::write(&bad, b"not an image").unwrap();
        assert!(open_path(&bad).is_err());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn selection_applies_effect_to_area_and_masks_undo() {
        use crate::selection::{Selection, Shape};
        let mut t = DocTab::new(Document::new(Image::new(40, 30)), "t");
        t.selection = Some(Selection::new(
            Shape::Rect {
                a: [0.0, 0.0],
                b: [20.0, 30.0],
            },
            0.0,
        ));
        t.apply_effect("atkinson");
        assert!(t.selection.is_none());
        let id = t.selected.unwrap();
        // The mask survives undo/redo of adding a layer.
        t.undo();
        t.redo();
        assert!(t.doc.find(id).unwrap().mask.is_some());
        let m = t.doc.find(id).unwrap().mask.clone().unwrap();
        assert_eq!((m.get(5, 5), m.get(30, 5)), (255, 0));
        // The next effect without a selection — a new layer without a mask; the first one does not change.
        let second = t.apply_effect("bayer-matrix");
        assert_eq!(t.doc.layers.len(), 2);
        assert!(t.doc.find(second).unwrap().mask.is_none());
        assert!(t.doc.find(id).unwrap().mask.is_some());
        t.selected = Some(id);
        t.invert_mask();
        assert_eq!(t.doc.find(id).unwrap().mask.as_ref().unwrap().get(5, 5), 0);
        t.undo();
        assert_eq!(
            t.doc.find(id).unwrap().mask.as_ref().unwrap().get(5, 5),
            255
        );
        t.remove_mask();
        assert!(t.doc.find(id).unwrap().mask.is_none());
        t.undo();
        assert!(t.doc.find(id).unwrap().mask.is_some());
    }

    #[test]
    fn strokes_are_single_history_steps() {
        let mut t = DocTab::new(Document::new(Image::new(64, 64)), "t");
        let id = t.add_effect("atkinson");
        let steps = t.history.position();
        let b = Brush {
            radius: 4.0,
            hardness: 1.0,
            flow: 1.0,
        };
        // The first brush stroke creates an empty mask and paints.
        assert!(t.begin_stroke(true, b));
        for x in 5..30 {
            t.stroke_to([x as f32, 10.0]);
        }
        t.end_stroke();
        assert_eq!(t.history.position(), steps + 1);
        let m = t.doc.find(id).unwrap().mask.clone().unwrap();
        assert_eq!((m.get(10, 10), m.get(50, 50)), (255, 0));
        // The second stroke with the eraser — MaskPatch.
        t.begin_stroke(false, b);
        t.stroke_to([10.0, 10.0]);
        t.end_stroke();
        assert_eq!(t.history.position(), steps + 2);
        assert_eq!(
            t.doc.find(id).unwrap().mask.as_ref().unwrap().get(10, 10),
            0
        );
        t.undo();
        assert_eq!(
            t.doc.find(id).unwrap().mask.as_ref().unwrap().get(10, 10),
            255
        );
        t.undo();
        assert!(t.doc.find(id).unwrap().mask.is_none());
    }

    #[test]
    fn preset_group_gets_fresh_ids_and_selection_mask() {
        use crate::selection::{Selection, Shape};
        let mut t = tab();
        let a = t.add_effect("atkinson");
        let layers = vec![t.doc.find(a).unwrap().clone()];
        t.selection = Some(Selection::new(
            Shape::Ellipse {
                a: [0.0, 0.0],
                b: [8.0, 8.0],
            },
            0.0,
        ));
        let g = t.add_group("Preset", layers);
        let group = t.doc.find(g).unwrap();
        assert!(group.mask.is_some());
        assert_ne!(group.children().unwrap()[0].id, a);
        t.undo();
        assert!(t.doc.find(g).is_none());
    }

    #[test]
    fn transforms_are_single_steps_and_refit() {
        use crate::selection::{Selection, Shape};
        use gc_core::transform::Transform;
        let mut t = DocTab::new(Document::new(Image::new(40, 30)), "t");
        t.add_effect("atkinson");
        let steps = t.history.position();
        t.view.fit_pending = false;
        assert!(t.transform(Transform::Rot90, "Rotate"));
        assert_eq!((t.doc.width, t.doc.height), (30, 40));
        assert!(t.view.fit_pending);
        assert_eq!(t.history.position(), steps + 1);
        t.undo();
        assert_eq!((t.doc.width, t.doc.height), (40, 30));
        assert_eq!(t.doc.layers.len(), 1);
        // Cropping to the selection bounds.
        t.selection = Some(Selection::new(
            Shape::Rect {
                a: [5.0, 4.0],
                b: [25.0, 14.0],
            },
            0.0,
        ));
        let (x, y, w, h) = t.selection_bounds().unwrap();
        assert!(t.transform(Transform::Crop { x, y, w, h }, "Crop"));
        assert_eq!((t.doc.width, t.doc.height), (w, h));
        assert!((19..=21).contains(&w) && (9..=11).contains(&h), "{w}x{h}");
        assert!(t.selection.is_none());
    }

    #[test]
    fn history_keys() {
        assert_eq!(history_key("Add layer"), "hist-add-layer");
        assert_eq!(history_key("Replace algo"), "hist-replace-algo");
        // The names of the steps are translated (they come from many places).
        let steps = "Add layer|Align|Burn|Canvas size|Clear|Clear style|Clipping mask|Crop|Cut|\
            Delete layer|Deselect|Distribute|Dodge|Duplicate|Edit|Edit path|Edit text|Effect area|Erase|Fill|\
            Flatten|Flip|Free transform|Group|Image size|Layer from background|Layer style|\
            Liquify|Merge down|Move effect|Move image|Move layer|Move layers|Move path|\
            Move text|New empty layer|Opacity|Ornament guide|Paint|Paint mask|Pen point|Rasterize|\
            Rename|Reset liquify|Rotate|Rotate by angle|Select|Transform text|Trim|Ungroup";
        for lang in [crate::i18n::Lang::En, crate::i18n::Lang::Uk] {
            let t = crate::i18n::I18n::new(lang);
            for l in steps.split('|') {
                let k = history_key(l);
                assert_ne!(t.tr(&k), k, "{l}");
            }
        }
    }
}
