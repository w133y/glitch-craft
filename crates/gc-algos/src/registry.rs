use crate::{Effect, basic};

static ALL: &[&dyn Effect] = &[&basic::ColorSeparation, &basic::Original];

pub fn all() -> &'static [&'static dyn Effect] {
    ALL
}

pub fn get(id: &str) -> Option<&'static dyn Effect> {
    ALL.iter().copied().find(|e| e.meta().id == id)
}
