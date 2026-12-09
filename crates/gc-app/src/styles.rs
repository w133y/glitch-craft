//! Built-in layer styles (Library ⏵ Styles). Distances — for text at ~96 px size.
use gc_core::style::{GlowSource, LayerStyle, StrokePosition};
use gc_core::{BlendMode, Fill};
use gc_palette::Rgb;

pub struct BuiltinStyle {
    /// The translation key `lstyle-<key>` and `lsdesc-<key>`.
    pub key: &'static str,
    pub make: fn() -> LayerStyle,
}

fn solid(r: u8, g: u8, b: u8) -> Fill {
    Fill::Solid {
        color: Rgb(r, g, b),
    }
}

fn neon() -> LayerStyle {
    let mut s = LayerStyle {
        fill_opacity: 0.0,
        ..Default::default()
    };
    s.stroke.enabled = true;
    s.stroke.size = 3.0;
    s.stroke.position = StrokePosition::Center;
    s.stroke.fill = solid(255, 120, 230);
    s.outer_glow.enabled = true;
    s.outer_glow.fill = solid(255, 60, 200);
    s.outer_glow.size = 26.0;
    s.outer_glow.opacity = 0.9;
    s.inner_glow.enabled = true;
    s.inner_glow.fill = solid(255, 210, 250);
    s.inner_glow.size = 6.0;
    s
}

fn gold() -> LayerStyle {
    let mut s = LayerStyle::default();
    s.gradient_overlay.enabled = true;
    s.gradient_overlay.stops = vec![
        (0.0, Rgb(150, 100, 20)),
        (0.5, Rgb(255, 215, 110)),
        (1.0, Rgb(170, 115, 25)),
    ];
    s.bevel.enabled = true;
    s.bevel.size = 8.0;
    s.bevel.depth = 1.6;
    s.bevel.highlight = Rgb(255, 245, 210);
    s.bevel.shadow = Rgb(80, 50, 0);
    s.shadow.enabled = true;
    s.shadow.distance = 5.0;
    s.shadow.size = 8.0;
    s.shadow.opacity = 0.6;
    s
}

fn sticker() -> LayerStyle {
    let mut s = LayerStyle::default();
    s.stroke.enabled = true;
    s.stroke.size = 10.0;
    s.stroke.fill = solid(255, 255, 255);
    s.shadow.enabled = true;
    s.shadow.distance = 6.0;
    s.shadow.size = 10.0;
    s.shadow.opacity = 0.5;
    s
}

fn long_shadow() -> LayerStyle {
    let mut s = LayerStyle::default();
    s.shadow.enabled = true;
    s.shadow.angle = 135.0;
    s.shadow.distance = 28.0;
    s.shadow.spread = 0.4;
    s.shadow.size = 36.0;
    s.shadow.opacity = 0.55;
    s
}

fn chrome() -> LayerStyle {
    let mut s = LayerStyle::default();
    s.gradient_overlay.enabled = true;
    s.gradient_overlay.stops = vec![
        (0.0, Rgb(250, 250, 255)),
        (0.45, Rgb(110, 120, 135)),
        (0.5, Rgb(35, 35, 45)),
        (0.56, Rgb(210, 220, 230)),
        (1.0, Rgb(120, 130, 145)),
    ];
    s.bevel.enabled = true;
    s.bevel.size = 5.0;
    s.bevel.depth = 2.0;
    s.stroke.enabled = true;
    s.stroke.size = 1.0;
    s.stroke.position = StrokePosition::Inside;
    s.stroke.fill = solid(50, 55, 65);
    s
}

fn soft_shadow() -> LayerStyle {
    let mut s = LayerStyle::default();
    s.shadow.enabled = true;
    s.shadow.distance = 10.0;
    s.shadow.size = 26.0;
    s.shadow.opacity = 0.45;
    s
}

fn outline() -> LayerStyle {
    let mut s = LayerStyle {
        fill_opacity: 0.0,
        ..Default::default()
    };
    s.stroke.enabled = true;
    s.stroke.size = 3.0;
    s.stroke.fill = solid(255, 255, 255);
    s
}

fn inner_light() -> LayerStyle {
    let mut s = LayerStyle::default();
    s.inner_glow.enabled = true;
    s.inner_glow.fill = solid(255, 250, 200);
    s.inner_glow.size = 20.0;
    s.inner_glow.source = GlowSource::Center;
    s.inner_glow.opacity = 0.9;
    s.color_overlay.enabled = true;
    s.color_overlay.color = Rgb(255, 140, 40);
    s
}

fn glitch() -> LayerStyle {
    let mut s = LayerStyle::default();
    s.glitch.enabled = true;
    s.glitch.distance = 6.0;
    s.glitch.slices = 8;
    s.shadow.enabled = true;
    s.shadow.distance = 3.0;
    s.shadow.size = 4.0;
    s.shadow.opacity = 0.5;
    s
}

fn stamp() -> LayerStyle {
    let mut s = LayerStyle::default();
    s.color_overlay.enabled = true;
    s.color_overlay.color = Rgb(190, 40, 40);
    s.color_overlay.blend = BlendMode::Normal;
    s.inner_shadow.enabled = true;
    s.inner_shadow.distance = 4.0;
    s.inner_shadow.size = 6.0;
    s.inner_shadow.opacity = 0.9;
    s.bevel.enabled = true;
    s.bevel.up = false;
    s.bevel.size = 3.0;
    s
}

pub const BUILTIN: [BuiltinStyle; 10] = [
    BuiltinStyle {
        key: "neon",
        make: neon,
    },
    BuiltinStyle {
        key: "gold",
        make: gold,
    },
    BuiltinStyle {
        key: "sticker",
        make: sticker,
    },
    BuiltinStyle {
        key: "long-shadow",
        make: long_shadow,
    },
    BuiltinStyle {
        key: "chrome",
        make: chrome,
    },
    BuiltinStyle {
        key: "soft-shadow",
        make: soft_shadow,
    },
    BuiltinStyle {
        key: "outline",
        make: outline,
    },
    BuiltinStyle {
        key: "inner-light",
        make: inner_light,
    },
    BuiltinStyle {
        key: "glitch",
        make: glitch,
    },
    BuiltinStyle {
        key: "stamp",
        make: stamp,
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_styles_are_active_and_sane() {
        for b in &BUILTIN {
            let s = (b.make)();
            assert!(s.is_active(), "{}", b.key);
            let mut c = s.clone();
            c.sanitize();
            assert_eq!(c, s, "{} survives sanitize", b.key);
        }
    }
}
