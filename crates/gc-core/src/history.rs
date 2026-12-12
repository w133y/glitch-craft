//! Undo/redo: commands with `apply`/`revert` and a history with a limit and a jump to any step.
use crate::doc::{DocError, Document, Layer, LayerId, Mask};

pub trait Command: Send {
    fn apply(&mut self, doc: &mut Document) -> Result<(), DocError>;
    fn revert(&mut self, doc: &mut Document) -> Result<(), DocError>;
    fn label(&self) -> String;
}

/// Insert a layer into group `parent` (`None` — the root) at position `index`.
pub struct AddLayer {
    parent: Option<LayerId>,
    index: usize,
    id: LayerId,
    layer: Option<Layer>,
}

impl AddLayer {
    pub fn new(parent: Option<LayerId>, index: usize, layer: Layer) -> Self {
        Self {
            parent,
            index,
            id: layer.id,
            layer: Some(layer),
        }
    }
}

impl Command for AddLayer {
    fn apply(&mut self, doc: &mut Document) -> Result<(), DocError> {
        let layer = self.layer.take().ok_or(DocError::NoLayer(self.id))?;
        doc.insert(self.parent, self.index, layer)
    }
    fn revert(&mut self, doc: &mut Document) -> Result<(), DocError> {
        self.layer = Some(doc.remove(self.id)?.2);
        Ok(())
    }
    fn label(&self) -> String {
        "Add layer".into()
    }
}

pub struct RemoveLayer {
    id: LayerId,
    saved: Option<(Option<LayerId>, usize, Layer)>,
}

impl RemoveLayer {
    pub fn new(id: LayerId) -> Self {
        Self { id, saved: None }
    }
}

impl Command for RemoveLayer {
    fn apply(&mut self, doc: &mut Document) -> Result<(), DocError> {
        self.saved = Some(doc.remove(self.id)?);
        Ok(())
    }
    fn revert(&mut self, doc: &mut Document) -> Result<(), DocError> {
        let (p, i, l) = self.saved.take().ok_or(DocError::NoLayer(self.id))?;
        doc.insert(p, i, l)
    }
    fn label(&self) -> String {
        "Delete layer".into()
    }
}

/// Move a layer into `parent` at `index` (the index is after removing the layer from its old place).
pub struct MoveLayer {
    id: LayerId,
    parent: Option<LayerId>,
    index: usize,
    from: Option<(Option<LayerId>, usize)>,
}

impl MoveLayer {
    pub fn new(id: LayerId, parent: Option<LayerId>, index: usize) -> Self {
        Self {
            id,
            parent,
            index,
            from: None,
        }
    }
}

/// Remove a layer and insert it at the new place; if the target is unreachable (e.g. a group inside
/// itself) — the layer goes back to its old place, and the call returns an error.
fn relocate(
    doc: &mut Document,
    id: LayerId,
    parent: Option<LayerId>,
    index: usize,
) -> Result<(Option<LayerId>, usize), DocError> {
    let (p, i, l) = doc.remove(id)?;
    let err = match doc.siblings_mut(parent) {
        Ok(sib) if index <= sib.len() => {
            sib.insert(index, l);
            return Ok((p, i));
        }
        Ok(_) => DocError::BadIndex,
        Err(e) => e,
    };
    doc.insert(p, i, l)?;
    Err(err)
}

impl Command for MoveLayer {
    fn apply(&mut self, doc: &mut Document) -> Result<(), DocError> {
        self.from = Some(relocate(doc, self.id, self.parent, self.index)?);
        Ok(())
    }
    fn revert(&mut self, doc: &mut Document) -> Result<(), DocError> {
        let (p, i) = self.from.ok_or(DocError::NoLayer(self.id))?;
        relocate(doc, self.id, p, i).map(|_| ())
    }
    fn label(&self) -> String {
        "Move layer".into()
    }
}

/// Change the animation duration / frame rate. The swap is symmetric.
pub struct SetAnimation(pub crate::Animation);

impl Command for SetAnimation {
    fn apply(&mut self, doc: &mut Document) -> Result<(), DocError> {
        std::mem::swap(&mut doc.anim, &mut self.0);
        Ok(())
    }
    fn revert(&mut self, doc: &mut Document) -> Result<(), DocError> {
        self.apply(doc)
    }
    fn label(&self) -> String {
        "Animation".into()
    }
}

/// Replace a layer with one that has the same id (properties, parameters, mask, name). The swap is symmetric.
pub struct ReplaceLayer {
    layer: Layer,
    label: String,
}

