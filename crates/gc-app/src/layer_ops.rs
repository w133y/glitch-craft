//! Layer panel actions on `DocTab`: multi-select, moving, grouping, locking, solo,
//! image layers. Each action is one history step; locked layers are skipped with an explanation.
use crate::state::DocTab;
use gc_core::history::{AddLayer, Batch, Command, Flag, RemoveLayer, ReplaceLayer, SetFlag};
use gc_core::{Image, ImageLayer, Layer, LayerId, LayerKind, doc::reassign_ids};
use std::collections::{BTreeSet, HashMap};

/// The translation key of the explanation when an action is skipped because of a lock.
pub const LOCKED_NOTICE: &str = "msg-layer-locked";

type Loc = (Option<LayerId>, usize);

impl DocTab {
    pub fn is_selected(&self, id: LayerId) -> bool {
        self.selected == Some(id) || self.extra.contains(&id)
    }

    /// A plain click: only this layer.
    pub fn select_only(&mut self, id: LayerId) {
        self.commit_edit();
        self.selected = Some(id);
        self.extra.clear();
    }

    /// Ctrl+click: add / remove a layer from the selection.
    pub fn toggle_selected(&mut self, id: LayerId) {
        self.commit_edit();
        if self.selected == Some(id) {
            self.selected = self.extra.pop_last();
        } else if !self.extra.remove(&id) {
            if let Some(old) = self.selected {
                self.extra.insert(old);
            }
            self.selected = Some(id);
        }
    }

    /// Shift+click: a range from the primary selected one to `id` in panel row order.
    pub fn select_range(&mut self, rows: &[LayerId], id: LayerId) {
        let from = self
            .selected
            .and_then(|s| rows.iter().position(|&r| r == s));
        let Some((a, b)) = from.zip(rows.iter().position(|&r| r == id)) else {
            return self.select_only(id);
        };
        self.commit_edit();
        self.extra = rows[a.min(b)..=a.max(b)].iter().copied().collect();
        self.selected = Some(id);
        self.extra.remove(&id);
    }

    /// The layer's parent groups from the nearest to the root.
    pub fn ancestors(&self, id: LayerId) -> Vec<LayerId> {
        let mut out = Vec::new();
        let mut cur = id;
        while let Some((Some(p), _)) = self.doc.locate(cur) {
            out.push(p);
            cur = p;
        }
        out
    }

    /// The layer or one of its groups is locked.
    pub fn is_locked(&self, id: LayerId) -> bool {
        std::iter::once(id)
            .chain(self.ancestors(id))
            .any(|i| self.doc.find(i).is_some_and(|l| l.locked))
    }

    /// `true` (and an explanation in the status bar) if the layer cannot be changed.
    pub(crate) fn check_locked(&mut self, id: LayerId) -> bool {
        let locked = self.is_locked(id);
        if locked {
            self.notice = Some(LOCKED_NOTICE);
        }
        locked
    }

    /// The selected layers without those inside selected groups, in document order (bottom to top).
    pub fn targets(&self) -> Vec<LayerId> {
        fn go(ls: &[Layer], t: &DocTab, covered: bool, out: &mut Vec<LayerId>) {
            for l in ls {
                let sel = t.is_selected(l.id);
                if sel && !covered {
                    out.push(l.id);
                }
                if let Some(ch) = l.children() {
                    go(ch, t, covered || sel, out);
                }
            }
        }
        let mut out = Vec::new();
        go(&self.doc.layers, self, false, &mut out);
        out
    }

    /// The unlocked ones of `ids` (with an explanation if something was dropped).
    pub(crate) fn unlocked(&mut self, ids: Vec<LayerId>) -> Vec<LayerId> {
        let n = ids.len();
        let ids: Vec<_> = ids.into_iter().filter(|&id| !self.is_locked(id)).collect();
        if ids.len() < n {
            self.notice = Some(LOCKED_NOTICE);
        }
        ids
    }

    /// Order by the document, drop missing ones and ones nested in others of the set.
    fn normalize(&self, ids: &[LayerId]) -> Vec<LayerId> {
        let set: BTreeSet<_> = ids.iter().copied().collect();
        let mut order = HashMap::new();
        let mut n = 0;
        self.doc.walk(&mut |l| {
            order.insert(l.id, n);
            n += 1;
        });
        let mut out: Vec<_> = set
            .iter()
            .copied()
            .filter(|id| order.contains_key(id))
            .filter(|&id| !self.ancestors(id).iter().any(|a| set.contains(a)))
            .collect();
        out.sort_by_key(|id| order[id]);
        out
    }

    fn locs(&self, ids: &[LayerId]) -> Vec<Loc> {
        ids.iter()
            .map(|&id| self.doc.locate(id).expect("normalized"))
            .collect()
    }

    fn siblings_len(&self, parent: Option<LayerId>) -> Option<usize> {
        match parent {
            None => Some(self.doc.layers.len()),
            Some(p) => {
                let l = self.doc.find(p)?;
                // A picture without filters yet takes them.
                l.children()
                    .map(Vec::len)
                    .or(l.takes_filters().then_some(0))
            }
        }
    }

    /// Move layers as a block into `parent` before position `slot` (an index in the current list
    /// of siblings, before removing the layers being moved). The layer order is kept.
    pub fn move_layers(&mut self, ids: &[LayerId], parent: Option<LayerId>, slot: usize) -> bool {
        let ids = self.normalize(ids);
        let ids = self.unlocked(ids);
        let Some(len) = self.siblings_len(parent) else {
            return false;
        };
        if ids.is_empty() || slot > len {
            return false;
        }
        if let Some(p) = parent {
            // Not into itself; not into a locked group.
            if ids.contains(&p) || self.ancestors(p).iter().any(|a| ids.contains(a)) {
                return false;
            }
            if self.check_locked(p) {
                return false;
            }
            // A picture's filters are effects and adjustments only.
            if self.doc.find(p).is_some_and(|l| !l.is_group())
                && !ids
                    .iter()
                    .all(|&id| self.doc.find(id).is_some_and(Layer::is_filter))
            {
                return false;
            }
        }
        let locs = self.locs(&ids);
        let base = slot
            - locs
                .iter()
                .filter(|(p, i)| *p == parent && *i < slot)
                .count();
        if locs
            .iter()
            .enumerate()
            .all(|(k, l)| *l == (parent, base + k))
        {
            return false;
        }
        let mut cmds: Vec<Box<dyn Command>> = Vec::new();
        for &id in &ids {
            cmds.push(Box::new(RemoveLayer::new(id)));
        }
        for (k, &id) in ids.iter().enumerate() {
            let layer = self.doc.find(id).expect("normalized").clone();
            cmds.push(Box::new(AddLayer::new(parent, base + k, layer)));
        }
        self.push(Box::new(Batch {
            label: "Move layer".into(),
            cmds,
        }))
    }

