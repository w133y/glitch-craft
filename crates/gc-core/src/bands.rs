//! Tone bands for the "Tone Shapes" effect: the 0–255 brightness range split into bands,
//! each drawn with its own shape, size and width. Stored in an effect parameter as text:
//! `start:shape:size:width;…` (bands in order, the first one starts at 0).

/// The most bands a value keeps.
pub const MAX_BANDS: usize = 8;

/// The value a new "Tone Shapes" layer starts with: dark — nothing, then growing dots,
/// a diamond and full squares in the highlights.
pub const DEFAULT: &str =
    "0:none:100:100;24:circle:40:100;70:circle:70:100;130:diamond:100:100;195:square:100:100";

#[derive(Clone, Debug, PartialEq)]
pub struct Band {
    /// The darkest tone of the band (it ends where the next one starts).
    pub start: u8,
    /// A shape name from the shape library; "none" — the band stays empty.
    pub shape: String,
    /// Shape size, % of the cell.
    pub size: f32,
    /// Horizontal stretch, % (100 — as drawn).
    pub width: f32,
}

impl Band {
    fn new(start: u8, shape: &str) -> Self {
        Self {
            start,
            shape: shape.to_string(),
            size: 100.0,
            width: 100.0,
        }
    }
}

fn clean_shape(s: &str) -> String {
    let s: String = s
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(20)
        .collect();
    if s.is_empty() { "none".into() } else { s }
}

fn num(s: Option<&str>, default: f32, lo: f32, hi: f32) -> f32 {
    s.and_then(|v| v.trim().parse::<f32>().ok())
        .filter(|v| v.is_finite())
        .unwrap_or(default)
        .clamp(lo, hi)
}

/// Reads a stored value; anything malformed is skipped, the result is normalized.
pub fn parse(s: &str) -> Vec<Band> {
    let bands = s
        .split(';')
        .filter_map(|part| {
            let mut f = part.split(':');
            let start = f.next()?.trim().parse::<f32>().ok()?;
            if !start.is_finite() {
                return None;
            }
            Some(Band {
                start: start.clamp(0.0, 255.0).round() as u8,
                shape: clean_shape(f.next().unwrap_or("none")),
                size: num(f.next(), 100.0, 0.0, 300.0),
                width: num(f.next(), 100.0, 10.0, 300.0),
            })
        })
        .collect();
    normalize(bands)
}

/// Sorted by start, no two bands on one tone, the first starting at 0, at most
/// `MAX_BANDS`; never empty.
pub fn normalize(mut b: Vec<Band>) -> Vec<Band> {
    b.sort_by_key(|x| x.start);
    b.dedup_by_key(|x| x.start);
    b.truncate(MAX_BANDS);
    match b.first_mut() {
        Some(f) => f.start = 0,
        None => b.push(Band::new(0, "circle")),
    }
    b
}

fn trim(v: f32) -> String {
    let s = format!("{:.1}", v);
    s.strip_suffix(".0").map(str::to_string).unwrap_or(s)
}

pub fn format(b: &[Band]) -> String {
    b.iter()
        .map(|x| format!("{}:{}:{}:{}", x.start, x.shape, trim(x.size), trim(x.width)))
        .collect::<Vec<_>>()
        .join(";")
}

/// A stored value made valid (for parameter sanitizing).
pub fn sanitize(s: &str) -> String {
    format(&parse(s))
}

/// The last tone of band `i`.
pub fn end(b: &[Band], i: usize) -> u8 {
    b.get(i + 1).map_or(255, |n| n.start.saturating_sub(1))
}

/// The band a tone (0…255) falls into.
pub fn band_at(b: &[Band], tone: f32) -> usize {
    b.iter().rposition(|x| x.start as f32 <= tone).unwrap_or(0)
}

/// Splits band `i` in two halves (the new one copies it); false if it is one tone wide or
/// there are already `MAX_BANDS`.
pub fn split(b: &mut Vec<Band>, i: usize) -> bool {
    if i >= b.len() || b.len() >= MAX_BANDS {
        return false;
    }
    let (s, e) = (b[i].start as u32, end(b, i) as u32);
    if e <= s {
        return false;
    }
    let mut n = b[i].clone();
    n.start = (s + (e - s).div_ceil(2)) as u8;
    b.insert(i + 1, n);
    true
}

