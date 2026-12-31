use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ParamValue {
    Bool(bool),
    Num(f64),
    Text(String),
}

impl From<bool> for ParamValue {
    fn from(v: bool) -> Self {
        Self::Bool(v)
    }
}
impl From<f64> for ParamValue {
    fn from(v: f64) -> Self {
        Self::Num(v)
    }
}
impl From<&str> for ParamValue {
    fn from(v: &str) -> Self {
        Self::Text(v.to_string())
    }
}

/// Effect parameter values. After `sanitize` each control has a valid value,
/// so the getters return a neutral value only for missing keys.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ParamMap(pub BTreeMap<String, ParamValue>);

impl ParamMap {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn set(&mut self, k: &str, v: impl Into<ParamValue>) -> &mut Self {
        self.0.insert(k.to_string(), v.into());
        self
    }
    pub fn with(mut self, k: &str, v: impl Into<ParamValue>) -> Self {
        self.set(k, v);
        self
    }
    pub fn num(&self, k: &str) -> f64 {
        match self.0.get(k) {
            Some(ParamValue::Num(v)) => *v,
            _ => 0.0,
        }
    }
    pub fn flag(&self, k: &str) -> bool {
        matches!(self.0.get(k), Some(ParamValue::Bool(true)))
    }
    pub fn text(&self, k: &str) -> &str {
        match self.0.get(k) {
            Some(ParamValue::Text(s)) => s,
            _ => "",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Control {
    Slider {
        min: f64,
        max: f64,
        step: f64,
        default: f64,
    },
    Toggle {
        default: bool,
    },
    Dropdown {
        options: &'static [&'static str],
        default: &'static str,
    },
    /// An angle in degrees; the slider shows one turn, 0..360.
    Dial {
        default: f64,
    },
    /// Arbitrary text (a character set, a phrase), no longer than `max_len` characters.
    Text {
        default: &'static str,
        max_len: usize,
        /// A multi-line field (a verse, a paragraph).
        multiline: bool,
    },
    /// A file path (empty — nothing / built-in).
    File {
        kind: FileKind,
    },
    /// Tone bands (see `crate::bands`): text `start:shape:size:width;…`.
    Bands {
        default: &'static str,
    },
}

/// What a `File` control picks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    /// A TTF / OTF font.
    Font,
    /// A PNG / JPG / WebP picture.
    Image,
}

/// How a slider's value relates to image resolution: what happens to it when the
/// image is re-rendered k times larger (high-quality export).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    /// Not tied to resolution (a strength, an angle, a count of things on the whole picture).
    Plain,
    /// A length in pixels: multiplied by k.
    Px,
    /// Per pixel (a frequency, a density of lines): divided by k.
    PerPx,
}

#[derive(Clone, Copy, Debug)]
pub struct ControlDef {
    pub id: &'static str,
    pub label: &'static str,
    pub control: Control,
    pub unit: Unit,
    /// How far a typed number may go, where the usual reach would not do (see
    /// [`ControlDef::limits`]).
    pub reach: Option<(f64, f64)>,
    /// A fine setting around a default that suits most pictures: random looks stay near it.
    pub tuning: bool,
}

impl ControlDef {
    /// Marks the slider as a length in pixels.
    pub const fn px(mut self) -> Self {
        self.unit = Unit::Px;
        self
    }
    /// Marks a fine setting: random looks keep it at or near its default.
    pub const fn tuning(mut self) -> Self {
        self.tuning = true;
        self
    }
    /// Marks the slider as a per-pixel quantity (a frequency).
    pub const fn per_px(mut self) -> Self {
        self.unit = Unit::PerPx;
        self
    }
    /// Numbers past the slider are taken from `lo` to `hi` only: further ones mean nothing
    /// to the effect or would take minutes or all the memory.
    pub const fn within(mut self, lo: f64, hi: f64) -> Self {
        self.reach = Some((lo, hi));
        self
    }
}