    /// Delete the selected ones (except locked); the selection moves to the neighbour below.
    pub fn delete_targets(&mut self) {
        let targets = self.targets();
        let ids = self.unlocked(targets);
        let Some(&(parent, index)) = self.locs(&ids).first() else {
            return;
        };
        let cmds = ids
            .iter()
            .map(|&id| Box::new(RemoveLayer::new(id)) as Box<dyn Command>)
            .collect();
        if self.push(Box::new(Batch {
            label: "Delete layer".into(),
            cmds,
        })) {
            let sib = match parent {
                None => Some(&self.doc.layers),
                Some(p) => self.doc.find(p).and_then(|l| l.children()),
            };
            self.selected = sib
                .and_then(|s| s.get(index.saturating_sub(1)).or(s.first()))
                .map(|l| l.id)
                .or(parent);
            self.extra.clear();
        }
    }

    /// Wrap the selected ones in a new group in place of the topmost of them.
    pub fn group_targets(&mut self, name: &str) {
        let targets = self.targets();
        let ids = self.unlocked(targets);
        // A picture's filters stay a flat list of effects.
        if ids.iter().any(|&id| self.in_picture(id)) {
            return;
        }
        let locs = self.locs(&ids);
        let Some(&(parent, top)) = locs.last() else {
            return;
        };
        let index = top
            - locs
                .iter()
                .filter(|(p, i)| *p == parent && *i < top)
                .count();
        let children: Vec<Layer> = ids
            .iter()
            .map(|&id| self.doc.find(id).expect("located").clone())
            .collect();
        let gid = self.doc.alloc_id();
        // Pictures, text and particles are grouped to keep their effects to themselves;
        // a group of effects alone still acts on everything below.
        let isolated = gc_algos::render::wants_isolation(&children);
        let group = Layer::new(gid, name, LayerKind::Group { children, isolated });
        let mut cmds: Vec<Box<dyn Command>> = ids
            .iter()
            .map(|&id| Box::new(RemoveLayer::new(id)) as Box<dyn Command>)
            .collect();
        cmds.push(Box::new(AddLayer::new(parent, index, group)));
        if self.push(Box::new(Batch {
            label: "Group".into(),
            cmds,
        })) {
            self.selected = Some(gid);
            self.extra.clear();
        }
    }

    /// Ungroup the selected groups: the child layers take the group's place.
    pub fn ungroup(&mut self) {
        let targets = self.targets();
        let groups: Vec<_> = self
            .unlocked(targets)
            .into_iter()
            .filter(|&id| self.doc.find(id).is_some_and(Layer::is_group))
            .collect();
        let locs = self.locs(&groups);
        let mut cmds: Vec<Box<dyn Command>> = Vec::new();
        let mut freed = Vec::new();
        // Top to bottom: unwrapping a higher group does not shift the indices of lower ones.
        for (&gid, &(parent, index)) in groups.iter().zip(&locs).rev() {
            let children = self
                .doc
                .find(gid)
                .and_then(|l| l.children())
                .expect("group");
            cmds.push(Box::new(RemoveLayer::new(gid)));
            for (k, c) in children.iter().enumerate() {
                freed.push(c.id);
                cmds.push(Box::new(AddLayer::new(parent, index + k, c.clone())));
            }
        }
        if cmds.is_empty() {
            return;
        }
        if self.push(Box::new(Batch {
            label: "Ungroup".into(),
            cmds,
        })) {
            self.selected = freed.pop();
            self.extra = freed.into_iter().collect();
        }
    }

    /// Duplicate the selected ones: the copy goes above the original, with new ids; the selection moves to the copies.
    pub fn duplicate_targets(&mut self, copy_suffix: &str) {
        let ids = self.targets();
        let locs = self.locs(&ids);
        let mut cmds: Vec<Box<dyn Command>> = Vec::new();
        let mut copies = Vec::new();
        // Top to bottom: inserting above a higher layer does not shift the indices of lower ones.
        for (&id, &(parent, index)) in ids.iter().zip(&locs).rev() {
            let mut copy = self.doc.find(id).expect("located").clone();
            copy.name = format!("{} {copy_suffix}", copy.name);
            let mut next = self.doc.next_id;
            reassign_ids(std::slice::from_mut(&mut copy), &mut || {
                next += 1;
                next - 1
            });
            self.doc.next_id = next;
            copies.push(copy.id);
            cmds.push(Box::new(AddLayer::new(parent, index + 1, copy)));
        }
        if cmds.is_empty() {
            return;
        }
        if self.push(Box::new(Batch {
            label: "Duplicate".into(),
            cmds,
        })) {
            self.selected = copies.first().copied();
            self.extra = copies.into_iter().skip(1).collect();
        }
    }

    /// Copies of the selected layers (bottom to top) for the clipboard.
    pub fn copy_targets(&self) -> Vec<Layer> {
        self.targets()
            .iter()
            .filter_map(|&id| self.doc.find(id).cloned())
            .collect()
    }

    /// Paste layers above the selected one (with new ids) in one step; the selection goes to the pasted ones.
    pub fn paste_layers(&mut self, layers: &[Layer]) -> bool {
        let (parent, index) = self.insert_point(layers.iter().all(Layer::is_filter));
        let mut cmds: Vec<Box<dyn Command>> = Vec::new();
        let mut ids = Vec::new();
        for (k, l) in layers.iter().enumerate() {
            let mut copy = l.clone();
            let mut next = self.doc.next_id;
            reassign_ids(std::slice::from_mut(&mut copy), &mut || {
                next += 1;
                next - 1
            });
            self.doc.next_id = next;
            ids.push(copy.id);
            cmds.push(Box::new(AddLayer::new(parent, index + k, copy)));
        }
        if cmds.is_empty()
            || !self.push(Box::new(Batch {
                label: "Paste".into(),
                cmds,
            }))
        {
            return false;
        }
        self.selected = ids.pop();
        self.extra = ids.into_iter().collect();
        true
    }

