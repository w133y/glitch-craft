//! Розтровий друк: круглі точки на повернутих сітках для кожного каналу.
//! Режими: CMYK (субтрактивно на білому), Grayscale (лише K), RGB (адитивно на чорному).
use crate::ordered::blue_noise_32;
use crate::{Category, Effect, EffectCtx, EffectMeta, Features, util};
use gc_core::params::{dial, dropdown, slider, toggle};
use gc_core::{Image, ParamMap};
use gc_palette::Rgb;
use std::sync::OnceLock;

/// Таблиця: радіус (у частках клітинки) → покриття клітинки колом з центром у центрі клітинки.
/// Індекс i ↔ r = i/LUT_N · √½. Рахується точною вибіркою 128×128.
const LUT_N: usize = 256;

fn coverage_lut() -> &'static [f32] {
    static LUT: OnceLock<Vec<f32>> = OnceLock::new();
    LUT.get_or_init(|| {
        const S: usize = 128;
        let mut d2: Vec<f32> = (0..S * S)
            .map(|i| {
                let (u, v) = (
                    ((i % S) as f32 + 0.5) / S as f32 - 0.5,
                    ((i / S) as f32 + 0.5) / S as f32 - 0.5,
                );
                u * u + v * v
            })
            .collect();
        d2.sort_by(f32::total_cmp);
        (0..=LUT_N)
            .map(|i| {
                let r = i as f32 / LUT_N as f32 * std::f32::consts::FRAC_1_SQRT_2;
                d2.partition_point(|&d| d < r * r) as f32 / (S * S) as f32
            })
            .collect()
    })
}

/// Радіус точки (частки клітинки), що дає покриття `c` (0..1).
pub fn radius_for_coverage(c: f32) -> f32 {
    let lut = coverage_lut();
    let i = lut.partition_point(|&v| v < c).min(LUT_N);
    i as f32 / LUT_N as f32 * std::f32::consts::FRAC_1_SQRT_2
}

pub struct Halftone;

static HALFTONE_META: EffectMeta = EffectMeta {
    id: "halftone",
    name: "Halftone",
    category: Category::Halftone,
    description: "Print-style halftone: rotated dot screens per ink channel.",
    features: Features {
        palette: false,
        depth: false,
        dpi: true,
        lum: true,
    },
    controls: &[
        dropdown("mode", "Color Mode", &["cmyk", "grayscale", "rgb"], "cmyk"),
        slider("cellSize", "Cell Size", 3.0, 40.0, 1.0, 8.0),
        dial("cyanAngle", "Cyan Angle", 15.0),
        dial("magentaAngle", "Magenta Angle", 75.0),
        dial("yellowAngle", "Yellow Angle", 0.0),
        dial("blackAngle", "Black Angle", 45.0),
        slider("dotGain", "Dot Gain", 0.0, 100.0, 1.0, 0.0),
        slider("blackMix", "Black Mix", 0.0, 100.0, 1.0, 100.0),
        toggle("radiusCompensation", "Radius Compensation", true),
        toggle("phaseOffsets", "Phase Offsets", true),
        toggle("blueNoise", "Blue Noise", false),
    ],
};

#[derive(Clone, Copy)]
enum Ink {
    C,
    M,
    Y,
    K,
    R,
    G,
    B,
}

/// RGB → CMYK з частковою заміною чорного (`black_mix` 0..1).
pub fn to_cmyk(c: [f32; 3], black_mix: f32) -> [f32; 4] {
    let k = (1.0 - c[0].max(c[1]).max(c[2])) * black_mix;
    if k >= 1.0 {
        return [0.0, 0.0, 0.0, 1.0];
    }
    let f = |v: f32| ((1.0 - v - k) / (1.0 - k)).clamp(0.0, 1.0);
    [f(c[0]), f(c[1]), f(c[2]), k]
}

struct Params {
    cell: f32,
    gain: f32,
    black_mix: f32,
    compensate: bool,
    phases: bool,
    blue: bool,
}

impl Params {
    fn value(&self, ink: Ink, c: [f32; 3]) -> f32 {
        match ink {
            Ink::C | Ink::M | Ink::Y | Ink::K => {
                let cmyk = to_cmyk(c, self.black_mix);
                match ink {
                    Ink::C => cmyk[0],
                    Ink::M => cmyk[1],
                    Ink::Y => cmyk[2],
                    _ => cmyk[3],
                }
            }
            Ink::R => c[0],
            Ink::G => c[1],
            Ink::B => c[2],
        }
    }
}

impl Effect for Halftone {
    fn meta(&self) -> &EffectMeta {
        &HALFTONE_META
    }

