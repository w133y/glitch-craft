use crate::{Category, Effect, EffectCtx, EffectMeta, Features, util};
use gc_core::params::{slider, toggle};
use gc_core::{ControlDef, Image, ParamMap};
use gc_palette::Palette;
use image::Rgba;

/// (dx, dy, вага). dx дзеркалиться на зворотних рядках serpentine.
pub type Tap = (i32, i32, f32);

pub trait KernelSource: Sync {
    /// Записує ваги для пікселя (x, y) з яскравістю `lum` (0..1) у `out` (порожній на вході).
    fn taps(&self, x: u32, y: u32, lum: f32, out: &mut Vec<Tap>);
}

pub struct Fixed(pub Vec<Tap>);

impl Fixed {
    pub fn from_table(t: &[(i32, i32, u32)], divisor: f32) -> Self {
        Fixed(t.iter().map(|&(dx, dy, w)| (dx, dy, w as f32 / divisor)).collect())
    }
}

impl KernelSource for Fixed {
    fn taps(&self, _x: u32, _y: u32, _lum: f32, out: &mut Vec<Tap>) {
        out.extend_from_slice(&self.0);
    }
}

pub const FS_TAPS: [Tap; 4] = [(1, 0, 7.0 / 16.0), (-1, 1, 3.0 / 16.0), (0, 1, 5.0 / 16.0), (1, 1, 1.0 / 16.0)];

pub fn diffuse(img: &Image, pal: &Palette, serpentine: bool, strength: f32, k: &dyn KernelSource) -> Image {
    let (w, h) = img.dimensions();
    let (wi, hi) = (w as i32, h as i32);
    let mut buf = util::to_f32_buf(img);
    let mut out = Image::new(w, h);
    let mut taps = Vec::with_capacity(16);
    for y in 0..h {
        let rev = serpentine && y % 2 == 1;
        for i in 0..w {
            let x = if rev { w - 1 - i } else { i };
            let idx = (y * w + x) as usize;
            let old = buf[idx].map(|v| v.clamp(-1.0, 2.0));
            let c = pal.nearest(old);
            let new = c.to_f32();
            out.put_pixel(x, y, Rgba([c.0, c.1, c.2, img.get_pixel(x, y)[3]]));
            let err = [(old[0] - new[0]) * strength, (old[1] - new[1]) * strength, (old[2] - new[2]) * strength];
            taps.clear();
            k.taps(x, y, util::luma(old).clamp(0.0, 1.0), &mut taps);
            for &(dx, dy, wt) in &taps {
                let dx = if rev { -dx } else { dx };
                let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                if nx >= 0 && nx < wi && ny < hi {
                    let j = (ny * wi + nx) as usize;
                    for ch in 0..3 {
                        buf[j][ch] += err[ch] * wt;
                    }
                }
            }
        }
    }
    out
}

const SERP_F: ControlDef = toggle("serpentine", "Serpentine Scan", false);
const SERP_T: ControlDef = toggle("serpentine", "Serpentine Scan", true);
const STRENGTH: ControlDef = slider("errorStrength", "Error Strength", 0.0, 200.0, 5.0, 100.0);

/// Класичне ядро з фіксованою таблицею.
pub struct Classic {
    pub meta: EffectMeta,
    pub table: &'static [(i32, i32, u32)],
    pub divisor: f32,
    /// Ключ параметра сили ("" — сила 1.0) і множник.
    pub strength_key: &'static str,
    pub strength_scale: f32,
}

impl Effect for Classic {
    fn meta(&self) -> &EffectMeta {
        &self.meta
    }
    fn apply(&self, img: &Image, ctx: &EffectCtx, p: &ParamMap) -> Image {
        let strength =
            if self.strength_key.is_empty() { 1.0 } else { p.num(self.strength_key) as f32 * self.strength_scale };
        diffuse(img, ctx.palette, p.flag("serpentine"), strength, &Fixed::from_table(self.table, self.divisor))
    }
}