pub const fn slider(
    id: &'static str,
    label: &'static str,
    min: f64,
    max: f64,
    step: f64,
    default: f64,
) -> ControlDef {
    ControlDef {
        id,
        label,
        unit: Unit::Plain,
        reach: None,
        tuning: false,
        control: Control::Slider {
            min,
            max,
            step,
            default,
        },
    }
}
pub const fn toggle(id: &'static str, label: &'static str, default: bool) -> ControlDef {
    ControlDef {
        id,
        label,
        unit: Unit::Plain,
        reach: None,
        tuning: false,
        control: Control::Toggle { default },
    }
}
pub const fn dropdown(
    id: &'static str,
    label: &'static str,
    options: &'static [&'static str],
    default: &'static str,
) -> ControlDef {
    ControlDef {
        id,
        label,
        unit: Unit::Plain,
        reach: None,
        tuning: false,
        control: Control::Dropdown { options, default },
    }
}
pub const fn dial(id: &'static str, label: &'static str, default: f64) -> ControlDef {
    ControlDef {
        id,
        label,
        unit: Unit::Plain,
        reach: None,
        tuning: false,
        control: Control::Dial { default },
    }
}
pub const fn text(
    id: &'static str,
    label: &'static str,
    default: &'static str,
    max_len: usize,
    multiline: bool,
) -> ControlDef {
    ControlDef {
        id,
        label,
        unit: Unit::Plain,
        reach: None,
        tuning: false,
        control: Control::Text {
            default,
            max_len,
            multiline,
        },
    }
}
pub const fn bands(id: &'static str, label: &'static str, default: &'static str) -> ControlDef {
    ControlDef {
        id,
        label,
        unit: Unit::Plain,
        reach: None,
        tuning: false,
        control: Control::Bands { default },
    }
}
pub const fn file(id: &'static str, label: &'static str, kind: FileKind) -> ControlDef {
    ControlDef {
        id,
        label,
        unit: Unit::Plain,
        reach: None,
        tuning: false,
        control: Control::File { kind },
    }
}

impl ControlDef {
    /// The range a typed or scrubbed number may take, far wider than the slider, which only
    /// covers the usual values (as in motion graphics apps): a hundred times its end either
    /// way, below zero too; angles go a hundred turns. Pixel sizes, whose cost grows with
    /// their square, go ten times past the end, and not below a pixel where the slider
    /// starts above zero. Controls that need tighter ends set them with
    /// [`ControlDef::within`].
    pub fn limits(&self) -> Option<(f64, f64)> {
        match self.control {
            Control::Slider { min, max, .. } => Some(self.reach.unwrap_or_else(|| {
                let end = min.abs().max(max.abs()).max(1.0);
                if self.unit == Unit::Px {
                    let lo = if min > 0.0 { min.min(1.0) } else { -end * 10.0 };
                    (lo, end * 10.0)
                } else {
                    (-end * 100.0, end * 100.0)
                }
            })),
            Control::Dial { .. } => Some((-36000.0, 36000.0)),
            _ => None,
        }
    }

    pub fn default_value(&self) -> ParamValue {
        match self.control {
            Control::Slider { default, .. } | Control::Dial { default } => ParamValue::Num(default),
            Control::Toggle { default } => ParamValue::Bool(default),
            Control::Dropdown { default, .. }
            | Control::Text { default, .. }
            | Control::Bands { default } => ParamValue::Text(default.to_string()),
            Control::File { .. } => ParamValue::Text(String::new()),
        }
    }

    pub fn sanitize(&self, v: Option<&ParamValue>) -> ParamValue {
        match (self.control, v) {
            // Any number within the limits is kept as typed: the step is only how the
            // slider moves.
            (Control::Slider { .. } | Control::Dial { .. }, Some(ParamValue::Num(x)))
                if x.is_finite() =>
            {
                let (lo, hi) = self.limits().expect("a number");
                ParamValue::Num(((x * 1e9).round() / 1e9).clamp(lo, hi))
            }
            (Control::Toggle { .. }, Some(ParamValue::Bool(b))) => ParamValue::Bool(*b),
            (Control::Dropdown { options, .. }, Some(ParamValue::Text(t)))
                if options.contains(&t.as_str()) || own_shape(options, t) =>
            {
                ParamValue::Text(t.clone())
            }
            (Control::Text { max_len, .. }, Some(ParamValue::Text(t))) => {
                ParamValue::Text(t.chars().take(max_len).collect())
            }
            (Control::File { .. }, Some(ParamValue::Text(t))) => ParamValue::Text(t.clone()),
            (Control::Bands { .. }, Some(ParamValue::Text(t))) => {
                ParamValue::Text(crate::bands::sanitize(t))
            }
            _ => self.default_value(),
        }
    }
}