    fn apply(&self, img: &Image, _ctx: &EffectCtx, p: &ParamMap) -> Image {
        let prm = Params {
            cell: p.num("cellSize") as f32,
            gain: p.num("dotGain") as f32 / 100.0,
            black_mix: p.num("blackMix") as f32 / 100.0,
            compensate: p.flag("radiusCompensation"),
            phases: p.flag("phaseOffsets"),
            blue: p.flag("blueNoise"),
        };
        let a = |k: &str| (p.num(k) as f32).to_radians();
        let screens: Vec<(Ink, f32)> = match p.text("mode") {
            "grayscale" => vec![(Ink::K, a("blackAngle"))],
            "rgb" => vec![
                (Ink::R, a("cyanAngle")),
                (Ink::G, a("magentaAngle")),
                (Ink::B, a("yellowAngle")),
            ],
            _ => vec![
                (Ink::C, a("cyanAngle")),
                (Ink::M, a("magentaAngle")),
                (Ink::Y, a("yellowAngle")),
                (Ink::K, a("blackAngle")),
            ],
        };
        let rgb_mode = p.text("mode") == "rgb";
        let block = (prm.cell.round() as u32).max(1);
        let avg = util::downscale_box(img, block);
        let (bw, bh) = (avg.width() as i64, avg.height() as i64);
        let bn = blue_noise_32();

        util::map_pixels(img, |x, y, _| {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let mut on = [false; 4];
            for (k, &(ink, ang)) in screens.iter().enumerate() {
                let (s, c) = ang.sin_cos();
                let phase = if prm.phases {
                    k as f32 * prm.cell * 0.25
                } else {
                    0.0
                };
                let (u, v) = (px * c + py * s + phase, -px * s + py * c + phase);
                let (i, j) = ((u / prm.cell).floor(), (v / prm.cell).floor());
                let (fu, fv) = (u / prm.cell - i - 0.5, v / prm.cell - j - 0.5);
                let (uc, vc) = ((i + 0.5) * prm.cell - phase, (j + 0.5) * prm.cell - phase);
                let (cx, cy) = (uc * c - vc * s, uc * s + vc * c);
                let bx = ((cx / block as f32).floor() as i64).clamp(0, bw - 1) as u32;
                let by = ((cy / block as f32).floor() as i64).clamp(0, bh - 1) as u32;
                let val = prm.value(ink, util::px_f32(avg.get_pixel(bx, by)));
                let cov = (val + prm.gain * val * (1.0 - val)).clamp(0.0, 1.0);
                let r = if prm.compensate {
                    radius_for_coverage(cov)
                } else {
                    cov * std::f32::consts::FRAC_1_SQRT_2
                };
                let mut d = (fu * fu + fv * fv).sqrt();
                if prm.blue {
                    d += (bn[(y as usize % 32) * 32 + x as usize % 32] - 0.5) * 0.15;
                }
                on[k] = cov > 0.0 && d < r;
            }
            let b = |v: bool| if v { 1.0 } else { 0.0 };
            let out = if rgb_mode {
                [b(on[0]), b(on[1]), b(on[2])]
            } else if screens.len() == 1 {
                let w = 1.0 - b(on[0]);
                [w, w, w]
            } else {
                let kk = 1.0 - b(on[3]);
                [
                    (1.0 - b(on[0])) * kk,
                    (1.0 - b(on[1])) * kk,
                    (1.0 - b(on[2])) * kk,
                ]
            };
            Rgb(
                (out[0] * 255.0) as u8,
                (out[1] * 255.0) as u8,
                (out[2] * 255.0) as u8,
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::EffectSettings;
    use gc_core::params::defaults;
    use image::Rgba;
    use std::collections::HashSet;

    fn run(img: &Image, p: &ParamMap) -> Image {
        crate::run(&Halftone, img, &EffectSettings::default(), p)
    }
    fn flat(c: [u8; 3]) -> Image {
        Image::from_pixel(64, 64, Rgba([c[0], c[1], c[2], 255]))
    }
    fn ink_ratio(img: &Image) -> f32 {
        img.pixels().filter(|p| p[0] < 128).count() as f32 / (64.0 * 64.0)
    }

    #[test]
    fn coverage_inversion_is_accurate() {
        for c in [0.1f32, 0.3, 0.5, 0.785, 0.9, 1.0] {
            let r = radius_for_coverage(c);
            let lut = coverage_lut();
            let i = (r / std::f32::consts::FRAC_1_SQRT_2 * LUT_N as f32).round() as usize;
            assert!((lut[i] - c).abs() < 0.02, "c={c} got {}", lut[i]);
        }
    }

    #[test]
    fn white_stays_white_and_black_goes_black() {
        let p = defaults(Halftone.meta().controls);
        assert!(
            run(&flat([255, 255, 255]), &p)
                .pixels()
                .all(|q| q[0] == 255 && q[1] == 255 && q[2] == 255)
        );
        assert!(
            run(&flat([0, 0, 0]), &p)
                .pixels()
                .all(|q| q[0] <= 10 && q[1] <= 10 && q[2] <= 10)
        );
    }

    #[test]
    fn pure_cyan_uses_only_cyan_ink() {
        let out = run(&flat([0, 255, 255]), &defaults(Halftone.meta().controls));
        let colors: HashSet<[u8; 3]> = out.pixels().map(|q| [q[0], q[1], q[2]]).collect();
        assert!(
            colors.is_subset(&HashSet::from([[255, 255, 255], [0, 255, 255]])),
            "{colors:?}"
        );
    }

    #[test]
    fn grayscale_ink_tracks_tone() {
        let p = defaults(Halftone.meta().controls).with("mode", "grayscale");
        let mut last = -1.0;
        for v in [204u8, 128, 51] {
            let r = ink_ratio(&run(&flat([v, v, v]), &p));
            let expected = 1.0 - v as f32 / 255.0;
            assert!((r - expected).abs() < 0.08, "v={v} ink={r}");
            assert!(r > last);
            last = r;
        }
    }
}
