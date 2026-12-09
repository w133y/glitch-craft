//! The custom palette library: JSON files in `%APPDATA%\GlitchCraft\palettes`.
//! Built-in palettes are read-only (`gc_palette::builtin`).
use gc_palette::{Palette, Rgb};
use std::path::{Path, PathBuf};

pub const CUSTOM_CATEGORY: &str = "custom";

/// The app settings folder (`%APPDATA%\GlitchCraft`; `GLITCH_CRAFT_CONFIG` — for tests).
pub fn config_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("GLITCH_CRAFT_CONFIG") {
        return Some(PathBuf::from(d));
    }
    std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
        .map(|d| PathBuf::from(d).join("GlitchCraft"))
}

pub struct Custom {
    /// The file name in the library folder (stable when the palette is renamed).
    pub file: String,
    pub palette: Palette,
}

pub struct Library {
    dir: Option<PathBuf>,
    pub custom: Vec<Custom>,
}

/// A file name from the name: Latin letters/digits, the rest — `_`.
fn slug(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    let s = s.trim_matches('_').to_string();
    if s.is_empty() { "palette".into() } else { s }
}

impl Library {
    /// An empty library without a disk (tests, no settings folder).
    pub fn in_memory() -> Self {
        Self {
            dir: None,
            custom: Vec::new(),
        }
    }

    /// Load `*.json` from the folder (corrupt files are skipped).
    pub fn load(dir: Option<PathBuf>) -> Self {
        let mut custom = Vec::new();
        if let Some(d) = &dir
            && let Ok(rd) = std::fs::read_dir(d)
        {
            let mut files: Vec<PathBuf> = rd
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|e| e == "json"))
                .collect();
            files.sort();
            for p in files {
                let Ok(txt) = std::fs::read_to_string(&p) else {
                    continue;
                };
                if let Ok(mut palette) = Palette::from_json(&txt) {
                    palette.category = CUSTOM_CATEGORY.into();
                    let file = p.file_name().unwrap_or_default().to_string_lossy().into();
                    custom.push(Custom { file, palette });
                }
            }
        }
        Self { dir, custom }
    }

    pub fn default_dir() -> Option<PathBuf> {
        config_dir().map(|d| d.join("palettes"))
    }

    /// A name not yet used among custom and built-in ones ("Name 2", "Name 3", …).
    pub fn unique_name(&self, base: &str) -> String {
        let taken = |n: &str| {
            self.custom.iter().any(|c| c.palette.name == n)
                || gc_palette::builtin().iter().any(|p| p.name == n)
        };
        if !taken(base) {
            return base.into();
        }
        (2..)
            .map(|i| format!("{base} {i}"))
            .find(|n| !taken(n))
            .expect("infinite")
    }

    /// Add a copy of a palette (a unique name), save; returns the index.
    pub fn add(&mut self, p: &Palette) -> Result<usize, String> {
        let mut palette = p.clone();
        palette.name = self.unique_name(&p.name);
        palette.category = CUSTOM_CATEGORY.into();
        if palette.colors.is_empty() {
            palette.colors.push(Rgb(0, 0, 0));
        }
        let base = slug(&palette.name);
        let file = (1..)
            .map(|i| {
                if i == 1 {
                    format!("{base}.json")
                } else {
                    format!("{base}-{i}.json")
                }
            })
            .find(|f| {
                !self.custom.iter().any(|c| &c.file == f)
                    && self.dir.as_ref().is_none_or(|d| !d.join(f).exists())
            })
            .expect("infinite");
        self.custom.push(Custom { file, palette });
        let i = self.custom.len() - 1;
        self.save(i)?;
        Ok(i)
    }

    pub fn save(&self, i: usize) -> Result<(), String> {
        let (Some(dir), Some(c)) = (&self.dir, self.custom.get(i)) else {
            return Ok(());
        };
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        std::fs::write(dir.join(&c.file), c.palette.to_json()).map_err(|e| e.to_string())
    }

    pub fn delete(&mut self, i: usize) -> Result<(), String> {
        if i >= self.custom.len() {
            return Ok(());
        }
        let c = self.custom.remove(i);
        match &self.dir {
            Some(d) => match std::fs::remove_file(d.join(&c.file)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
                _ => Ok(()),
            },
            None => Ok(()),
        }
    }

    /// Import `.gpl`, `.hex` / `.txt` or `.json`.
    pub fn import(&mut self, path: &Path) -> Result<usize, String> {
        let txt = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let stem = path
            .file_stem()
            .map_or_else(|| "palette".into(), |s| s.to_string_lossy().to_string());
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let p = match ext.as_str() {
            "gpl" => Palette::from_gpl(&txt, &stem),
            "json" => Palette::from_json(&txt),
            _ => Palette::from_hex_text(&txt, &stem),
        }
        .map_err(|e| e.to_string())?;
        self.add(&p)
    }
}