/// Gives every band the same share of the tones.
pub fn distribute(b: &mut [Band]) {
    let n = b.len().max(1) as f32;
    for (i, x) in b.iter_mut().enumerate() {
        x.start = (i as f32 * 256.0 / n).round().min(255.0) as u8;
    }
}

/// Reverses which shape (with its size and width) goes to which band; the ranges stay.
pub fn reverse(b: &mut [Band]) {
    let starts: Vec<u8> = b.iter().map(|x| x.start).collect();
    b.reverse();
    for (x, s) in b.iter_mut().zip(starts) {
        x.start = s;
    }
}

/// Removes band `i` (the one before takes its tones); the last band is never removed.
pub fn remove(b: &mut Vec<Band>, i: usize) -> bool {
    if b.len() < 2 || i >= b.len() {
        return false;
    }
    b.remove(i);
    b[0].start = 0;
    true
}

/// Moves where band `i` starts, between its neighbours (band 0 always starts at 0).
pub fn set_start(b: &mut [Band], i: usize, v: f32) {
    if i == 0 || i >= b.len() {
        return;
    }
    let lo = b[i - 1].start as f32 + 1.0;
    let hi = b.get(i + 1).map_or(255.0, |n| n.start as f32 - 1.0);
    if lo <= hi {
        b[i].start = v.round().clamp(lo, hi) as u8;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn starts(b: &[Band]) -> Vec<u8> {
        b.iter().map(|x| x.start).collect()
    }

    #[test]
    fn the_default_reads_back_as_written() {
        let b = parse(DEFAULT);
        assert_eq!(b.len(), 5);
        assert_eq!(format(&b), DEFAULT);
        assert_eq!((b[1].shape.as_str(), b[1].size), ("circle", 40.0));
    }

    #[test]
    fn malformed_values_become_valid() {
        assert_eq!(parse(""), vec![Band::new(0, "circle")]);
        let b = parse("90:Star!:500:0;x:y;30:heart;30:ring;NaN:a");
        assert_eq!(starts(&b), vec![0, 90]);
        assert_eq!(b[0].shape, "heart", "sorted, the duplicate start dropped");
        assert_eq!(
            (b[1].shape.as_str(), b[1].size, b[1].width),
            ("star", 300.0, 10.0)
        );
        let many: Vec<String> = (0..20).map(|i| format!("{}:circle", i * 10)).collect();
        assert_eq!(parse(&many.join(";")).len(), MAX_BANDS);
    }

    #[test]
    fn a_tone_falls_into_its_band() {
        let b = parse(DEFAULT);
        assert_eq!(band_at(&b, 0.0), 0);
        assert_eq!(band_at(&b, 23.9), 0);
        assert_eq!(band_at(&b, 24.0), 1);
        assert_eq!(band_at(&b, 255.0), 4);
        assert_eq!((end(&b, 0), end(&b, 4)), (23, 255));
    }

    #[test]
    fn split_distribute_reverse_remove_and_drag() {
        let mut b = parse("0:none;100:circle;200:square");
        assert!(split(&mut b, 1));
        assert_eq!(starts(&b), vec![0, 100, 150, 200]);
        assert_eq!(b[2].shape, "circle");
        distribute(&mut b);
        assert_eq!(starts(&b), vec![0, 64, 128, 192]);
        reverse(&mut b);
        assert_eq!(starts(&b), vec![0, 64, 128, 192]);
        let shapes: Vec<&str> = b.iter().map(|x| x.shape.as_str()).collect();
        assert_eq!(shapes, ["square", "circle", "circle", "none"]);
        set_start(&mut b, 2, 10.0);
        assert_eq!(b[2].start, 65, "kept after the band before");
        set_start(&mut b, 0, 50.0);
        assert_eq!(b[0].start, 0);
        assert!(remove(&mut b, 0));
        assert_eq!(b[0].start, 0);
        let mut one = parse("0:circle");
        assert!(!remove(&mut one, 0));
        let mut thin = parse("0:a;1:b");
        assert!(!split(&mut thin, 0), "one tone wide");
    }
}
