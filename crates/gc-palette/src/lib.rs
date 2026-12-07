mod builtin;
pub use builtin::{builtin, find_builtin};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub fn from_hex(s: &str) -> Option<Rgb> {
        let s = s.trim().trim_start_matches('#');
        if s.len() != 6 {
            return None;
        }
        let v = u32::from_str_radix(s, 16).ok()?;
        Some(Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
    }
    pub fn to_hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.0, self.1, self.2)
    }
    pub fn to_f32(self) -> [f32; 3] {
        [
            self.0 as f32 / 255.0,
            self.1 as f32 / 255.0,
            self.2 as f32 / 255.0,
        ]
    }
    pub fn luma(self) -> f32 {
        let [r, g, b] = self.to_f32();
        0.299 * r + 0.587 * g + 0.114 * b
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Palette {
    pub name: String,
    pub category: String,
    pub colors: Vec<Rgb>,
}

#[derive(Serialize, Deserialize)]
struct PaletteFile {
    name: String,
    #[serde(default)]
    category: String,
    colors: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum PaletteError {
    #[error("invalid JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid color '{0}'")]
    Color(String),
    #[error("palette has no colors")]
    Empty,
}

impl Palette {
    pub fn new(name: &str, category: &str, colors: Vec<Rgb>) -> Self {
        Self {
            name: name.into(),
            category: category.into(),
            colors,
        }
    }

    /// Для вбудованих палітр: панікує на невалідному hex (перевіряється тестом).
    pub fn from_hex_list(name: &str, category: &str, hex: &str) -> Self {
        let colors = hex
            .split_whitespace()
            .map(|h| Rgb::from_hex(h).unwrap_or_else(|| panic!("bad hex {h} in {name}")))
            .collect();
        Self::new(name, category, colors)
    }

    pub fn from_json(s: &str) -> Result<Self, PaletteError> {
        let f: PaletteFile = serde_json::from_str(s)?;
        let colors = f
            .colors
            .iter()
            .map(|h| Rgb::from_hex(h).ok_or_else(|| PaletteError::Color(h.clone())))
            .collect::<Result<Vec<_>, _>>()?;
        if colors.is_empty() {
            return Err(PaletteError::Empty);
        }
        Ok(Self {
            name: f.name,
            category: f.category,
            colors,
        })
    }

    pub fn to_json(&self) -> String {
        let f = PaletteFile {
            name: self.name.clone(),
            category: self.category.clone(),
            colors: self.colors.iter().map(|c| c.to_hex()).collect(),
        };
        serde_json::to_string_pretty(&f).expect("palette serializes")
    }

    /// Квадрат «redmean»-відстані (наближення перцептивної відстані), кольори в 0..1.
    pub fn distance(c: [f32; 3], q: [f32; 3]) -> f32 {
        let rm = (c[0] + q[0]) * 0.5;
        let (dr, dg, db) = (c[0] - q[0], c[1] - q[1], c[2] - q[2]);
        (2.0 + rm) * dr * dr + 4.0 * dg * dg + (3.0 - rm) * db * db
    }

    /// Найближчий колір за «redmean»-метрикою.
    pub fn nearest_index(&self, c: [f32; 3]) -> usize {
        let mut best = (f32::MAX, 0);
        for (i, p) in self.colors.iter().enumerate() {
            let d = Self::distance(c, p.to_f32());
            if d < best.0 {
                best = (d, i);
            }
        }
        best.1
    }

    pub fn nearest(&self, c: [f32; 3]) -> Rgb {
        self.colors[self.nearest_index(c)]
    }

    /// Залишає `n` (мінімум 2) кольорів, рівномірно вибраних за яскравістю,
    /// включно з найтемнішим і найсвітлішим.
    pub fn reduced(&self, n: usize) -> Palette {
        let n = n.max(2);
        if n >= self.colors.len() {
            return self.clone();
        }
        let mut sorted = self.colors.clone();
        sorted.sort_by(|a, b| a.luma().total_cmp(&b.luma()));
        let last = sorted.len() - 1;
        let colors = (0..n)
            .map(|i| sorted[(i * last + (n - 1) / 2) / (n - 1)])
            .collect();
        Palette {
            name: self.name.clone(),
            category: self.category.clone(),
            colors,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bw() -> Palette {
        Palette::from_hex_list("BW", "Test", "#000000 #ffffff")
    }

    #[test]
    fn hex_round_trip() {
        assert_eq!(Rgb::from_hex("#1a2B3c"), Some(Rgb(0x1a, 0x2b, 0x3c)));
        assert_eq!(Rgb::from_hex("ffffff"), Some(Rgb(255, 255, 255)));
        assert_eq!(Rgb::from_hex("#fff"), None);
        assert_eq!(Rgb(1, 2, 255).to_hex(), "#0102ff");
    }

    #[test]
    fn nearest_picks_closest() {
        let p = bw();
        assert_eq!(p.nearest([0.2, 0.2, 0.2]), Rgb(0, 0, 0));
        assert_eq!(p.nearest([0.8, 0.7, 0.9]), Rgb(255, 255, 255));
        assert_eq!(p.nearest([-0.5, -0.5, -0.5]), Rgb(0, 0, 0));
        let rgb = Palette::from_hex_list("P", "T", "#ff0000 #00ff00 #0000ff");
        assert_eq!(rgb.nearest([0.9, 0.1, 0.2]), Rgb(255, 0, 0));
        assert_eq!(rgb.nearest([0.1, 0.2, 0.8]), Rgb(0, 0, 255));
    }

    #[test]
    fn reduced_keeps_extremes_and_count() {
        let g = Palette::from_hex_list("G", "T", "#000000 #333333 #666666 #999999 #cccccc #ffffff");
        let r = g.reduced(3);
        assert_eq!(r.colors.len(), 3);
        assert_eq!(r.colors[0], Rgb(0, 0, 0));
        assert_eq!(r.colors[2], Rgb(255, 255, 255));
        assert_eq!(g.reduced(100).colors.len(), 6);
        assert_eq!(g.reduced(1).colors.len(), 2);
    }

    #[test]
    fn json_round_trip_and_errors() {
        let p = Palette::from_hex_list("Duo", "Mine", "#101820 #f2aa4c");
        let back = Palette::from_json(&p.to_json()).unwrap();
        assert_eq!(back, p);
        assert!(matches!(
            Palette::from_json(r##"{"name":"x","colors":["#zzzzzz"]}"##),
            Err(PaletteError::Color(_))
        ));
        assert!(matches!(
            Palette::from_json(r#"{"name":"x","colors":[]}"#),
            Err(PaletteError::Empty)
        ));
        assert!(matches!(
            Palette::from_json("nope"),
            Err(PaletteError::Json(_))
        ));
    }

    #[test]
    fn builtin_palettes_are_valid_and_unique() {
        let all = builtin();
        assert!(all.len() >= 80, "only {} palettes", all.len());
        let mut names = std::collections::HashSet::new();
        for p in all {
            assert!(p.colors.len() >= 2, "{} too small", p.name);
            assert!(names.insert(p.name.clone()), "duplicate {}", p.name);
        }
        assert!(find_builtin("1-Bit").is_some());
    }
}
