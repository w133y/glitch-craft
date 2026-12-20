//! Documents made lately with "New document": their size, resolution, background and timing,
//! up to 8, newest first, in `%APPDATA%\GlitchCraft\recent-new.json` — the "Recent" tab of
//! the window, to make one like them again.
use crate::ui::new_doc::{Background, NewDialog, Unit};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const MAX: usize = 8;

/// The settings of a document made.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Made {
    /// Its name (empty — it was untitled).
    pub name: String,
    pub w: u32,
    pub h: u32,
    pub unit: Unit,
    pub dpi: u32,
    pub bg: Background,
    pub color: [u8; 3],
    pub duration: f32,
    pub fps: u32,
}

impl Made {
    pub fn of(d: &NewDialog, name: &str) -> Self {
        Self {
            name: name.into(),
            w: d.w,
            h: d.h,
            unit: d.unit,
            dpi: d.dpi,
            bg: d.bg,
            color: d.color,
            duration: d.duration,
            fps: d.fps,
        }
    }

    /// The same document settings (the name aside).
    pub fn same(&self, o: &Made) -> bool {
        Made {
            name: String::new(),
            ..self.clone()
        } == Made {
            name: String::new(),
            ..o.clone()
        }
    }
}

#[derive(Default)]
pub struct RecentDocs {
    /// The list file; `None` — in memory only (tests, no settings folder).
    file: Option<PathBuf>,
    items: Vec<Made>,
}

impl RecentDocs {
    pub fn in_memory() -> Self {
        Self::default()
    }

    /// Read the list (a corrupt or missing file — an empty list).
    pub fn load(file: Option<PathBuf>) -> Self {
        let items = file
            .as_ref()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .and_then(|j| serde_json::from_str::<Vec<Made>>(&j).ok())
            .unwrap_or_default()
            .into_iter()
            .take(MAX)
            .collect();
        Self { file, items }
    }

    pub fn default_file() -> Option<PathBuf> {
        crate::palettes::config_dir().map(|d| d.join("recent-new.json"))
    }

    pub fn items(&self) -> &[Made] {
        &self.items
    }

    /// Put a document made on top (one with the same settings goes), trim to `MAX`, save.
    pub fn push(&mut self, m: Made) {
        self.items.retain(|o| !o.same(&m));
        self.items.insert(0, m);
        self.items.truncate(MAX);
        self.save();
    }

    fn save(&self) {
        let Some(f) = &self.file else { return };
        if let Some(d) = f.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Ok(j) = serde_json::to_string_pretty(&self.items) {
            let _ = std::fs::write(f, j);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(name: &str, w: u32) -> Made {
        let d = NewDialog {
            w,
            ..Default::default()
        };
        Made::of(&d, name)
    }

    #[test]
    fn newest_first_one_of_a_kind_capped_and_kept() {
        let dir = std::env::temp_dir().join(format!("gc-recent-new-{}", std::process::id()));
        let file = dir.join("recent-new.json");
        let mut r = RecentDocs::load(Some(file.clone()));
        assert!(r.items().is_empty());
        for w in 1..=10 {
            r.push(made("", w * 100));
        }
        // The same settings under another name: one entry, on top, with the new name.
        r.push(made("Poster", 500));
        let ws: Vec<u32> = r.items().iter().map(|m| m.w).collect();
        assert_eq!(ws, [500, 1000, 900, 800, 700, 600, 400, 300]);
        assert_eq!(r.items()[0].name, "Poster");
        assert_eq!(RecentDocs::load(Some(file.clone())).items(), r.items());
        // A broken file: nothing, not an error.
        std::fs::write(&file, "{").unwrap();
        assert!(RecentDocs::load(Some(file)).items().is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