    /// Rename a layer (an empty or the same name — no change).
    pub fn rename(&mut self, id: LayerId, name: &str) -> bool {
        let name = name.trim();
        let Some(mut layer) = self.doc.find(id).cloned() else {
            return false;
        };
        if name.is_empty() || layer.name == name {
            return false;
        }
        layer.name = name.into();
        self.push(Box::new(ReplaceLayer::new(layer, "Rename")))
    }

    fn set_flag(&mut self, flag: Flag, items: Vec<(LayerId, bool)>) -> bool {
        let items: Vec<_> = items
            .into_iter()
            .filter(|&(id, v)| {
                self.doc.find(id).is_some_and(|l| match flag {
                    Flag::Visible => l.visible != v,
                    Flag::Locked => l.locked != v,
                    Flag::Clip => l.clip != v,
                })
            })
            .collect();
        !items.is_empty() && self.push(Box::new(SetFlag { flag, items }))
    }

    /// Lock the selected ones (or unlock if all are already locked).
    pub fn toggle_lock(&mut self) -> bool {
        let ids = self.targets();
        let lock = ids
            .iter()
            .any(|&id| self.doc.find(id).is_some_and(|l| !l.locked));
        self.set_flag(Flag::Locked, ids.into_iter().map(|id| (id, lock)).collect())
    }

    /// Live editing in the "Layer style" window: mode, opacity and style are written to the document
    /// without history (the step is in `commit_style`).
    pub fn set_style_live(
        &mut self,
        id: LayerId,
        blend: gc_core::BlendMode,
        opacity: f32,
        style: Option<Box<gc_core::LayerStyle>>,
    ) -> bool {
        if self.is_locked(id) {
            return false;
        }
        let Some(l) = self.doc.find_mut(id) else {
            return false;
        };
        if l.blend == blend && l.opacity == opacity && l.style == style {
            return true;
        }
        (l.blend, l.opacity, l.style) = (blend, opacity, style);
        self.changed();
        true
    }

    /// "OK" in the style window: one "Layer style" history step if the layer changed since `before`.
    pub fn commit_style(&mut self, before: Layer) -> bool {
        self.commit_edit();
        let changed = self.doc.find(before.id).is_some_and(|now| *now != before);
        if changed {
            self.history
                .record(Box::new(ReplaceLayer::new(before, "Layer style")));
        }
        changed
    }

    /// Set the style in one step (a style from the Library, "Clear style").
    pub fn set_style(&mut self, id: LayerId, style: Option<gc_core::LayerStyle>) -> bool {
        if self.check_locked(id) {
            return false;
        }
        let Some(mut l) = self.doc.find(id).cloned() else {
            return false;
        };
        l.style = style.map(Box::new);
        let label = if l.style.is_some() {
            "Layer style"
        } else {
            "Clear style"
        };
        self.push(Box::new(ReplaceLayer::new(l, label)))
    }

    /// Clip the selected ones (or unclip if all are already clipped); locked ones — no.
    pub fn toggle_clip(&mut self) -> bool {
        let targets = self.targets();
        let ids = self.unlocked(targets);
        let clip = ids
            .iter()
            .any(|&id| self.doc.find(id).is_some_and(|l| !l.clip));
        self.set_flag(Flag::Clip, ids.into_iter().map(|id| (id, clip)).collect())
    }

    /// Clip / unclip one layer.
    pub fn set_clip(&mut self, id: LayerId, clip: bool) -> bool {
        if self.check_locked(id) {
            return false;
        }
        self.set_flag(Flag::Clip, vec![(id, clip)])
    }

    pub fn set_visible(&mut self, id: LayerId, visible: bool) -> bool {
        self.set_flag(Flag::Visible, vec![(id, visible)])
    }

    /// Alt+click on the eye: show only this layer (hide siblings at every nesting level);
    /// again — show them again.
    pub fn solo(&mut self, id: LayerId) -> bool {
        let mut chain = vec![id];
        chain.extend(self.ancestors(id));
        let mut others = Vec::new();
        for &c in &chain {
            let Some((parent, _)) = self.doc.locate(c) else {
                return false;
            };
            let sib = match parent {
                None => &self.doc.layers,
                Some(p) => self.doc.find(p).and_then(|l| l.children()).expect("group"),
            };
            others.extend(sib.iter().filter(|l| l.id != c).map(|l| (l.id, l.visible)));
        }
        let soloed = others.iter().all(|&(_, v)| !v)
            && chain
                .iter()
                .all(|&c| self.doc.find(c).is_some_and(|l| l.visible));
        let mut items: Vec<_> = others.into_iter().map(|(o, _)| (o, soloed)).collect();
        items.extend(chain.into_iter().map(|c| (c, true)));
        self.set_flag(Flag::Visible, items)
    }

    /// A new image layer above the selected one, centred in the document.
    pub fn place_image(&mut self, image: Image, name: &str) -> LayerId {
        let x = (self.doc.width as i32 - image.width() as i32) / 2;
        let y = (self.doc.height as i32 - image.height() as i32) / 2;
        let id = self.doc.alloc_id();
        let (parent, index) = self.insert_point(false);
        let layer = Layer::new(
            id,
            name,
            LayerKind::Image(ImageLayer {
                image: image.into(),
                x,
                y,
                frame: None,
                round: 0.0,
            }),
        );
        if self.push(Box::new(Batch {
            label: "Place image".into(),
            cmds: vec![Box::new(AddLayer::new(parent, index, layer))],
        })) {
            self.selected = Some(id);
            self.extra.clear();
        }
        id
    }

