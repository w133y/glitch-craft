//! Palette exchange: GIMP `.gpl`, `.hex` text (a colour per line) and extracting colours
//! from an image (median cut).
use crate::{Palette, PaletteError, Rgb};

impl Palette {
    /// GIMP Palette (`.gpl`).
    pub fn to_gpl(&self) -> String {
        let mut s = format!("GIMP Palette\nName: {}\nColumns: 8\n#\n", self.name);
        for c in &self.colors {
            s += &format!("{:3} {:3} {:3}\t{}\n", c.0, c.1, c.2, c.to_hex());
        }
        s
    }

    /// Parsing `.gpl`; the name from the `Name:` line or `fallback_name`.
    pub fn from_gpl(text: &str, fallback_name: &str) -> Result<Self, PaletteError> {
        let mut name = fallback_name.to_string();
        let mut colors = Vec::new();
        for line in text.lines() {
            let l = line.trim();
            if l.is_empty() || l.starts_with('#') || l == "GIMP Palette" {
                continue;
            }
            if let Some(n) = l.strip_prefix("Name:") {
                name = n.trim().to_string();
                continue;
            }
            if l.contains(':') {
                continue; // Columns: etc.
            }
            let mut it = l.split_whitespace().map(str::parse::<u8>);
            match (it.next(), it.next(), it.next()) {
                (Some(Ok(r)), Some(Ok(g)), Some(Ok(b))) => colors.push(Rgb(r, g, b)),
                _ => return Err(PaletteError::Color(l.to_string())),
            }
        }
        if colors.is_empty() {
            return Err(PaletteError::Empty);
        }
        Ok(Palette::new(&name, "", colors))
    }

    /// `#rrggbb` text, one per line.
    pub fn to_hex_text(&self) -> String {
        self.colors.iter().map(|c| c.to_hex() + "\n").collect()
    }

    /// `rrggbb` / `#rrggbb` colours separated by spaces, commas or lines.
    pub fn from_hex_text(text: &str, name: &str) -> Result<Self, PaletteError> {
        let colors = text
            .split(|c: char| c.is_whitespace() || c == ',' || c == ';')
            .filter(|t| !t.is_empty())
            .map(|t| Rgb::from_hex(t).ok_or_else(|| PaletteError::Color(t.to_string())))
            .collect::<Result<Vec<_>, _>>()?;
        if colors.is_empty() {
            return Err(PaletteError::Empty);
        }
        Ok(Palette::new(name, "", colors))
    }
}