/// A shape list (it offers the circle) also takes the user's own SVG shapes, `svg:<name>`:
/// they live in a folder the list cannot know about.
fn own_shape(options: &[&str], v: &str) -> bool {
    options.contains(&"circle")
        && v.strip_prefix("svg:").is_some_and(|s| {
            !s.is_empty() && s.len() <= 64 && !s.starts_with('.') && !s.contains(['/', '\\', ':'])
        })
}

pub fn defaults(defs: &[ControlDef]) -> ParamMap {
    ParamMap(
        defs.iter()
            .map(|d| (d.id.to_string(), d.default_value()))
            .collect(),
    )
}

pub fn sanitize(defs: &[ControlDef], p: &ParamMap) -> ParamMap {
    ParamMap(
        defs.iter()
            .map(|d| (d.id.to_string(), d.sanitize(p.0.get(d.id))))
            .collect(),
    )
}

/// Adapts already sanitized values to an image `k` times larger: pixel lengths grow,
/// per-pixel quantities shrink. The result may leave the slider range on purpose.
pub fn rescale(defs: &[ControlDef], p: &mut ParamMap, k: f64) {
    if k == 1.0 {
        return;
    }
    for d in defs {
        let f = match d.unit {
            Unit::Plain => continue,
            Unit::Px => k,
            Unit::PerPx => 1.0 / k,
        };
        if let Some(ParamValue::Num(v)) = p.0.get_mut(d.id) {
            *v *= f;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shape_lists_keep_own_svg_shapes() {
        let defs = [
            dropdown("shape", "Shape", &["circle", "heart"], "circle"),
            dropdown("mode", "Mode", &["a", "b"], "a"),
        ];
        let p = |shape: &str, mode: &str| {
            sanitize(
                &defs,
                &ParamMap::default().with("shape", shape).with("mode", mode),
            )
        };
        let s = p("svg:my star", "svg:x");
        assert_eq!(s.text("shape"), "svg:my star");
        assert_eq!(s.text("mode"), "a", "only shape lists take them");
        for bad in ["svg:", "svg:../x", "svg:a/b", "svg:.hidden", "png:x"] {
            assert_eq!(p(bad, "a").text("shape"), "circle", "{bad}");
        }
    }

    #[test]
    fn typed_values_go_far_past_the_slider_and_below_zero() {
        let num = |c: &ControlDef, x: f64| match c.sanitize(Some(&ParamValue::Num(x))) {
            ParamValue::Num(v) => v,
            v => panic!("{v:?}"),
        };
        let mix = slider("mix", "Mix", 0.0, 100.0, 1.0, 50.0);
        assert_eq!(mix.limits(), Some((-10000.0, 10000.0)));
        for x in [-50.0, 300.0, 12.75, -0.5] {
            assert_eq!(num(&mix, x), x, "kept as typed");
        }
        assert_eq!(num(&mix, -1e6), -10000.0);
        let speed = slider("speed", "Speed", -5.0, 6.0, 1.0, 1.0);
        assert_eq!(speed.limits(), Some((-600.0, 600.0)));
        let turn = dial("angle", "Angle", 45.0);
        assert_eq!(num(&turn, -90.0), -90.0);
        assert_eq!(num(&turn, 720.0), 720.0);
        // Sizes in pixels: not below a pixel; a gap may be negative (an overlap).
        let size = slider("cellSize", "Cell Size", 3.0, 40.0, 1.0, 8.0).px();
        assert_eq!(size.limits(), Some((1.0, 400.0)));
        let gap = slider("gap", "Gap", 0.0, 10.0, 0.25, 1.0).px();
        assert_eq!(gap.limits(), Some((-100.0, 100.0)));
        // Its own ends win.
        let time = slider("time", "Time", 0.0, 100.0, 1.0, 60.0).within(0.0, 300.0);
        assert_eq!((num(&time, -5.0), num(&time, 900.0)), (0.0, 300.0));
        assert_eq!(toggle("t", "T", true).limits(), None);
    }

    const DEFS: &[ControlDef] = &[
        slider("strength", "Strength", 0.5, 2.0, 0.1, 1.0),
        toggle("serpentine", "Serpentine", true),
        dropdown("size", "Size", &["2x2", "4x4"], "4x4"),
        dial("angle", "Angle", 45.0),
        text("chars", "Chars", " .#", 4, false),
        file("font", "Font", FileKind::Font),
    ];

    #[test]
    fn defaults_fill_every_control() {
        let p = defaults(DEFS);
        assert_eq!(p.num("strength"), 1.0);
        assert!(p.flag("serpentine"));
        assert_eq!(p.text("size"), "4x4");
        assert_eq!(p.num("angle"), 45.0);
        assert_eq!(p.text("chars"), " .#");
        assert_eq!(p.text("font"), "");
    }

    #[test]
    fn rescale_grows_lengths_and_shrinks_frequencies() {
        const UNITS: &[ControlDef] = &[
            slider("cell", "Cell", 1.0, 10.0, 1.0, 4.0).px(),
            slider("freq", "Freq", 0.0, 1.0, 0.01, 0.5).per_px(),
            slider("mix", "Mix", 0.0, 1.0, 0.01, 0.5),
        ];
        let mut p = defaults(UNITS);
        rescale(UNITS, &mut p, 4.0);
        assert_eq!(p.num("cell"), 16.0);
        assert_eq!(p.num("freq"), 0.125);
        assert_eq!(p.num("mix"), 0.5);
    }

    #[test]
    fn text_is_truncated_and_paths_kept() {
        let raw = ParamMap::new()
            .with("chars", "abcdefgh")
            .with("font", "C:/fonts/x.ttf");
        let p = sanitize(DEFS, &raw);
        assert_eq!(p.text("chars"), "abcd");
        assert_eq!(p.text("font"), "C:/fonts/x.ttf");
        // Not text — the default value.
        let p = sanitize(DEFS, &ParamMap::new().with("chars", 3.0));
        assert_eq!(p.text("chars"), " .#");
    }

    #[test]
    fn sanitize_clamps_and_drops_unknown() {
        let raw = ParamMap::new()
            .with("strength", 9e9)
            .with("serpentine", false)
            .with("size", "8x8")
            .with("angle", -90.0)
            .with("bogus", 1.0);
        let p = sanitize(DEFS, &raw);
        assert_eq!(p.num("strength"), 200.0);
        assert!(!p.flag("serpentine"));
        assert_eq!(p.text("size"), "4x4");
        assert_eq!(p.num("angle"), -90.0);
        assert!(!p.0.contains_key("bogus"));
    }

    #[test]
    fn sanitize_keeps_numbers_between_steps() {
        let p = sanitize(DEFS, &ParamMap::new().with("strength", 1.234));
        assert_eq!(p.num("strength"), 1.234);
    }

    #[test]
    fn wrong_type_falls_back_to_default() {
        let p = sanitize(
            DEFS,
            &ParamMap::new()
                .with("strength", "abc")
                .with("serpentine", 3.0),
        );
        assert_eq!(p.num("strength"), 1.0);
        assert!(p.flag("serpentine"));
    }

    #[test]
    fn json_round_trip() {
        let p = defaults(DEFS);
        let s = serde_json::to_string(&p).unwrap();
        assert_eq!(
            s,
            r#"{"angle":45.0,"chars":" .#","font":"","serpentine":true,"size":"4x4","strength":1.0}"#
        );
        let back: ParamMap = serde_json::from_str(&s).unwrap();
        assert_eq!(back, p);
    }
}