    /// A new text layer above the selected one centred at `at` (document px).
    pub fn add_text(&mut self, name: &str, text: &str, at: [f32; 2]) -> LayerId {
        let t = gc_core::TextLayer {
            text: text.into(),
            size: (self.doc.height as f32 / 8.0).round().max(8.0),
            x: at[0],
            y: at[1],
            ..Default::default()
        };
        let id = self.add_layer(LayerKind::Text(Box::new(t)), name);
        self.extra.clear();
        id
    }

    /// A new path layer above the selected one.
    pub fn add_path(&mut self, name: &str, path: gc_core::PathLayer) -> LayerId {
        let id = self.add_layer(LayerKind::Path(Box::new(path)), name);
        self.extra.clear();
        id
    }

    /// Change the nodes of a path layer (a series of changes is one "Edit path" history step).
    pub fn edit_path(&mut self, id: LayerId, f: impl FnOnce(&mut gc_core::PathLayer)) -> bool {
        if !matches!(self.doc.find(id).map(|l| &l.kind), Some(LayerKind::Path(_)))
            || self.check_locked(id)
        {
            return false;
        }
        self.begin_edit_as(id, "Edit path");
        if let Some(LayerKind::Path(p)) = self.doc.find_mut(id).map(|l| &mut l.kind) {
            f(p);
        }
        true
    }

    /// Move the selected image or text layer (a series of moves is one history step).
    pub fn nudge(&mut self, dx: i32, dy: i32) -> bool {
        let Some(id) = self.selected else {
            return false;
        };
        let label = match self.doc.find(id).map(|l| &l.kind) {
            Some(LayerKind::Image(_)) => "Move image",
            Some(LayerKind::Text(_)) => "Move text",
            Some(LayerKind::Path(_)) => "Move path",
            Some(LayerKind::Effect(_)) => "Move effect",
            _ => return false,
        };
        let (w, h) = (self.doc.width, self.doc.height);
        if self.check_locked(id) {
            return false;
        }
        self.begin_edit_as(id, label);
        if let Some(l) = self.doc.find_mut(id) {
            move_layer(l, dx, dy, w, h);
        }
        true
    }

    /// Move several layers at once, each by its own shift (one history step).
    pub fn shift_layers(&mut self, moves: &[(LayerId, i32, i32)], label: &str) -> bool {
        self.commit_edit();
        let (w, h) = (self.doc.width, self.doc.height);
        let cmds: Vec<Box<dyn Command>> = moves
            .iter()
            .filter(|m| (m.1, m.2) != (0, 0) && !self.is_locked(m.0))
            .filter_map(|&(id, dx, dy)| {
                let mut l = self.doc.find(id)?.clone();
                move_layer(&mut l, dx, dy, w, h);
                Some(Box::new(ReplaceLayer::new(l, label)) as Box<dyn Command>)
            })
            .collect();
        if cmds.is_empty() {
            return false;
        }
        self.push(Box::new(Batch {
            label: label.into(),
            cmds,
        }))
    }

    /// "🎲": an effect — new random parameters and palette; a group — a variation of all effects in it.
    pub fn randomize_selected(&mut self, seed: u64) -> bool {
        let Some(id) = self.selected else {
            return false;
        };
        let randomizable = self
            .doc
            .find(id)
            .is_some_and(|l| matches!(l.kind, LayerKind::Effect(_) | LayerKind::Group { .. }));
        if !randomizable || self.check_locked(id) {
            return false;
        }
        let mut layer = self.doc.find(id).expect("found").clone();
        let mut rng = crate::random::Rng::new(seed);
        crate::random::vary_layers(std::slice::from_mut(&mut layer), &mut rng);
        self.push(Box::new(ReplaceLayer::new(layer, "Randomize")))
    }

    fn siblings(&self, parent: Option<LayerId>) -> &[Layer] {
        match parent {
            None => &self.doc.layers,
            Some(p) => self
                .doc
                .find(p)
                .and_then(|l| l.children())
                .map_or(&[], |c| c),
        }
    }

    /// The layer `id` merges down into (the neighbour below it), if both can be changed.
    pub fn merge_target(&self, id: LayerId) -> Option<LayerId> {
        let (parent, i) = self.doc.locate(id)?;
        let lower = self.siblings(parent).get(i.checked_sub(1)?)?.id;
        (!self.is_locked(id) && !self.is_locked(lower)).then_some(lower)
    }

    /// Whether a layer can be rasterised (visible, not locked).
    pub fn can_rasterize(&self, id: LayerId) -> bool {
        self.doc.find(id).is_some_and(|l| l.visible) && !self.is_locked(id) && !self.in_picture(id)
    }

    /// For an effect or adjustment outside pictures: the nearest picture below it among its
    /// siblings, which it can become a filter of.
    pub fn picture_below(&self, id: LayerId) -> Option<LayerId> {
        if !self.doc.find(id).is_some_and(Layer::is_filter) || self.in_picture(id) {
            return None;
        }
        let (parent, i) = self.doc.locate(id)?;
        self.siblings(parent)[..i]
            .iter()
            .rev()
            .find(|l| l.takes_filters())
            .map(|l| l.id)
    }

    /// The selected effects act only on the picture below (they go on top of its filters).
    pub fn attach_down(&mut self) -> bool {
        let Some(pic) = self.selected.and_then(|id| self.picture_below(id)) else {
            return false;
        };
        let ids: Vec<_> = self
            .targets()
            .into_iter()
            .filter(|&id| self.picture_below(id) == Some(pic))
            .collect();
        let n = self.doc.find(pic).map_or(0, |p| p.filters.len());
        self.move_layers(&ids, Some(pic), n)
    }

    /// The selected filters act on everything below again: they go right above their picture.
    pub fn detach(&mut self) -> bool {
        let Some(pic) = self
            .selected
            .filter(|&id| self.in_picture(id))
            .and_then(|id| self.doc.locate(id)?.0)
        else {
            return false;
        };
        let ids: Vec<_> = self
            .targets()
            .into_iter()
            .filter(|&id| self.doc.locate(id).is_some_and(|(p, _)| p == Some(pic)))
            .collect();
        let Some((parent, i)) = self.doc.locate(pic) else {
            return false;
        };
        self.move_layers(&ids, parent, i + 1)
    }

