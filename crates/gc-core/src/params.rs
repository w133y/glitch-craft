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

/// Значення параметрів ефекту. Після `sanitize` кожен контрол має валідне значення,
/// тому геттери повертають нейтральне значення лише для відсутніх ключів.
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
    /// Кут у градусах, 0..360, загортається.
    Dial {
        default: f64,
    },
    /// Довільний текст (набір символів, фраза), не довший за `max_len` символів.
    Text {
        default: &'static str,
        max_len: usize,
        /// Багаторядкове поле (вірш, абзац).
        multiline: bool,
    },
    /// Шлях до файлу (порожньо — нічого / вбудоване).
    File {
        kind: FileKind,
    },
}

/// Що вибирає контрол `File`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    /// Шрифт TTF / OTF.
    Font,
    /// Картинка PNG / JPG / WebP.
    Image,
}

#[derive(Clone, Copy, Debug)]
pub struct ControlDef {
    pub id: &'static str,
    pub label: &'static str,
    pub control: Control,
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
        control: Control::Dropdown { options, default },
    }
}
pub const fn dial(id: &'static str, label: &'static str, default: f64) -> ControlDef {
    ControlDef {
        id,
        label,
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
        control: Control::Text {
            default,
            max_len,
            multiline,
        },
    }
}
pub const fn file(id: &'static str, label: &'static str, kind: FileKind) -> ControlDef {
    ControlDef {
        id,
        label,
        control: Control::File { kind },
    }
}

impl ControlDef {
    pub fn default_value(&self) -> ParamValue {
        match self.control {
            Control::Slider { default, .. } | Control::Dial { default } => ParamValue::Num(default),
            Control::Toggle { default } => ParamValue::Bool(default),
            Control::Dropdown { default, .. } | Control::Text { default, .. } => {
                ParamValue::Text(default.to_string())
            }
            Control::File { .. } => ParamValue::Text(String::new()),
        }
    }

    pub fn sanitize(&self, v: Option<&ParamValue>) -> ParamValue {
        match (self.control, v) {
            (Control::Slider { min, max, step, .. }, Some(ParamValue::Num(x))) if x.is_finite() => {
                let snapped = if step > 0.0 {
                    min + ((x - min) / step).round() * step
                } else {
                    *x
                };
                ParamValue::Num(((snapped * 1e9).round() / 1e9).clamp(min, max))
            }
            (Control::Dial { .. }, Some(ParamValue::Num(x))) if x.is_finite() => {
                ParamValue::Num(x.rem_euclid(360.0))
            }
            (Control::Toggle { .. }, Some(ParamValue::Bool(b))) => ParamValue::Bool(*b),
            (Control::Dropdown { options, .. }, Some(ParamValue::Text(t)))
                if options.contains(&t.as_str()) =>
            {
                ParamValue::Text(t.clone())
            }
            (Control::Text { max_len, .. }, Some(ParamValue::Text(t))) => {
                ParamValue::Text(t.chars().take(max_len).collect())
            }
            (Control::File { .. }, Some(ParamValue::Text(t))) => ParamValue::Text(t.clone()),
            _ => self.default_value(),
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;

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
    fn text_is_truncated_and_paths_kept() {
        let raw = ParamMap::new()
            .with("chars", "abcdefgh")
            .with("font", "C:/fonts/x.ttf");
        let p = sanitize(DEFS, &raw);
        assert_eq!(p.text("chars"), "abcd");
        assert_eq!(p.text("font"), "C:/fonts/x.ttf");
        // Не текст — значення за замовчуванням.
        let p = sanitize(DEFS, &ParamMap::new().with("chars", 3.0));
        assert_eq!(p.text("chars"), " .#");
    }

    #[test]
    fn sanitize_clamps_snaps_and_drops_unknown() {
        let raw = ParamMap::new()
            .with("strength", 9.0)
            .with("serpentine", false)
            .with("size", "8x8")
            .with("angle", -90.0)
            .with("bogus", 1.0);
        let p = sanitize(DEFS, &raw);
        assert_eq!(p.num("strength"), 2.0);
        assert!(!p.flag("serpentine"));
        assert_eq!(p.text("size"), "4x4");
        assert_eq!(p.num("angle"), 270.0);
        assert!(!p.0.contains_key("bogus"));
    }

    #[test]
    fn sanitize_snaps_to_step() {
        let p = sanitize(DEFS, &ParamMap::new().with("strength", 1.234));
        assert_eq!(p.num("strength"), 1.2);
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
