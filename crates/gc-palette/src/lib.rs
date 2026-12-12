mod builtin;
mod io;
pub use builtin::{builtin, find_builtin};
pub use io::extract;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Rgb(pub u8, pub u8, pub u8);

impl TryFrom<String> for Rgb {
    type Error = PaletteError;
    fn try_from(s: String) -> Result<Self, PaletteError> {
        Rgb::from_hex(&s).ok_or(PaletteError::Color(s))
    }
}

impl From<Rgb> for String {
    fn from(c: Rgb) -> String {
        c.to_hex()
    }
}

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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "PaletteFile", into = "PaletteFile")]
pub struct Palette {
    pub name: String,
    pub category: String,
    pub colors: Vec<Rgb>,
}

#[derive(Serialize, Deserialize)]
pub struct PaletteFile {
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

impl TryFrom<PaletteFile> for Palette {
    type Error = PaletteError;
    fn try_from(f: PaletteFile) -> Result<Self, PaletteError> {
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
}

impl From<Palette> for PaletteFile {
    fn from(p: Palette) -> Self {
        Self {
            name: p.name,
            category: p.category,
            colors: p.colors.iter().map(|c| c.to_hex()).collect(),
        }
    }
}

impl Palette {
    pub fn new(name: &str, category: &str, colors: Vec<Rgb>) -> Self {
        Self {
            name: name.into(),
            category: category.into(),
            colors,
        }
    }

    /// For built-in palettes: panics on invalid hex (checked by a test).
    pub fn from_hex_list(name: &str, category: &str, hex: &str) -> Self {
        let colors = hex
            .split_whitespace()
            .map(|h| Rgb::from_hex(h).unwrap_or_else(|| panic!("bad hex {h} in {name}")))
            .collect();
        Self::new(name, category, colors)
    }

    pub fn from_json(s: &str) -> Result<Self, PaletteError> {
        let f: PaletteFile = serde_json::from_str(s)?;
        Self::try_from(f)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("palette serializes")
    }

    /// The squared "redmean" distance (an approximation of perceptual distance), colours in 0..1.
    pub fn distance(c: [f32; 3], q: [f32; 3]) -> f32 {
        let rm = (c[0] + q[0]) * 0.5;
        let (dr, dg, db) = (c[0] - q[0], c[1] - q[1], c[2] - q[2]);
        (2.0 + rm) * dr * dr + 4.0 * dg * dg + (3.0 - rm) * db * db
    }

    /// The nearest colour by the "redmean" metric.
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

    /// The palette prepared for many nearest-colour lookups (in a pixel loop).
    pub fn lookup(&self) -> Lookup {
        Lookup {
            colors: self.colors.clone(),
            f: self.colors.iter().map(|c| c.to_f32()).collect(),
        }
    }

    /// Keeps `n` (at least 2) colours, picked evenly by brightness,
    /// including the darkest and the lightest.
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

/// [`Palette::nearest`] with the colours converted to floats once: the same choice, faster.
#[derive(Clone, Debug)]
pub struct Lookup {
    colors: Vec<Rgb>,
    f: Vec<[f32; 3]>,
}

impl Lookup {
    /// The same index as [`Palette::nearest_index`].
    pub fn index(&self, c: [f32; 3]) -> usize {
        let mut best = (f32::MAX, 0);
        for (i, &q) in self.f.iter().enumerate() {
            let d = Palette::distance(c, q);
            if d < best.0 {
                best = (d, i);
            }
        }
        best.1
    }

    pub fn color(&self, i: usize) -> Rgb {
        self.colors[i]
    }

    /// Colour `i` as floats (0..1).
    pub fn color_f32(&self, i: usize) -> [f32; 3] {
        self.f[i]
    }

    pub fn len(&self) -> usize {
        self.colors.len()
    }

    pub fn is_empty(&self) -> bool {
        self.colors.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookup_picks_like_nearest() {
        let p = Palette::from_hex_list("x", "x", "#000000 #ff0000 #00ff00 #0000ff #808080 #ffffff");
        let lk = p.lookup();
        for i in 0..400u32 {
            let c = [
                (i * 37 % 101) as f32 / 90.0 - 0.05,
                (i * 53 % 97) as f32 / 90.0 - 0.05,
                (i * 71 % 89) as f32 / 80.0 - 0.05,
            ];
            assert_eq!(lk.color(lk.index(c)), p.nearest(c), "{c:?}");
        }
    }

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
    fn serde_embeds_palette_as_hex() {
        let p = bw();
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!(v["colors"][1], "#ffffff");
        let back: Palette = serde_json::from_value(v).unwrap();
        assert_eq!(back, p);
        assert!(serde_json::from_str::<Palette>(r#"{"name":"x","colors":[]}"#).is_err());
        assert!(serde_json::from_str::<Rgb>(r##""#12345""##).is_err());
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