impl ReplaceLayer {
    pub fn new(layer: Layer, label: &str) -> Self {
        Self {
            layer,
            label: label.into(),
        }
    }
}

impl Command for ReplaceLayer {
    fn apply(&mut self, doc: &mut Document) -> Result<(), DocError> {
        let slot = doc
            .find_mut(self.layer.id)
            .ok_or(DocError::NoLayer(self.layer.id))?;
        std::mem::swap(slot, &mut self.layer);
        Ok(())
    }
    fn revert(&mut self, doc: &mut Document) -> Result<(), DocError> {
        self.apply(doc)
    }
    fn label(&self) -> String {
        self.label.clone()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flag {
    Visible,
    Locked,
    /// A clipping mask (the layer is cut by the alpha of the lower one).
    Clip,
}

/// Set a flag on several layers (without touching nested ones). The swap is symmetric.
pub struct SetFlag {
    pub flag: Flag,
    pub items: Vec<(LayerId, bool)>,
}

impl Command for SetFlag {
    fn apply(&mut self, doc: &mut Document) -> Result<(), DocError> {
        for (id, v) in &mut self.items {
            let l = doc.find_mut(*id).ok_or(DocError::NoLayer(*id))?;
            let slot = match self.flag {
                Flag::Visible => &mut l.visible,
                Flag::Locked => &mut l.locked,
                Flag::Clip => &mut l.clip,
            };
            std::mem::swap(slot, v);
        }
        Ok(())
    }
    fn revert(&mut self, doc: &mut Document) -> Result<(), DocError> {
        self.apply(doc)
    }
    fn label(&self) -> String {
        match self.flag {
            Flag::Visible => "Visibility".into(),
            Flag::Locked => "Lock".into(),
            Flag::Clip => "Clipping mask".into(),
        }
    }
}

pub const TILE: u32 = 64;

#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    pub tx: u32,
    pub ty: u32,
    pub data: Vec<u8>,
}

/// A mask change in 64×64 tiles. The tiles hold the "other" state; apply and revert swap.
pub struct MaskPatch {
    pub id: LayerId,
    pub tiles: Vec<Tile>,
}

fn tile_rect(m: &Mask, tx: u32, ty: u32) -> (u32, u32, u32, u32) {
    let (x0, y0) = (tx * TILE, ty * TILE);
    (x0, y0, (x0 + TILE).min(m.width), (y0 + TILE).min(m.height))
}

impl MaskPatch {
    /// For a stroke already applied to the document: the tiles that differ, with the `before` content.
    /// Recorded through `History::record`; undo restores `before`.
    pub fn diff(id: LayerId, before: &Mask, after: &Mask) -> Self {
        assert_eq!((before.width, before.height), (after.width, after.height));
        let mut tiles = Vec::new();
        for ty in 0..before.height.div_ceil(TILE) {
            for tx in 0..before.width.div_ceil(TILE) {
                let (x0, y0, x1, y1) = tile_rect(before, tx, ty);
                let mut data = Vec::with_capacity(((x1 - x0) * (y1 - y0)) as usize);
                let mut changed = false;
                for y in y0..y1 {
                    let r = (y * before.width + x0) as usize..(y * before.width + x1) as usize;
                    changed |= before.data[r.clone()] != after.data[r.clone()];
                    data.extend_from_slice(&before.data[r]);
                }
                if changed {
                    tiles.push(Tile { tx, ty, data });
                }
            }
        }
        Self { id, tiles }
    }
}

impl Command for MaskPatch {
    fn apply(&mut self, doc: &mut Document) -> Result<(), DocError> {
        let layer = doc.find_mut(self.id).ok_or(DocError::NoLayer(self.id))?;
        let m = layer.mask.as_mut().ok_or(DocError::NoMask(self.id))?;
        for t in &mut self.tiles {
            let (x0, y0, x1, y1) = tile_rect(m, t.tx, t.ty);
            let tw = (x1 - x0) as usize;
            for (row, y) in (y0..y1).enumerate() {
                let r = (y * m.width + x0) as usize..(y * m.width + x1) as usize;
                m.data[r].swap_with_slice(&mut t.data[row * tw..(row + 1) * tw]);
            }
        }
        Ok(())
    }
    fn revert(&mut self, doc: &mut Document) -> Result<(), DocError> {
        self.apply(doc)
    }
    fn label(&self) -> String {
        "Paint mask".into()
    }
}

/// Several commands as one history step.
pub struct Batch {
    pub label: String,
    pub cmds: Vec<Box<dyn Command>>,
}

impl Command for Batch {
    fn apply(&mut self, doc: &mut Document) -> Result<(), DocError> {
        for i in 0..self.cmds.len() {
            if let Err(e) = self.cmds[i].apply(doc) {
                for c in self.cmds[..i].iter_mut().rev() {
                    let _ = c.revert(doc);
                }
                return Err(e);
            }
        }
        Ok(())
    }
    fn revert(&mut self, doc: &mut Document) -> Result<(), DocError> {
        for c in self.cmds.iter_mut().rev() {
            c.revert(doc)?;
        }
        Ok(())
    }
    fn label(&self) -> String {
        self.label.clone()
    }
}

pub struct History {
    done: Vec<Box<dyn Command>>,
    undone: Vec<Box<dyn Command>>,
    limit: usize,
}

impl History {
    pub fn new(limit: usize) -> Self {
        Self {
            done: Vec::new(),
            undone: Vec::new(),
            limit: limit.max(1),
        }
    }