    /// One of a picture's filters.
    pub fn in_picture(&self, id: LayerId) -> bool {
        self.doc
            .locate(id)
            .and_then(|(p, _)| self.doc.find(p?))
            .is_some_and(|p| !p.is_group())
    }

    /// An image layer from a full-document raster in place of `old` (the same id).
    fn raster_layer(old: &Layer, raster: Image, name: &str) -> Layer {
        Layer::new(
            old.id,
            name,
            LayerKind::Image(ImageLayer {
                image: raster.into(),
                x: 0,
                y: 0,
                frame: None,
                round: 0.0,
            }),
        )
    }

    /// Turn off the siblings below position `below` — their contribution is already in the raster.
    fn hide_below(&self, parent: Option<LayerId>, below: usize) -> Option<Box<dyn Command>> {
        let items: Vec<_> = self.siblings(parent)[..below]
            .iter()
            .filter(|l| l.visible)
            .map(|l| (l.id, false))
            .collect();
        (!items.is_empty()).then(|| {
            Box::new(SetFlag {
                flag: Flag::Visible,
                items,
            }) as Box<dyn Command>
        })
    }

    /// Rasterise a layer: it becomes an image layer with `raster` (the render of `doc.upto(id)`),
    /// the layers below it in the same list are turned off. The document looks the same.
    pub fn rasterize(&mut self, id: LayerId, raster: Image) -> bool {
        if self.check_locked(id) || !self.can_rasterize(id) {
            return false;
        }
        if let Some(LayerKind::Text(_)) = self.doc.find(id).map(|l| &l.kind) {
            return self.rasterize_text(id);
        }
        let Some((parent, i)) = self.doc.locate(id) else {
            return false;
        };
        let old = self.doc.find(id).expect("located");
        let mut cmds: Vec<Box<dyn Command>> = vec![Box::new(ReplaceLayer::new(
            Self::raster_layer(old, raster, &old.name),
            "Rasterize",
        ))];
        cmds.extend(self.hide_below(parent, i));
        self.push(Box::new(Batch {
            label: "Rasterize".into(),
            cmds,
        }))
    }

    /// Text → a picture with the same alpha in the same place; mode, mask and clipping are kept.
    fn rasterize_text(&mut self, id: LayerId) -> bool {
        let old = self.doc.find(id).expect("checked");
        let LayerKind::Text(t) = &old.kind else {
            return false;
        };
        let (image, x, y) = match gc_algos::typeset::rasterize(t, self.doc.width, self.doc.height) {
            Some(r) => (r.image, r.x, r.y),
            None => (Image::new(1, 1), 0, 0),
        };
        // Position keys move from the text centre to the picture corner; size and rotation
        // keys have nothing left to act on.
        let (dx, dy) = (x as f64 - t.x as f64, y as f64 - t.y as f64);
        let mut layer = old.clone();
        layer.kind = LayerKind::Image(ImageLayer {
            image: image.into(),
            x,
            y,
            frame: None,
            round: 0.0,
        });
        let valid = gc_algos::anim::layer_targets(&layer.kind);
        layer
            .tracks
            .retain(|tr| valid.contains(&tr.target.as_str()));
        for tr in &mut layer.tracks {
            let d = match tr.target.as_str() {
                "x" => dx,
                "y" => dy,
                _ => continue,
            };
            for k in &mut tr.keys {
                k.v += d;
            }
        }
        self.push(Box::new(ReplaceLayer::new(layer, "Rasterize")))
    }

    /// Merge a layer with the neighbour below it into one image layer (named after the lower one).
    pub fn merge_down(&mut self, id: LayerId, raster: Image) -> bool {
        let Some(lower) = self.merge_target(id) else {
            self.notice = self.is_locked(id).then_some(LOCKED_NOTICE);
            return false;
        };
        if !self.can_rasterize(id) {
            return false;
        }
        let (parent, i) = self.doc.locate(id).expect("located");
        let old = self.doc.find(id).expect("located");
        let name = self.doc.find(lower).expect("located").name.clone();
        let mut cmds: Vec<Box<dyn Command>> = vec![
            Box::new(RemoveLayer::new(lower)),
            Box::new(ReplaceLayer::new(
                Self::raster_layer(old, raster, &name),
                "Merge down",
            )),
        ];
        cmds.extend(self.hide_below(parent, i - 1));
        let ok = self.push(Box::new(Batch {
            label: "Merge down".into(),
            cmds,
        }));
        if ok {
            self.select_only(id);
        }
        ok
    }

    /// Flatten the document into one image layer with `raster` (a full render).
    pub fn flatten(&mut self, raster: Image, name: &str) -> bool {
        let mut locked = false;
        self.doc.walk(&mut |l| locked |= l.locked);
        if locked {
            self.notice = Some(LOCKED_NOTICE);
            return false;
        }
        if self.doc.layers.is_empty() {
            return false;
        }
        let id = self.doc.alloc_id();
        let mut cmds: Vec<Box<dyn Command>> = self
            .doc
            .layers
            .iter()
            .map(|l| Box::new(RemoveLayer::new(l.id)) as Box<dyn Command>)
            .collect();
        let flat = Layer::new(
            id,
            name,
            LayerKind::Image(ImageLayer {
                image: raster.into(),
                x: 0,
                y: 0,
                frame: None,
                round: 0.0,
            }),
        );
        cmds.push(Box::new(AddLayer::new(None, 0, flat)));
        let ok = self.push(Box::new(Batch {
            label: "Flatten".into(),
            cmds,
        }));
        if ok {
            self.select_only(id);
        }
        ok
    }
}

