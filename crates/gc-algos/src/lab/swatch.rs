//! The colours behind a named option of an effect ("Ironbow", "Malachite", "Sepia"…), taken from
//! the effect itself: lists show them next to the names.
use super::{film, generators, grime, matter, print, thin_film};
use gc_palette::{Palette, Rgb};

#[derive(Clone, Debug, PartialEq)]
pub struct Swatch {
    pub colors: Vec<Rgb>,
    /// The colours run into one another (a gradient); otherwise they are separate inks.
    pub smooth: bool,
}

fn rgb(c: [f32; 3]) -> Rgb {
    let [r, g, b] = c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
    Rgb(r, g, b)
}

fn ramp(c: impl IntoIterator<Item = [f32; 3]>) -> Option<Swatch> {
    Some(Swatch {
        colors: c.into_iter().map(rgb).collect(),
        smooth: true,
    })
}

fn inks(c: impl IntoIterator<Item = [f32; 3]>) -> Option<Swatch> {
    Some(Swatch {
        colors: c.into_iter().map(rgb).collect(),
        smooth: false,
    })
}

/// Nine tones from dark to light.
fn tones(f: impl Fn(f32) -> [f32; 3]) -> Option<Swatch> {
    ramp((0..9).map(|i| f(i as f32 / 8.0)))
}

/// What option `option` of the control `control` of `effect` paints with; `None` — it is not
/// about colours, or they come from the picture. `pal` — the effect's palette.
pub fn swatch(effect: &str, control: &str, option: &str, pal: &Palette) -> Option<Swatch> {
    // An option that hands the choice to the effect's palette.
    let own = || Swatch {
        colors: pal.colors.clone(),
        smooth: false,
    };
    match (effect, control) {
        ("thermal", "heat") => ramp(film::heat_ramp(option, pal)),
        ("light-leak", "color") => ramp((0..9).map(|i| film::leak_color(i as f32 / 8.0, option))),
        ("bw-vintage", "toning") => ramp(film::toning(option)),
        ("film-35mm", "shadowTone") => {
            let t = film::shadow_tone(option);
            tones(|v| t.map(|t| v * 0.75 + 0.1 + t * 1.6 * (1.0 - v)))
        }
        ("toner-transfer", "paper") => inks([film::toner_paper(option)]),
        ("phosphor-trail", "tint") => matter::phosphor_tint(option).and_then(dark_to),
        ("gold-sputter", "tint") => tones(|v| matter::sem_tint(option, v)),
        ("aurora-shimmer", "colors") => {
            let (a, b) = matter::aurora(option);
            ramp([a, b])
        }
        ("radioactive-decay", "tint") => dark_to(matter::decay_tint(option)),
        ("liquid-mercury", "metal") => dark_to(matter::metal(option)),
        ("lens-flare", "tint") => match option {
            "rainbow" => tones(thin_film),
            "cool" => ramp([[0.3, 0.6, 1.0], [0.6, 0.8, 1.0]]),
            _ => ramp([[1.0, 0.6, 0.35], [1.0, 0.85, 0.6]]),
        },
        ("plasma-arc", "color") => dark_to(matter::plasma(option)),
        ("cell-division", "stain") => {
            let (a, b, c, d) = matter::stain_colors(option);
            inks([a, b, d, c])
        }
        ("grime", "color") => inks([grime::dirt_color(option)]),
        ("mud-splatter", "color") => inks([grime::mud(option)]),
        ("mold", "color") => inks([grime::mould(option)]),
        ("water-stains", "tint") => inks([grime::water_tint(option)]),
        ("rust", "tone") => ramp(grime::rust_tones(option)),
        ("woodblock", "pigments") => match option {
            "palette" => Some(own()),
            _ => inks(print::PIGMENTS),
        },
        ("riso-print", "inks") => {
            let (a, b) = print::riso_inks(option, pal);
            inks([a, b])
        }
        ("carbon-copy", "ink") => inks([print::carbon_ink(option)]),
        ("liquid-onyx", "stone") => ramp(generators::stones(option, pal)),
        ("procedural-paper", "tone") => inks([generators::paper_tone(option)]),
        (_, "color" | "colors" | "ink") if option == "palette" => Some(own()),
        _ => None,
    }
}

/// From black to a glowing colour.
fn dark_to(c: [f32; 3]) -> Option<Swatch> {
    ramp([[0.04; 3], c])
}

#[cfg(test)]
mod tests {
    use super::*;
    use gc_core::params::Control;

    #[test]
    fn named_colours_of_a_list_differ() {
        let pal = Palette::from_hex_list("P", "T", "#000000 #ff0000 #ffffff");
        let mut lists = 0;
        for e in crate::registry::all() {
            let m = e.meta();
            for c in m.controls {
                let Control::Dropdown { options, .. } = c.control else {
                    continue;
                };
                let all: Vec<Swatch> = options
                    .iter()
                    .filter_map(|o| swatch(m.id, c.id, o, &pal))
                    .collect();
                for (i, a) in all.iter().enumerate() {
                    assert!(!a.colors.is_empty(), "{} {}", m.id, c.id);
                    // An unknown name falls back to the default one: a misspelt match arm
                    // would show the same colours twice.
                    assert!(!all[..i].contains(a), "{} {} {a:?}", m.id, c.id);
                }
                lists += (all.len() > 1) as usize;
            }
        }
        assert!(lists > 20, "{lists}");
    }
}
