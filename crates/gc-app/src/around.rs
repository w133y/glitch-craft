//! What is around the document and not in it: the selection and the path the pen is drawing.
//! Their changes are steps of the same history (as in Photoshop), so Ctrl+Z takes back a pen
//! point or a selection, and "History" shows them; the document stays unchanged and unmarked.
use crate::selection::{PenNode, Selection, Shape};
use gc_core::history::Command;
use gc_core::{Document, LayerId, doc::DocError};
use std::sync::{Arc, Mutex};

/// The path being drawn now (document coordinates).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PenDraft {
    pub nodes: Vec<PenNode>,
    /// The open path layer being drawn further.
    pub layer: Option<LayerId>,
}

#[derive(Clone, Debug, Default)]
pub struct Around {
    pub pen: Option<PenDraft>,
    pub selection: Option<Selection>,
}

fn same_selection(a: &Option<Selection>, b: &Option<Selection>) -> bool {
    match (a, b) {
        (Some(x), Some(y)) => {
            if let (Shape::Pixels(p), Shape::Pixels(q)) = (&x.shape, &y.shape)
                && Arc::ptr_eq(p, q)
            {
                return x.feather == y.feather && x.inverted == y.inverted;
            }
            x == y
        }
        (None, None) => true,
        _ => false,
    }
}

impl Around {
    pub fn is(&self, pen: &Option<PenDraft>, selection: &Option<Selection>) -> bool {
        self.pen == *pen && same_selection(&self.selection, selection)
    }

    /// The history label of the change from `self` to `now`.
    fn label_to(&self, now: &Around) -> &'static str {
        let same_sel = same_selection(&self.selection, &now.selection);
        match (&self.pen, &now.pen) {
            (Some(_), None) if same_sel => return "Cancel path",
            (Some(_), None) => return "Close path",
            (a, Some(b)) if a.as_ref() != Some(b) => {
                let n = a.as_ref().map_or(0, |a| a.nodes.len());
                return match b.nodes.len() {
                    m if m > n => "Pen point",
                    m if m < n => "Remove point",
                    _ => "Edit path",
                };
            }
            _ => {}
        }
        let path = |x: &Option<Selection>| {
            x.as_ref()
                .is_some_and(|x| matches!(x.shape, Shape::Pen { .. }))
        };
        match (&self.selection, &now.selection) {
            (_, None) => "Deselect",
            (a, b) if path(a) && path(b) => "Edit path",
            _ => "Select",
        }
    }
}

/// Where a step leaves the state to restore: the tab takes it after undo / redo.
pub type Mail = Arc<Mutex<Option<Arc<Around>>>>;

/// A history step: the selection or the pen draft changed.
pub struct AroundStep {
    before: Arc<Around>,
    after: Arc<Around>,
    label: &'static str,
    mail: Mail,
}

impl AroundStep {
    pub fn new(before: Arc<Around>, after: Arc<Around>, mail: Mail) -> Self {
        Self {
            label: before.label_to(&after),
            before,
            after,
            mail,
        }
    }

    fn send(&self, a: &Arc<Around>) {
        *self.mail.lock().expect("mail") = Some(a.clone());
    }
}

impl Command for AroundStep {
    fn apply(&mut self, _: &mut Document) -> Result<(), DocError> {
        self.send(&self.after);
        Ok(())
    }
    fn revert(&mut self, _: &mut Document) -> Result<(), DocError> {
        self.send(&self.before);
        Ok(())
    }
    fn label(&self) -> String {
        self.label.into()
    }
    fn touches_doc(&self) -> bool {
        false
    }
}