const fn meta(
    id: &'static str,
    name: &'static str,
    description: &'static str,
    controls: &'static [ControlDef],
) -> EffectMeta {
    EffectMeta { id, name, category: Category::ErrorDiffusion, description, features: Features::ALL, controls }
}

pub static FLOYD_STEINBERG: Classic = Classic {
    meta: meta("floyd-steinberg", "Floyd-Steinberg", "Classic 4-neighbour error diffusion (1976).", &[SERP_F]),
    table: &[(1, 0, 7), (-1, 1, 3), (0, 1, 5), (1, 1, 1)],
    divisor: 16.0,
    strength_key: "",
    strength_scale: 1.0,
};
pub static ATKINSON: Classic = Classic {
    meta: meta(
        "atkinson",
        "Atkinson",
        "Diffuses 6/8 of the error; crisp, high-contrast look.",
        &[SERP_F, slider("errorReduction", "Error Reduction", 0.5, 2.0, 0.1, 1.0)],
    ),
    table: &[(1, 0, 1), (2, 0, 1), (-1, 1, 1), (0, 1, 1), (1, 1, 1), (0, 2, 1)],
    divisor: 8.0,
    strength_key: "errorReduction",
    strength_scale: 1.0,
};
pub static ARTIFACT_MODULATION: Classic = Classic {
    meta: meta(
        "artifact-modulation",
        "Artifact Modulation",
        "Uniform-weight diffusion that produces blocky artifact patterns.",
        &[SERP_F, STRENGTH],
    ),
    table: &[(1, 0, 1), (2, 0, 1), (-2, 1, 1), (-1, 1, 1), (0, 1, 1), (1, 1, 1), (2, 1, 1), (0, 2, 1)],
    divisor: 8.0,
    strength_key: "errorStrength",
    strength_scale: 0.01,
};
pub static BURKES: Classic = Classic {
    meta: meta("burkes", "Burkes", "Two-row simplification of Stucki.", &[SERP_T, STRENGTH]),
    table: &[(1, 0, 8), (2, 0, 4), (-2, 1, 2), (-1, 1, 4), (0, 1, 8), (1, 1, 4), (2, 1, 2)],
    divisor: 32.0,
    strength_key: "errorStrength",
    strength_scale: 0.01,
};
pub static JJN: Classic = Classic {
    meta: meta("jarvis-judice-ninke", "Jarvis-Judice-Ninke", "Wide 12-neighbour kernel, smooth gradients.", &[
        SERP_T, STRENGTH,
    ]),
    table: &[
        (1, 0, 7),
        (2, 0, 5),
        (-2, 1, 3),
        (-1, 1, 5),
        (0, 1, 7),
        (1, 1, 5),
        (2, 1, 3),
        (-2, 2, 1),
        (-1, 2, 3),
        (0, 2, 5),
        (1, 2, 3),
        (2, 2, 1),
    ],
    divisor: 48.0,
    strength_key: "errorStrength",
    strength_scale: 0.01,
};
pub static SIERRA: Classic = Classic {
    meta: meta("sierra", "Sierra", "Three-row Sierra kernel.", &[SERP_T, STRENGTH]),
    table: &[(1, 0, 5), (2, 0, 3), (-2, 1, 2), (-1, 1, 4), (0, 1, 5), (1, 1, 4), (2, 1, 2), (-1, 2, 2), (0, 2, 3), (1, 2, 2)],
    divisor: 32.0,
    strength_key: "errorStrength",
    strength_scale: 0.01,
};
pub static SIERRA_LITE: Classic = Classic {
    meta: meta("sierra-lite", "Sierra Lite", "Minimal 3-tap Sierra kernel.", &[SERP_T, STRENGTH]),
    table: &[(1, 0, 2), (-1, 1, 1), (0, 1, 1)],
    divisor: 4.0,
    strength_key: "errorStrength",
    strength_scale: 0.01,
};
pub static TWO_ROW_SIERRA: Classic = Classic {
    meta: meta("two-row-sierra", "Two-Row Sierra", "Two-row Sierra kernel.", &[SERP_T, STRENGTH]),
    table: &[(1, 0, 4), (2, 0, 3), (-2, 1, 1), (-1, 1, 2), (0, 1, 3), (1, 1, 2), (2, 1, 1)],
    divisor: 16.0,
    strength_key: "errorStrength",
    strength_scale: 0.01,
};
pub static STUCKI: Classic = Classic {
    meta: meta("stucki", "Stucki", "12-neighbour kernel, sharper than JJN.", &[SERP_T, STRENGTH]),
    table: &[
        (1, 0, 8),
        (2, 0, 4),
        (-2, 1, 2),
        (-1, 1, 4),
        (0, 1, 8),
        (1, 1, 4),
        (2, 1, 2),
        (-2, 2, 1),
        (-1, 2, 2),
        (0, 2, 4),
        (1, 2, 2),
        (2, 2, 1),
    ],
    divisor: 42.0,
    strength_key: "errorStrength",
    strength_scale: 0.01,
};
pub static STEVENSON_ARCE: Classic = Classic {
    meta: meta("stevenson-arce", "Stevenson-Arce", "Hexagonal-grid kernel mapped to a square grid.", &[
        SERP_T, STRENGTH,
    ]),
    table: &[
        (2, 0, 32),
        (-3, 1, 12),
        (-1, 1, 26),
        (1, 1, 30),
        (3, 1, 16),
        (-2, 2, 12),
        (0, 2, 26),
        (2, 2, 12),
        (-3, 3, 5),
        (-1, 3, 12),
        (1, 3, 12),
        (3, 3, 5),
    ],
    divisor: 200.0,
    strength_key: "errorStrength",
    strength_scale: 0.01,
};

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn gray(v: u8, w: u32, h: u32) -> Image {
        Image::from_pixel(w, h, Rgba([v, v, v, 255]))
    }
    fn bw() -> Palette {
        Palette::from_hex_list("BW", "T", "#000000 #ffffff")
    }
    fn white_ratio(img: &Image) -> f32 {
        img.pixels().filter(|p| p[0] == 255).count() as f32 / (img.width() * img.height()) as f32
    }

    #[test]
    fn floyd_on_mid_gray_is_half_white() {
        let out = diffuse(&gray(128, 64, 64), &bw(), false, 1.0, &Fixed(FS_TAPS.to_vec()));
        let r = white_ratio(&out);
        assert!((0.45..0.56).contains(&r), "ratio {r}");
    }

    #[test]
    fn floyd_preserves_gray_level_proportionally() {
        let out = diffuse(&gray(64, 64, 64), &bw(), true, 1.0, &Fixed(FS_TAPS.to_vec()));
        let r = white_ratio(&out);
        assert!((0.20..0.30).contains(&r), "ratio {r}");
    }

    #[test]
    fn zero_strength_equals_plain_quantization() {
        let out = diffuse(&gray(100, 16, 16), &bw(), false, 0.0, &Fixed(FS_TAPS.to_vec()));
        assert!(out.pixels().all(|p| p[0] == 0));
    }

    #[test]
    fn kernel_tables_are_normalized() {
        for c in [
            &FLOYD_STEINBERG,
            &BURKES,
            &JJN,
            &SIERRA,
            &SIERRA_LITE,
            &TWO_ROW_SIERRA,
            &STUCKI,
            &STEVENSON_ARCE,
            &ARTIFACT_MODULATION,
        ] {
            let k = Fixed::from_table(c.table, c.divisor);
            let sum: f32 = k.0.iter().map(|t| t.2).sum();
            assert!((sum - 1.0).abs() < 1e-5, "{} sums to {sum}", c.meta.id);
            assert!(k.0.iter().all(|t| t.1 > 0 || (t.1 == 0 && t.0 > 0)), "{} has a backward tap", c.meta.id);
        }
        let a = Fixed::from_table(ATKINSON.table, ATKINSON.divisor);
        assert!((a.0.iter().map(|t| t.2).sum::<f32>() - 0.75).abs() < 1e-5);
    }
}