/// Export to the format by extension (`.gpl`, `.json`, otherwise hex text).
pub fn export(p: &Palette, path: &Path) -> Result<(), String> {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let txt = match ext.as_str() {
        "gpl" => p.to_gpl(),
        "json" => p.to_json(),
        _ => p.to_hex_text(),
    };
    std::fs::write(path, txt).map_err(|e| e.to_string())
}

/// Up to `n` dominant colours of an image.
pub fn from_image(img: &gc_core::Image, n: usize) -> Vec<Rgb> {
    let px: Vec<Rgb> = img
        .pixels()
        .filter(|p| p.0[3] > 0)
        .map(|p| Rgb(p.0[0], p.0[1], p.0[2]))
        .collect();
    gc_palette::extract(&px, n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("gc-palettes-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn add_save_reload_delete() {
        let dir = tmp("lib");
        let mut lib = Library::load(Some(dir.clone()));
        assert!(lib.custom.is_empty());
        let p = Palette::new("Моя тепла", "", vec![Rgb(1, 2, 3), Rgb(200, 100, 0)]);
        let a = lib.add(&p).unwrap();
        let b = lib.add(&p).unwrap();
        assert_eq!(lib.custom[a].palette.name, "Моя тепла");
        assert_eq!(lib.custom[b].palette.name, "Моя тепла 2");
        assert_ne!(lib.custom[a].file, lib.custom[b].file);
        // A built-in palette's name is taken too.
        let c = lib
            .add(&Palette::new("1-Bit", "", vec![Rgb(0, 0, 0)]))
            .unwrap();
        assert_eq!(lib.custom[c].palette.name, "1-Bit 2");
        lib.custom[a].palette.colors.push(Rgb(9, 9, 9));
        lib.save(a).unwrap();
        let again = Library::load(Some(dir.clone()));
        assert_eq!(again.custom.len(), 3);
        let r = again
            .custom
            .iter()
            .find(|c| c.palette.name == "Моя тепла")
            .unwrap();
        assert_eq!(r.palette.colors.len(), 3);
        assert_eq!(r.palette.category, CUSTOM_CATEGORY);
        lib.delete(b).unwrap();
        assert_eq!(Library::load(Some(dir.clone())).custom.len(), 2);
        // A corrupt file does not break loading.
        std::fs::write(dir.join("broken.json"), "{oops").unwrap();
        assert_eq!(Library::load(Some(dir.clone())).custom.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_export_formats() {
        let dir = tmp("io");
        std::fs::create_dir_all(&dir).unwrap();
        let mut lib = Library::load(Some(dir.join("lib")));
        let p = Palette::new("X", "", vec![Rgb(0, 0, 0), Rgb(255, 0, 128)]);
        for ext in ["gpl", "hex", "json"] {
            let f = dir.join(format!("x.{ext}"));
            export(&p, &f).unwrap();
            let i = lib.import(&f).unwrap();
            assert_eq!(lib.custom[i].palette.colors, p.colors, "{ext}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extract_from_image_ignores_transparent() {
        let img = gc_core::Image::from_fn(4, 2, |x, _| {
            if x < 2 {
                image::Rgba([255, 0, 0, 255])
            } else {
                image::Rgba([0, 255, 0, 0])
            }
        });
        assert_eq!(from_image(&img, 4), vec![Rgb(255, 0, 0)]);
    }
}

/// Which palette is open in the editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sel {
    Builtin(usize),
    Custom(usize),
}

/// The "Palettes" window state.
pub struct Editor {
    pub open: bool,
    pub sel: Sel,
    /// How many colours to take from an image.
    pub extract_n: usize,
    /// The next click on the canvas picks a colour.
    pub eyedropper: bool,
    /// A custom palette was changed but not written yet (written when the mouse button is released).
    pub unsaved: bool,
}

impl Default for Editor {
    fn default() -> Self {
        Self {
            open: false,
            sel: Sel::Builtin(0),
            extract_n: 8,
            eyedropper: false,
            unsaved: false,
        }
    }
}

impl Editor {
    /// Open with palette `name` (a custom one takes precedence over a built-in one with the same name).
    pub fn open_with(&mut self, lib: &Library, name: &str) {
        self.open = true;
        if let Some(i) = lib.custom.iter().position(|c| c.palette.name == name) {
            self.sel = Sel::Custom(i);
        } else if let Some(i) = gc_palette::builtin().iter().position(|p| p.name == name) {
            self.sel = Sel::Builtin(i);
        }
    }

    pub fn palette<'a>(&self, lib: &'a Library) -> Option<&'a Palette> {
        match self.sel {
            Sel::Builtin(i) => gc_palette::builtin().get(i),
            Sel::Custom(i) => lib.custom.get(i).map(|c| &c.palette),
        }
    }
}
