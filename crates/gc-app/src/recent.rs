//! Recent files: up to 8 paths in `%APPDATA%\GlitchCraft\recent.json` (newest first).
use std::path::{Path, PathBuf};

pub const MAX: usize = 8;

#[derive(Default)]
pub struct Recent {
    /// The list file; `None` — in memory only (tests, no settings folder).
    file: Option<PathBuf>,
    items: Vec<PathBuf>,
}

impl Recent {
    pub fn in_memory() -> Self {
        Self::default()
    }

    /// Read the list (a corrupt or missing file — an empty list).
    pub fn load(file: Option<PathBuf>) -> Self {
        let items = file
            .as_ref()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .and_then(|j| serde_json::from_str::<Vec<PathBuf>>(&j).ok())
            .unwrap_or_default()
            .into_iter()
            .take(MAX)
            .collect();
        Self { file, items }
    }

    pub fn default_file() -> Option<PathBuf> {
        crate::palettes::config_dir().map(|d| d.join("recent.json"))
    }

    pub fn items(&self) -> &[PathBuf] {
        &self.items
    }

    /// Move a path to the top (no repeats), trim to `MAX`, save.
    pub fn push(&mut self, path: &Path) {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        self.items.retain(|p| p != &path);
        self.items.insert(0, path);
        self.items.truncate(MAX);
        self.save();
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.save();
    }

    pub fn remove(&mut self, path: &Path) {
        self.items.retain(|p| p != path);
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

    #[test]
    fn newest_first_unique_capped_and_persisted() {
        let dir = std::env::temp_dir().join(format!("gc-recent-{}", std::process::id()));
        let file = dir.join("recent.json");
        let mut r = Recent::load(Some(file.clone()));
        assert!(r.items().is_empty());
        for i in 0..10 {
            r.push(&dir.join(format!("{i}.png")));
        }
        r.push(&dir.join("5.png"));
        let names: Vec<String> = r
            .items()
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into())
            .collect();
        assert_eq!(
            names,
            [
                "5.png", "9.png", "8.png", "7.png", "6.png", "4.png", "3.png", "2.png"
            ]
        );
        r.remove(&dir.join("9.png"));
        let again = Recent::load(Some(file));
        assert_eq!(again.items(), r.items());
        assert_eq!(again.items().len(), 7);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