/// Move a picture, text, path or effect result by whole document pixels on a `w`×`h` canvas.
/// Position keys move along: the whole animated path shifts.
pub(crate) fn move_layer(l: &mut Layer, dx: i32, dy: i32, w: u32, h: u32) {
    let (w, h) = (w as f32, h as f32);
    let shift = |tracks: &mut Vec<gc_core::Track>, tx: &str, ty: &str, sx: f64, sy: f64| {
        for tr in tracks {
            let d = if tr.target == tx {
                sx
            } else if tr.target == ty {
                sy
            } else {
                continue;
            };
            for k in &mut tr.keys {
                k.v += d;
            }
        }
    };
    shift(&mut l.tracks, "x", "y", dx as f64, dy as f64);
    if let LayerKind::Effect(e) = &mut l.kind {
        let (sx, sy) = (dx as f64 / w as f64, dy as f64 / h as f64);
        shift(&mut e.motion.tracks, "place.x", "place.y", sx, sy);
    }
    match &mut l.kind {
        LayerKind::Image(im) => {
            im.x += dx;
            im.y += dy;
        }
        LayerKind::Text(t) => {
            t.x += dx as f32;
            t.y += dy as f32;
        }
        LayerKind::Path(p) => p.translate(dx as f32, dy as f32),
        // The result moves by whole document pixels; stored as fractions of the canvas.
        LayerKind::Effect(e) => {
            e.place.x = ((e.place.x * w).round() + dx as f32) / w;
            e.place.y = ((e.place.y * h).round() + dy as f32) / h;
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gc_core::Document;

    fn tab() -> DocTab {
        DocTab::new(Document::new(Image::new(8, 8)), "t")
    }

    fn ids(ls: &[Layer]) -> Vec<LayerId> {
        ls.iter().map(|l| l.id).collect()
    }

    /// Four layers at the root: [a, b, c, d] (bottom to top).
    fn four() -> (DocTab, [LayerId; 4]) {
        let mut t = tab();
        let a = t.add_effect("atkinson");
        let b = t.add_effect("atkinson");
        let c = t.add_effect("atkinson");
        let d = t.add_effect("atkinson");
        (t, [a, b, c, d])
    }

    /// One history step, and undo restores the document.
    fn one_step(t: &mut DocTab, f: impl FnOnce(&mut DocTab)) {
        let before = t.doc.layers.clone();
        let pos = t.history.position();
        f(t);
        assert_eq!(t.history.position(), pos + 1, "{:?}", t.history.labels());
        let after = t.doc.layers.clone();
        let sel = (t.selected, t.extra.clone());
        t.undo();
        assert_eq!(t.doc.layers, before);
        t.redo();
        assert_eq!(t.doc.layers, after);
        (t.selected, t.extra) = sel;
    }

    #[test]
    fn effects_dropped_on_a_picture_become_its_own() {
        let mut t = tab();
        let pic = t.place_image(Image::new(4, 4), "pic");
        let fx = t.add_effect("atkinson");
        let adj = t.add_adjustment("adj");
        // A picture takes effects (one step, undoable), on top of the ones it has.
        one_step(&mut t, |t| assert!(t.move_layers(&[fx], Some(pic), 0)));
        assert!(t.move_layers(&[adj], Some(pic), 1));
        assert_eq!(ids(&t.doc.layers), [pic]);
        assert_eq!(ids(&t.doc.find(pic).unwrap().filters), [fx, adj]);
        assert!(t.in_picture(fx) && !t.in_picture(pic));
        // Not pictures, not groups, not into an effect.
        let other = t.place_image(Image::new(2, 2), "other");
        assert!(!t.move_layers(&[other], Some(pic), 0));
        assert!(!t.move_layers(&[pic], Some(fx), 0));
        // With a filter selected: a new effect goes with it, a new picture above the picture.
        t.select_only(fx);
        let fx2 = t.add_effect("bayer-matrix");
        assert!(t.in_picture(fx2));
        let img = t.place_image(Image::new(2, 2), "img");
        assert_eq!(t.doc.locate(img).unwrap().0, None);
        // Filters cannot be grouped or rasterized; ungrouping leaves a picture alone.
        t.select_only(fx);
        t.group_targets("g");
        assert!(t.in_picture(fx) && !t.can_rasterize(fx));
        t.select_only(pic);
        t.ungroup();
        assert!(t.doc.find(pic).unwrap().filters.len() >= 2);
        // Dragged back out, an effect acts on everything below again.
        let n = t.doc.layers.len();
        assert!(t.move_layers(&[fx], None, n));
        assert!(!t.in_picture(fx));
    }

    #[test]
    fn selection_click_ctrl_shift_and_targets() {
        let (mut t, [a, b, c, d]) = four();
        t.select_only(a);
        t.toggle_selected(c);
        assert_eq!((t.selected, t.targets()), (Some(c), vec![a, c]));
        t.toggle_selected(c);
        assert_eq!(t.targets(), vec![a]);
        // Panel row order — top to bottom.
        t.select_range(&[d, c, b, a], c);
        assert_eq!(t.targets(), vec![a, b, c]);
        t.select_only(d);
        assert_eq!(t.targets(), vec![d]);
        // A layer in a selected group is not duplicated among the targets.
        t.select_only(b);
        t.group_targets("G");
        let g = t.selected.unwrap();
        t.toggle_selected(b);
        assert_eq!(t.targets(), vec![g]);
    }

    #[test]
    fn grouping_pictures_isolates_effects_alone_pass_through() {
        let iso = |t: &DocTab| {
            matches!(
                t.doc.find(t.selected.unwrap()).unwrap().kind,
                LayerKind::Group { isolated: true, .. }
            )
        };
        let (mut t, [a, b, ..]) = four();
        t.select_only(a);
        t.toggle_selected(b);
        t.group_targets("G");
        assert!(!iso(&t), "effects alone act on what is below");
        let p = t.place_image(Image::from_pixel(4, 4, image::Rgba([1, 2, 3, 255])), "p");
        let fx = t.add_effect("atkinson");
        t.select_only(p);
        t.toggle_selected(fx);
        t.group_targets("G2");
        assert!(iso(&t), "a picture with its effect is isolated");
    }

    #[test]
    fn move_block_keeps_order_and_rejects_self_nesting() {
        let (mut t, [a, b, c, d]) = four();
        one_step(&mut t, |t| assert!(t.move_layers(&[c, a], None, 4)));
        assert_eq!(ids(&t.doc.layers), [b, d, a, c]);
        // The same place — does nothing.
        assert!(!t.move_layers(&[a, c], None, 4));
        assert!(!t.move_layers(&[a], None, 2));
        assert!(t.move_layers(&[a], None, 0));
        assert_eq!(ids(&t.doc.layers), [a, b, d, c]);
        // Into a group and back; a group is not moved into itself.
        t.select_only(d);
        t.group_targets("G");
        let g = t.selected.unwrap();
        one_step(&mut t, |t| assert!(t.move_layers(&[a, c], Some(g), 1)));
        assert_eq!(ids(t.doc.find(g).unwrap().children().unwrap()), [d, a, c]);
        assert_eq!(ids(&t.doc.layers), [b, g]);
        assert!(!t.move_layers(&[g], Some(g), 0));
        assert!(!t.move_layers(&[b], None, 9));
    }

    #[test]
    fn delete_group_ungroup_duplicate_multi() {
        let (mut t, [a, b, c, d]) = four();
        t.select_only(b);
        t.toggle_selected(d);
        one_step(&mut t, |t| t.group_targets("G"));
        let g = t.selected.unwrap();
        // The group takes the place of the topmost; the children — in document order.
        assert_eq!(ids(&t.doc.layers), [a, c, g]);
        assert_eq!(ids(t.doc.find(g).unwrap().children().unwrap()), [b, d]);
        one_step(&mut t, |t| t.ungroup());
        assert_eq!(ids(&t.doc.layers), [a, c, b, d]);
        assert_eq!(t.targets(), vec![b, d]);
        one_step(&mut t, |t| t.duplicate_targets("copy"));
        assert_eq!(t.doc.layers.len(), 6);
        assert_eq!(t.doc.layers[3].name, "Atkinson copy");
        assert_eq!(t.targets(), vec![t.doc.layers[3].id, t.doc.layers[5].id]);
        one_step(&mut t, |t| t.delete_targets());
        assert_eq!(ids(&t.doc.layers), [a, c, b, d]);
        assert_eq!(t.selected, Some(b));
    }

    #[test]
    fn locked_layers_are_skipped_with_notice() {
        let (mut t, [a, b, c, _]) = four();
        t.select_only(b);
        one_step(&mut t, |t| assert!(t.toggle_lock()));
        assert!(t.doc.find(b).unwrap().locked);
        t.toggle_selected(c);
        t.delete_targets();
        assert!(t.doc.find(b).is_some() && t.doc.find(c).is_none());
        assert_eq!(t.notice.take(), Some(LOCKED_NOTICE));
        assert!(!t.move_layers(&[b], None, 0));
        t.select_only(b);
        t.remove_mask();
        t.move_selected(false);
        assert_eq!(ids(&t.doc.layers)[..2], [a, b]);
        // Visibility and renaming of a locked one are allowed.
        assert!(t.set_visible(b, false));
        one_step(&mut t, |t| assert!(t.rename(b, " New ")));
        assert_eq!(t.doc.find(b).unwrap().name, "New");
        assert!(!t.rename(b, "New") && !t.rename(b, "  "));
        // A layer in a locked group is locked too.
        t.select_only(a);
        t.group_targets("G");
        let g = t.selected.unwrap();
        t.toggle_lock();
        assert!(t.is_locked(a));
        t.select_only(a);
        t.delete_targets();
        assert!(t.doc.find(a).is_some());
        t.select_only(g);
        assert!(t.toggle_lock());
        assert!(!t.is_locked(a));
    }

    #[test]
    fn randomize_is_one_step_and_respects_lock() {
        let (mut t, [a, b, ..]) = four();
        t.select_only(a);
        one_step(&mut t, |t| assert!(t.randomize_selected(42)));
        t.select_only(b);
        t.toggle_selected(a);
        t.select_only(b);
        t.toggle_lock();
        assert!(!t.randomize_selected(1));
        assert_eq!(t.notice.take(), Some(LOCKED_NOTICE));
    }

    #[test]
    fn solo_hides_siblings_and_restores() {
        let (mut t, [a, b, c, d]) = four();
        t.select_only(c);
        t.toggle_selected(d);
        t.group_targets("G");
        let g = t.selected.unwrap();
        t.set_visible(a, false);
        one_step(&mut t, |t| assert!(t.solo(c)));
        let vis = |t: &DocTab, id| t.doc.find(id).unwrap().visible;
        assert!(vis(&t, c) && vis(&t, g));
        assert!(!vis(&t, a) && !vis(&t, b) && !vis(&t, d));
        assert!(t.solo(c));
        assert!(vis(&t, a) && vis(&t, b) && vis(&t, d));
    }

    #[test]
    fn text_layer_add_move_rasterize() {
        let mut t = DocTab::new(Document::new(Image::new(100, 80)), "t");
        let id = t.add_text("T", "Hi", [50.0, 40.0]);
        assert_eq!(t.selected, Some(id));
        let steps = t.history.position();
        assert!(t.nudge(3, 0) && t.nudge(2, -4));
        t.commit_edit();
        assert_eq!(t.history.position(), steps + 1);
        assert_eq!(t.history.labels().last().unwrap(), "Move text");
        match &t.doc.find(id).unwrap().kind {
            LayerKind::Text(tx) => {
                assert_eq!((tx.x, tx.y), (55.0, 36.0));
                assert_eq!(tx.size, 10.0);
            }
            _ => panic!(),
        }
        t.doc.find_mut(id).unwrap().clip = true;
        // Keys: the frame at X = 70 (the second key) looks the same after rasterising.
        use gc_core::{Key, Track};
        t.doc.find_mut(id).unwrap().tracks = vec![
            Track::new("x", vec![Key::new(0.0, 55.0), Key::new(0.5, 70.0)]),
            Track::new("size", vec![Key::new(0.0, 10.0)]),
        ];
        let at_end = |t: &DocTab| render(&gc_algos::anim::frame(&t.doc, t.doc.anim.frames() / 2));
        let want = render(&t.doc);
        let want_end = at_end(&t);
        one_step(&mut t, |t| assert!(t.rasterize(id, Image::default())));
        let l = t.doc.find(id).unwrap();
        assert!(matches!(l.kind, LayerKind::Image(_)) && l.clip);
        assert_eq!(l.tracks.len(), 1, "size keys have nothing to act on");
        assert!(render(&t.doc) == want);
        assert!(at_end(&t) == want_end, "the keyed frame moved");
    }

    #[test]
    fn place_and_nudge_image() {
        let mut t = DocTab::new(Document::new(Image::new(100, 60)), "t");
        let fx = t.add_effect("atkinson");
        t.select_only(fx);
        let id = t.place_image(Image::new(20, 10), "pic");
        assert_eq!(ids(&t.doc.layers), [fx, id]);
        let pos = |t: &DocTab| match &t.doc.find(id).unwrap().kind {
            LayerKind::Image(im) => (im.x, im.y),
            _ => panic!(),
        };
        assert_eq!(pos(&t), (40, 25));
        let steps = t.history.position();
        assert!(t.nudge(1, 0) && t.nudge(10, -1));
        t.commit_edit();
        assert_eq!(pos(&t), (51, 24));
        assert_eq!(t.history.position(), steps + 1);
        assert_eq!(t.history.labels().last().unwrap(), "Move image");
        t.undo();
        assert_eq!(pos(&t), (40, 25));
        // An effect layer moves its result, in fractions of the canvas.
        t.select_only(fx);
        assert!(t.nudge(10, -6));
        t.commit_edit();
        assert_eq!(t.history.labels().last().unwrap(), "Move effect");
        match &t.doc.find(fx).unwrap().kind {
            LayerKind::Effect(e) => assert_eq!((e.place.x, e.place.y), (0.1, -0.1)),
            _ => panic!(),
        }
    }

    #[test]
    fn several_layers_shift_in_one_step_and_undo_together() {
        let mut t = DocTab::new(Document::new(Image::new(100, 60)), "t");
        let a = t.place_image(Image::new(20, 10), "a");
        let b = t.place_image(Image::new(10, 10), "b");
        let pos = |t: &DocTab, id| match &t.doc.find(id).unwrap().kind {
            LayerKind::Image(im) => (im.x, im.y),
            _ => panic!(),
        };
        let steps = t.history.position();
        assert!(t.shift_layers(&[(a, -5, 0), (b, 0, 7)], "Align"));
        assert_eq!((pos(&t, a), pos(&t, b)), ((35, 25), (45, 32)));
        assert_eq!(t.history.position(), steps + 1);
        assert_eq!(t.history.labels().last().unwrap(), "Align");
        t.undo();
        assert_eq!((pos(&t, a), pos(&t, b)), ((40, 25), (45, 25)));
        // Nothing to move — no step.
        assert!(!t.shift_layers(&[(a, 0, 0)], "Align"));
        assert_eq!(t.history.position(), steps);
    }

    fn render(doc: &Document) -> Image {
        let r = gc_algos::Renderer::new(1 << 26).render(doc);
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        (*r.image).clone()
    }

    fn raster(t: &DocTab, id: LayerId) -> Image {
        render(&t.doc.upto(id).unwrap())
    }

    /// An opaque source; an effect with transparency, an effect with a mask, a group with effects, an image.
    fn stack() -> (DocTab, [LayerId; 5]) {
        let src = Image::from_fn(48, 32, |x, y| {
            image::Rgba([(x * 5) as u8, (y * 8) as u8, ((x + y) * 3) as u8, 255])
        });
        let mut t = DocTab::new(Document::new(src), "t");
        let a = t.add_effect("bayer-matrix");
        t.doc.find_mut(a).unwrap().opacity = 0.6;
        let b = t.add_effect("atkinson");
        let mut m = gc_core::Mask::filled(48, 32, 0);
        for y in 0..32 {
            for x in 0..24 {
                m.data[y * 48 + x] = 255;
            }
        }
        t.doc.find_mut(b).unwrap().mask = Some(m);
        let c = t.add_effect("atkinson");
        let d = t.add_effect("bayer-matrix");
        t.select_only(c);
        t.toggle_selected(d);
        t.group_targets("G");
        let g = t.selected.unwrap();
        t.doc.find_mut(g).unwrap().opacity = 0.7;
        let e = t.place_image(
            Image::from_pixel(10, 10, image::Rgba([250, 20, 20, 255])),
            "e",
        );
        (t, [a, b, g, d, e])
    }

    #[test]
    fn rasterize_merge_flatten_keep_the_picture() {
        let (mut t, [a, b, g, d, e]) = stack();
        let want = render(&t.doc);
        // A layer in a group: the raster is what accumulated inside the group; the neighbour below it is turned off.
        let r = raster(&t, d);
        one_step(&mut t, |t| assert!(t.rasterize(d, r)));
        assert!(matches!(t.doc.find(d).unwrap().kind, LayerKind::Image(_)));
        let c = t.doc.find(g).unwrap().children().unwrap()[0].id;
        assert!(!t.doc.find(c).unwrap().visible);
        assert_eq!(render(&t.doc), want);
        // An image merges with the group below it; the layers below the group are turned off.
        assert_eq!(t.merge_target(e), Some(g));
        let r = raster(&t, e);
        one_step(&mut t, |t| assert!(t.merge_down(e, r)));
        assert!(t.doc.find(g).is_none());
        assert_eq!(t.doc.find(e).unwrap().name, "G");
        assert!(!t.doc.find(a).unwrap().visible && !t.doc.find(b).unwrap().visible);
        assert_eq!(render(&t.doc), want);
        assert_eq!(t.merge_target(a), None);
        let r = render(&t.doc);
        one_step(&mut t, |t| assert!(t.flatten(r, "Flat")));
        assert_eq!(t.doc.layers.len(), 1);
        assert_eq!(render(&t.doc), want);
    }

    #[test]
    fn rasterize_refuses_hidden_and_locked() {
        let (mut t, [a, b, ..]) = stack();
        t.set_visible(b, false);
        let r = raster(&t, b);
        assert!(!t.rasterize(b, r.clone()));
        t.set_visible(b, true);
        t.select_only(b);
        t.toggle_lock();
        assert!(!t.rasterize(b, r.clone()));
        assert_eq!(t.merge_target(b), None);
        assert!(!t.merge_down(b, r.clone()));
        assert_eq!(t.notice.take(), Some(LOCKED_NOTICE));
        assert!(!t.flatten(r, "Flat"));
        assert!(t.doc.find(a).is_some());
    }
}