    pub fn limit(&self) -> usize {
        self.limit
    }

    /// Merge the steps after position `n` into one step labelled `label` (nothing if there are no new ones).
    pub fn squash_since(&mut self, n: usize, label: &str) {
        if self.done.len() <= n {
            return;
        }
        let cmds = self.done.split_off(n);
        self.done.push(Box::new(Batch {
            label: label.into(),
            cmds,
        }));
    }

    pub fn set_limit(&mut self, limit: usize) {
        self.limit = limit.max(1);
        self.trim();
    }

    fn trim(&mut self) {
        if self.done.len() > self.limit {
            let extra = self.done.len() - self.limit;
            self.done.drain(..extra);
        }
    }

    /// Apply a command and record it.
    pub fn push(&mut self, mut cmd: Box<dyn Command>, doc: &mut Document) -> Result<(), DocError> {
        cmd.apply(doc)?;
        self.record(cmd);
        Ok(())
    }

    /// Record an already applied command (e.g. a mask stroke).
    pub fn record(&mut self, cmd: Box<dyn Command>) {
        self.done.push(cmd);
        self.undone.clear();
        self.trim();
    }

    pub fn can_undo(&self) -> bool {
        !self.done.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.undone.is_empty()
    }

    pub fn undo(&mut self, doc: &mut Document) -> Result<bool, DocError> {
        let Some(mut c) = self.done.pop() else {
            return Ok(false);
        };
        if let Err(e) = c.revert(doc) {
            self.done.push(c);
            return Err(e);
        }
        self.undone.push(c);
        Ok(true)
    }

    pub fn redo(&mut self, doc: &mut Document) -> Result<bool, DocError> {
        let Some(mut c) = self.undone.pop() else {
            return Ok(false);
        };
        if let Err(e) = c.apply(doc) {
            self.undone.push(c);
            return Err(e);
        }
        self.done.push(c);
        Ok(true)
    }

    /// The number of applied steps.
    pub fn position(&self) -> usize {
        self.done.len()
    }

    /// The names of all steps: applied, then undone (for the History panel).
    pub fn labels(&self) -> Vec<String> {
        self.done
            .iter()
            .chain(self.undone.iter().rev())
            .map(|c| c.label())
            .collect()
    }

