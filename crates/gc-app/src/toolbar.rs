//! The tools panel layout: blocks (between separators) of slots, a slot being a group of tools
//! that shares one button (its face shown, the rest in a fly-out). Kept in `settings.json`;
//! every tool is always on the panel exactly once.
use crate::Tool;
use serde::{Deserialize, Serialize};

/// A button of the panel: one tool or a group of them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slot {
    pub tools: Vec<Tool>,
    /// Which of `tools` the button shows.
    #[serde(default)]
    pub face: usize,
}

impl Slot {
    fn one(t: Tool) -> Self {
        Self {
            tools: vec![t],
            face: 0,
        }
    }

    /// The tool the button shows.
    pub fn shown(&self) -> Tool {
        self.tools[self.face.min(self.tools.len() - 1)]
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layout {
    pub blocks: Vec<Vec<Slot>>,
}

impl Default for Layout {
    /// Every tool on its own (dodge and burn share a button, as in Photoshop), in three
    /// blocks: moving and looking, selecting, painting.
    fn default() -> Self {
        use Tool::*;
        let block = |ts: &[Tool]| ts.iter().map(|&t| Slot::one(t)).collect();
        let mut l = Self {
            blocks: vec![
                block(&[Move, Crop, Text, Hand, Zoom]),
                block(&[RectSelect, EllipseSelect, Lasso, Pen, MagicWand]),
                block(&[
                    Paint, Pencil, Brush, Eraser, Dodge, Burn, Liquify, Shape, Bucket, Eyedropper,
                ]),
            ],
        };
        l.group_with(Burn, Dodge);
        l.show(Dodge);
        l
    }
}

impl Layout {
    /// A layout as read from a file made whole: no tool twice, none missing (new ones go to
    /// the end), no empty groups or blocks, faces within their groups.
    pub fn normalized(mut self) -> Self {
        let mut seen = Vec::new();
        for block in &mut self.blocks {
            for slot in block.iter_mut() {
                slot.tools.retain(|t| {
                    let first = !seen.contains(t);
                    seen.push(*t);
                    first
                });
                slot.face = slot.face.min(slot.tools.len().saturating_sub(1));
            }
            block.retain(|s| !s.tools.is_empty());
        }
        self.blocks.retain(|b| !b.is_empty());
        let missing: Vec<Slot> = Tool::ALL
            .iter()
            .filter(|t| !seen.contains(t))
            .map(|&t| Slot::one(t))
            .collect();
        if !missing.is_empty() {
            match self.blocks.last_mut() {
                Some(b) => b.extend(missing),
                None => self.blocks.push(missing),
            }
        }
        self
    }

    /// Where the tool is: (block, slot, place in the group).
    pub fn find(&self, t: Tool) -> Option<(usize, usize, usize)> {
        self.blocks.iter().enumerate().find_map(|(b, block)| {
            block
                .iter()
                .enumerate()
                .find_map(|(s, slot)| slot.tools.iter().position(|&x| x == t).map(|i| (b, s, i)))
        })
    }

    /// Make the tool its group's face (it was picked).
    pub fn show(&mut self, t: Tool) {
        if let Some((b, s, i)) = self.find(t) {
            self.blocks[b][s].face = i;
        }
    }

    /// Take the tool out of where it is; its slot goes if it was alone. Returns where the slot
    /// was and whether it went.
    fn take(&mut self, t: Tool) -> Option<(usize, usize, bool)> {
        let (b, s, i) = self.find(t)?;
        let slot = &mut self.blocks[b][s];
        slot.tools.remove(i);
        if slot.face > i || slot.face >= slot.tools.len() {
            slot.face = slot.face.saturating_sub(1);
        }
        let gone = slot.tools.is_empty();
        if gone {
            self.blocks[b].remove(s);
        }
        Some((b, s, gone))
    }

    /// Put the tool on its own button at `index` of block `block` (as counted before the move).
    pub fn move_to(&mut self, t: Tool, block: usize, index: usize) {
        let before = self.clone();
        let Some((b, s, gone)) = self.take(t) else {
            return;
        };
        let mut index = index;
        if gone && b == block && s < index {
            index -= 1;
        }
        // A block that emptied: the ones after it moved up.
        let mut block = block;
        if self.blocks[b].is_empty() {
            self.blocks.remove(b);
            if block > b {
                block -= 1;
            } else if block == b {
                *self = before;
                return;
            }
        }
        let Some(target) = self.blocks.get_mut(block) else {
            *self = before;
            return;
        };
        target.insert(index.min(target.len()), Slot::one(t));
    }

    /// Put the tool in the group of `with` (and show it there).
    pub fn group_with(&mut self, t: Tool, with: Tool) {
        if t == with || self.find(with).is_none() {
            return;
        }
        let before = self.clone();
        if self.take(t).is_none() {
            return;
        }
        self.blocks.retain(|b| !b.is_empty());
        match self.find(with) {
            Some((b, s, _)) => {
                let slot = &mut self.blocks[b][s];
                slot.tools.push(t);
                slot.face = slot.tools.len() - 1;
            }
            None => *self = before,
        }
    }

    /// Take the tool out of its group onto its own button right after it.
    pub fn ungroup(&mut self, t: Tool) {
        let Some((b, s, _)) = self.find(t) else {
            return;
        };
        if self.blocks[b][s].tools.len() < 2 {
            return;
        }
        self.take(t);
        self.blocks[b].insert(s + 1, Slot::one(t));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Tool::*;

    fn faces(l: &Layout) -> Vec<Vec<Tool>> {
        l.blocks
            .iter()
            .map(|b| b.iter().map(Slot::shown).collect())
            .collect()
    }

    fn count(l: &Layout) -> usize {
        l.blocks.iter().flatten().map(|s| s.tools.len()).sum()
    }

    #[test]
    fn the_default_has_every_tool_once() {
        let l = Layout::default();
        assert_eq!(count(&l), Tool::ALL.len());
        assert_eq!(l.clone().normalized(), l);
    }

    #[test]
    fn grouping_shows_the_tool_and_ungrouping_puts_it_beside() {
        let mut l = Layout::default();
        l.group_with(Pencil, Paint);
        let (b, s, _) = l.find(Paint).unwrap();
        assert_eq!(l.blocks[b][s].tools, [Paint, Pencil]);
        assert_eq!(l.blocks[b][s].shown(), Pencil);
        assert_eq!(l.find(Pencil).unwrap().1, s);
        assert_eq!(count(&l), Tool::ALL.len());
        // Picking another tool of the group makes it the face.
        l.show(Paint);
        assert_eq!(l.blocks[b][s].shown(), Paint);
        // Out of the group: its own button right after it.
        l.ungroup(Pencil);
        assert_eq!(l.blocks[b][s].tools, [Paint]);
        assert_eq!(l.blocks[b][s + 1].tools, [Pencil]);
        assert_eq!(l, Layout::default());
        // Into a group in another block; the face was the last one.
        l.group_with(Zoom, Lasso);
        l.group_with(Hand, Lasso);
        let (b, s, _) = l.find(Lasso).unwrap();
        assert_eq!(l.blocks[b][s].tools, [Lasso, Zoom, Hand]);
        assert_eq!(l.blocks[0].len(), 3, "Move, Crop, Text left");
        // Taking the face out shows the one before it.
        l.ungroup(Hand);
        assert_eq!(l.blocks[b][s].shown(), Zoom);
        // Grouping with itself or an unknown place changes nothing.
        let same = l.clone();
        l.group_with(Lasso, Lasso);
        assert_eq!(l, same);
    }

    #[test]
    fn moving_puts_a_tool_on_its_own_where_dropped() {
        let mut l = Layout::default();
        // Down within its block: the index counts the buttons before the move.
        l.move_to(Move, 0, 3);
        assert_eq!(faces(&l)[0], [Crop, Text, Move, Hand, Zoom]);
        // To another block, at its start.
        l.move_to(Eyedropper, 0, 0);
        assert_eq!(faces(&l)[0][0], Eyedropper);
        assert_eq!(faces(&l)[2].len(), 8);
        // Out of a group.
        l.group_with(Bucket, Shape);
        l.move_to(Bucket, 1, 99);
        assert_eq!(*faces(&l)[1].last().unwrap(), Bucket);
        assert_eq!(count(&l), Tool::ALL.len());
        // The last tool of a block moved to that block: nothing to do.
        let mut one = Layout {
            blocks: vec![vec![Slot::one(Move)], Layout::default().blocks[1].clone()],
        }
        .normalized();
        let before = one.clone();
        one.move_to(Move, 0, 0);
        assert_eq!(one, before);
        // Emptying a block: the blocks after it move up.
        one.move_to(Move, 1, 0);
        assert_eq!(faces(&one)[0][0], Move);
    }

    #[test]
    fn a_layout_from_a_file_is_made_whole() {
        let l = Layout {
            blocks: vec![
                vec![
                    Slot {
                        tools: vec![Move, Move, Crop],
                        face: 7,
                    },
                    Slot {
                        tools: vec![],
                        face: 0,
                    },
                ],
                vec![],
                vec![Slot::one(Crop)],
            ],
        }
        .normalized();
        assert_eq!(l.blocks[0][0].tools, [Move, Crop]);
        assert_eq!(l.blocks[0][0].face, 1);
        assert_eq!(count(&l), Tool::ALL.len(), "the missing ones added");
        assert_eq!(l.blocks.len(), 1);
        let json = serde_json::to_string(&l).unwrap();
        let back: Layout = serde_json::from_str(&json).unwrap();
        assert_eq!(back, l);
    }
}