/// Up to `n` dominant colours (median cut): the box with the largest channel range
/// is split, the box colour is the mean. Deterministic; exact colours if there are ≤ `n` of them.
pub fn extract(pixels: &[Rgb], n: usize) -> Vec<Rgb> {
    if pixels.is_empty() || n == 0 {
        return Vec::new();
    }
    // At most ~200k samples (a uniform step).
    let step = (pixels.len() / 200_000).max(1);
    let sample: Vec<Rgb> = pixels.iter().step_by(step).copied().collect();
    let mut boxes: Vec<Vec<Rgb>> = vec![sample];
    let channel = |c: &Rgb, k: usize| [c.0, c.1, c.2][k];
    let range = |b: &[Rgb]| -> (u8, usize) {
        (0..3)
            .map(|k| {
                let (lo, hi) = b.iter().fold((255u8, 0u8), |(lo, hi), c| {
                    (lo.min(channel(c, k)), hi.max(channel(c, k)))
                });
                (hi - lo, k)
            })
            .max_by_key(|&(r, k)| (r, std::cmp::Reverse(k)))
            .unwrap_or((0, 0))
    };
    while boxes.len() < n {
        let Some((i, k)) = boxes
            .iter()
            .enumerate()
            .map(|(i, b)| (i, range(b)))
            .filter(|(_, (r, _))| *r > 0)
            .max_by_key(|&(i, (r, _))| (r, std::cmp::Reverse(i)))
            .map(|(i, (_, k))| (i, k))
        else {
            break; // all boxes are single-coloured
        };
        let mut b = boxes.swap_remove(i);
        b.sort_unstable_by_key(|c| (channel(c, k), c.0, c.1, c.2));
        // The split is at the median, but not inside a run of equal channel values.
        let mid = b.len() / 2;
        let v = channel(&b[mid], k);
        let cut = match b.iter().position(|c| channel(c, k) == v) {
            Some(0) => b
                .iter()
                .rposition(|c| channel(c, k) == v)
                .map_or(mid, |p| p + 1),
            Some(p) => p,
            None => mid,
        };
        let hi = b.split_off(cut);
        boxes.push(b);
        boxes.push(hi);
    }
    let mut out: Vec<Rgb> = boxes
        .iter()
        .filter(|b| !b.is_empty())
        .map(|b| {
            let s = b.iter().fold([0u64; 3], |s, c| {
                [s[0] + c.0 as u64, s[1] + c.1 as u64, s[2] + c.2 as u64]
            });
            let n = b.len() as u64;
            Rgb(
                ((s[0] + n / 2) / n) as u8,
                ((s[1] + n / 2) / n) as u8,
                ((s[2] + n / 2) / n) as u8,
            )
        })
        .collect();
    // From dark to light — handier for gradient palettes.
    out.sort_by(|a, b| {
        a.luma()
            .total_cmp(&b.luma())
            .then((a.0, a.1, a.2).cmp(&(b.0, b.1, b.2)))
    });
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpl_roundtrip_and_gimp_header() {
        let p = Palette::new("Мої", "", vec![Rgb(1, 2, 3), Rgb(255, 128, 0)]);
        let txt = p.to_gpl();
        assert!(txt.starts_with("GIMP Palette\nName: Мої\n"));
        let q = Palette::from_gpl(&txt, "x").unwrap();
        assert_eq!(
            (q.name.as_str(), q.colors.clone()),
            ("Мої", p.colors.clone())
        );
        let gimp =
            "GIMP Palette\nName: Test\nColumns: 4\n#\n  0   0   0\tBlack\n255 255 255\tWhite\n";
        let g = Palette::from_gpl(gimp, "x").unwrap();
        assert_eq!(g.colors, vec![Rgb(0, 0, 0), Rgb(255, 255, 255)]);
        assert!(Palette::from_gpl("GIMP Palette\nName: E\n", "x").is_err());
        assert!(Palette::from_gpl("1 2 x", "x").is_err());
    }

    #[test]
    fn hex_text_roundtrip_and_separators() {
        let p = Palette::from_hex_text("#000000, ffffff;\n#ff0000", "h").unwrap();
        assert_eq!(
            p.colors,
            vec![Rgb(0, 0, 0), Rgb(255, 255, 255), Rgb(255, 0, 0)]
        );
        let q = Palette::from_hex_text(&p.to_hex_text(), "h").unwrap();
        assert_eq!(q.colors, p.colors);
        assert!(Palette::from_hex_text("#12345", "h").is_err());
        assert!(Palette::from_hex_text("  ", "h").is_err());
    }

    #[test]
    fn extract_exact_colors_and_count() {
        let mut px = vec![Rgb(10, 200, 30); 500];
        px.extend(vec![Rgb(250, 5, 5); 300]);
        assert_eq!(extract(&px, 8), vec![Rgb(250, 5, 5), Rgb(10, 200, 30)]);
        // A gradient: exactly n colours, deterministic, from dark to light.
        let grad: Vec<Rgb> = (0..=255u8).map(|v| Rgb(v, v, v)).collect();
        let a = extract(&grad, 4);
        assert_eq!(a, extract(&grad, 4));
        assert_eq!(a.len(), 4);
        assert!(a.windows(2).all(|w| w[0].0 < w[1].0));
        assert!(extract(&[], 4).is_empty());
    }
}