    /// Go to the state after `n` steps.
    pub fn jump(&mut self, n: usize, doc: &mut Document) -> Result<(), DocError> {
        while self.done.len() > n {
            self.undo(doc)?;
        }
        while self.done.len() < n && self.redo(doc)? {}
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Image;
    use crate::doc::{EffectInstance, LayerKind};
    use crate::fx::{Adjustments, BlendMode};

    fn doc() -> Document {
        let mut d = Document::new(Image::new(130, 70));
        let a = d.alloc_id();
        let g = d.alloc_id();
        let b = d.alloc_id();
        d.layers.push(Layer::new(
            a,
            "fx",
            LayerKind::Effect(Box::new(EffectInstance::new("atkinson"))),
        ));
        let mut grp = Layer::new(
            g,
            "group",
            LayerKind::Group {
                children: vec![],
                isolated: false,
            },
        );
        let mut adj = Layer::new(b, "adj", LayerKind::Adjustment(Adjustments::default()));
        adj.mask = Some(Mask::filled(130, 70, 255));
        grp.children_mut().unwrap().push(adj);
        d.layers.push(grp);
        d
    }

    /// apply → revert = the initial state; apply again = the state after apply.
    fn check(mut cmd: Box<dyn Command>, mut d: Document) {
        let before = d.clone();
        cmd.apply(&mut d).unwrap();
        let after = d.clone();
        assert_ne!(after, before, "{} must change the document", cmd.label());
        cmd.revert(&mut d).unwrap();
        assert_eq!(d, before, "{} revert", cmd.label());
        cmd.apply(&mut d).unwrap();
        assert_eq!(d, after, "{} re-apply", cmd.label());
    }

    #[test]
    fn every_command_round_trips() {
        let d = doc();
        check(
            Box::new(AddLayer::new(
                Some(2),
                0,
                Layer::new(9, "new", LayerKind::Adjustment(Adjustments::default())),
            )),
            d.clone(),
        );
        check(Box::new(RemoveLayer::new(3)), d.clone());
        check(Box::new(RemoveLayer::new(2)), d.clone());
        check(Box::new(MoveLayer::new(3, None, 0)), d.clone());
        check(Box::new(MoveLayer::new(1, Some(2), 1)), d.clone());
        let mut l = d.find(3).unwrap().clone();
        l.opacity = 0.3;
        l.blend = BlendMode::Screen;
        l.mask = None;
        check(Box::new(ReplaceLayer::new(l, "Layer props")), d.clone());
        let mut after = d.find(3).unwrap().mask.clone().unwrap();
        after.set(100, 65, 0);
        let mut painted = d.clone();
        painted.find_mut(3).unwrap().mask = Some(after.clone());
        let patch = MaskPatch::diff(3, d.find(3).unwrap().mask.as_ref().unwrap(), &after);
        assert_eq!(patch.tiles.len(), 1);
        assert_eq!((patch.tiles[0].tx, patch.tiles[0].ty), (1, 1));
        check(Box::new(patch), painted);
        let batch = Batch {
            label: "Random".into(),
            cmds: vec![
                Box::new(RemoveLayer::new(1)),
                Box::new(MoveLayer::new(3, None, 0)),
            ],
        };
        check(Box::new(batch), d);
    }

    #[test]
    fn squash_makes_one_step() {
        let mut d = doc();
        let before = d.clone();
        let mut h = History::new(10);
        h.push(Box::new(RemoveLayer::new(1)), &mut d).unwrap();
        let n = h.position();
        h.squash_since(n, "Nothing");
        assert_eq!(h.position(), 1);
        h.push(Box::new(MoveLayer::new(3, None, 0)), &mut d)
            .unwrap();
        h.squash_since(0, "AI: Random");
        assert_eq!(h.labels(), vec!["AI: Random".to_string()]);
        assert!(h.undo(&mut d).unwrap());
        assert_eq!(d, before);
        assert!(!h.can_undo());
    }

    #[test]
    fn invalid_moves_leave_document_intact() {
        let mut d = doc();
        let before = d.clone();
        assert_eq!(
            MoveLayer::new(2, Some(2), 0).apply(&mut d),
            Err(DocError::NoLayer(2))
        );
        assert_eq!(
            MoveLayer::new(3, None, 7).apply(&mut d),
            Err(DocError::BadIndex)
        );
        assert_eq!(
            MoveLayer::new(3, Some(1), 0).apply(&mut d),
            Err(DocError::NotGroup(1))
        );
        assert_eq!(d, before);
        let mut bad = Batch {
            label: "x".into(),
            cmds: vec![
                Box::new(RemoveLayer::new(1)),
                Box::new(RemoveLayer::new(42)),
            ],
        };
        assert!(bad.apply(&mut d).is_err());
        assert_eq!(d, before, "batch rolls back");
    }

    #[test]
    fn history_undo_redo_jump_limit() {
        let mut d = doc();
        let start = d.clone();
        let mut h = History::new(3);
        for i in 0..4u32 {
            let mut l = d.find(1).unwrap().clone();
            l.opacity = i as f32 / 10.0;
            h.push(Box::new(ReplaceLayer::new(l, &format!("op {i}"))), &mut d)
                .unwrap();
        }
        assert_eq!(h.position(), 3, "limit keeps last 3");
        assert_eq!(h.labels(), ["op 1", "op 2", "op 3"]);
        let end = d.clone();
        h.jump(0, &mut d).unwrap();
        assert_eq!(d.find(1).unwrap().opacity, 0.0, "back to state after op 0");
        assert_ne!(d, start);
        assert!(!h.undo(&mut d).unwrap());
        assert_eq!(h.labels().len(), 3);
        h.jump(3, &mut d).unwrap();
        assert_eq!(d, end);
        h.undo(&mut d).unwrap();
        assert!(h.can_redo());
        h.push(Box::new(RemoveLayer::new(1)), &mut d).unwrap();
        assert!(!h.can_redo(), "new command clears redo");
    }
}
