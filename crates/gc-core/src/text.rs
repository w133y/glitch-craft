//! A text layer: what is written, in which font, how it is filled, laid out and warped.
//! Shaping and raster — in `gc_algos::typeset`.
use gc_palette::Rgb;
use serde::{Deserialize, Serialize};

/// The font by family name; an empty name — the built-in one.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FontRef {
    pub family: String,
    pub bold: bool,
    pub italic: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
    /// Justified (the last line of a paragraph — left).
    Justify,
}

impl TextAlign {
    pub const ALL: [TextAlign; 4] = [
        TextAlign::Left,
        TextAlign::Center,
        TextAlign::Right,
        TextAlign::Justify,
    ];
}

/// The letter fill.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Fill {
    Solid {
        color: Rgb,
    },
    /// Stops (position 0–1, colour); the angle in degrees; radial — from the box centre.
    Gradient {
        stops: Vec<(f32, Rgb)>,
        angle: f32,
        radial: bool,
    },
}

impl Default for Fill {
    fn default() -> Self {
        Fill::Solid {
            color: Rgb(255, 255, 255),
        }
    }
}

impl Fill {
    /// The default gradient for the "Gradient" switch.
    pub fn gradient() -> Self {
        Fill::Gradient {
            stops: vec![(0.0, Rgb(255, 64, 160)), (1.0, Rgb(64, 200, 255))],
            angle: 0.0,
            radial: false,
        }
    }
}

/// Line warp.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Warp {
    #[default]
    None,
    /// Arc: −1…1 (a fraction of a half circle; negative — downwards).
    Arc { bend: f32 },
    /// Around a circle of radius `radius` (document px), the start is an angle in degrees.
    Circle { radius: f32, start: f32 },
    /// Wave: amplitude and length in px, phase in degrees.
    Wave {
        amplitude: f32,
        length: f32,
        phase: f32,
    },
    /// Perspective: −1…1 (positive — the top is narrower).
    Perspective { amount: f32 },
}

impl Warp {
    pub const KINDS: [&'static str; 5] = ["none", "arc", "circle", "wave", "perspective"];

    pub fn kind(&self) -> &'static str {
        match self {
            Warp::None => "none",
            Warp::Arc { .. } => "arc",
            Warp::Circle { .. } => "circle",
            Warp::Wave { .. } => "wave",
            Warp::Perspective { .. } => "perspective",
        }
    }

    /// Default warp parameters by type name.
    pub fn of_kind(kind: &str, size: f32) -> Self {
        match kind {
            "arc" => Warp::Arc { bend: 0.4 },
            "circle" => Warp::Circle {
                radius: size * 3.0,
                start: 0.0,
            },
            "wave" => Warp::Wave {
                amplitude: size * 0.25,
                length: size * 4.0,
                phase: 0.0,
            },
            "perspective" => Warp::Perspective { amount: 0.4 },
            _ => Warp::None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextLayer {
    pub text: String,
    pub font: FontRef,
    /// Font size in document pixels.
    pub size: f32,
    pub fill: Fill,
    pub align: TextAlign,
    /// Extra spacing between letters, a fraction of the font size.
    pub letter_spacing: f32,
    /// Line spacing, a font size multiplier.
    pub line_height: f32,
    /// The box width for word wrap (document px); `None` — no wrap.
    pub box_width: Option<f32>,
    /// The text block centre in document px (rotation is around it).
    pub x: f32,
    pub y: f32,
    /// Rotation around the box centre, degrees.
    pub rotation: f32,
    pub warp: Warp,
}

impl Default for TextLayer {
    fn default() -> Self {
        Self {
            text: String::new(),
            font: FontRef::default(),
            size: 96.0,
            fill: Fill::default(),
            align: TextAlign::Left,
            letter_spacing: 0.0,
            line_height: 1.2,
            box_width: None,
            x: 0.0,
            y: 0.0,
            rotation: 0.0,
            warp: Warp::None,
        }
    }
}

impl TextLayer {
    /// Clamp values to the allowed bounds (from files and MCP).
    pub fn sanitize(&mut self) {
        let fin = |v: f32, d: f32| if v.is_finite() { v } else { d };
        self.text.truncate(
            self.text
                .char_indices()
                .nth(10_000)
                .map_or(self.text.len(), |(i, _)| i),
        );
        self.size = fin(self.size, 96.0).clamp(1.0, 2000.0);
        self.letter_spacing = fin(self.letter_spacing, 0.0).clamp(-0.5, 2.0);
        self.line_height = fin(self.line_height, 1.2).clamp(0.5, 4.0);
        self.box_width = self
            .box_width
            .filter(|w| w.is_finite())
            .map(|w| w.clamp(8.0, 20_000.0));
        self.x = fin(self.x, 0.0).clamp(-100_000.0, 100_000.0);
        self.y = fin(self.y, 0.0).clamp(-100_000.0, 100_000.0);
        self.rotation = fin(self.rotation, 0.0).rem_euclid(360.0);
        if let Fill::Gradient { stops, angle, .. } = &mut self.fill {
            stops.truncate(5);
            for s in stops.iter_mut() {
                s.0 = fin(s.0, 0.0).clamp(0.0, 1.0);
            }
            stops.sort_by(|a, b| a.0.total_cmp(&b.0));
            if stops.is_empty() {
                stops.push((0.0, Rgb(255, 255, 255)));
            }
            *angle = fin(*angle, 0.0).rem_euclid(360.0);
        }
        self.warp = match self.warp {
            Warp::Arc { bend } => Warp::Arc {
                bend: fin(bend, 0.0).clamp(-1.0, 1.0),
            },
            Warp::Circle { radius, start } => Warp::Circle {
                radius: fin(radius, 100.0).clamp(4.0, 50_000.0),
                start: fin(start, 0.0).rem_euclid(360.0),
            },
            Warp::Wave {
                amplitude,
                length,
                phase,
            } => Warp::Wave {
                amplitude: fin(amplitude, 0.0).clamp(-5000.0, 5000.0),
                length: fin(length, 100.0).clamp(4.0, 50_000.0),
                phase: fin(phase, 0.0).rem_euclid(360.0),
            },
            Warp::Perspective { amount } => Warp::Perspective {
                amount: fin(amount, 0.0).clamp(-0.95, 0.95),
            },
            Warp::None => Warp::None,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_sanitize() {
        let mut t = TextLayer {
            text: "Привіт\nсвіт".into(),
            fill: Fill::gradient(),
            warp: Warp::Wave {
                amplitude: 10.0,
                length: 80.0,
                phase: 30.0,
            },
            ..Default::default()
        };
        let json = serde_json::to_string(&t).unwrap();
        let back: TextLayer = serde_json::from_str(&json).unwrap();
        assert_eq!(back, t);
        // An empty object — the default values.
        let d: TextLayer = serde_json::from_str("{}").unwrap();
        assert_eq!(d, TextLayer::default());
        t.size = f32::NAN;
        t.line_height = 99.0;
        t.warp = Warp::Arc { bend: 7.0 };
        t.sanitize();
        assert_eq!(t.size, 96.0);
        assert_eq!(t.line_height, 4.0);
        assert_eq!(t.warp, Warp::Arc { bend: 1.0 });
    }
}
