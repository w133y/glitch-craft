//! The one-dimensional error diffusion engine: the error is carried only along a row
//! (horizontal) or a column (vertical). The base of most glitch effects.
use crate::util;
use gc_core::Image;
use gc_palette::Palette;
use image::Rgba;

#[derive(Clone, Copy, Debug)]
pub struct LineOpts {
    /// true — the lines are columns, the error goes down.
    pub vertical: bool,
    /// Contrast multiplier `(c − 0.5)·k + 0.5` before dithering.
    pub contrast: f32,
    pub serpentine: bool,
    /// The share of the error that flows into the same position of the next line (0..1).
    pub bleed: f32,
    /// Exponential smoothing of the error (0 — no smoothing).
    pub ema: f32,
    /// Random noise in the choice of a colour (0 — none, 1 — the whole tone range).
    pub noise: f32,
    pub seed: u64,
}

impl Default for LineOpts {
    fn default() -> Self {
        Self {
            vertical: false,
            contrast: 1.0,
            serpentine: false,
            bleed: 0.0,
            ema: 0.0,
            noise: 0.0,
            seed: 0,
        }
    }
}

/// Contrast multiplier from the lineScale parameter.
pub fn contrast_k(line_scale: f64) -> f32 {
    1.0 + (line_scale as f32 - 1.0) * 0.08
}

/// `carry(along, across, lum)` — multiplier of the carried error for a pixel;
/// `bias(x, y)` — an offset added only when picking the colour (does not change the error).
pub fn line_diffuse(
    img: &Image,
    pal: &Palette,
    o: &LineOpts,
    carry: impl Fn(u32, u32, f32) -> f32,
    bias: impl Fn(u32, u32) -> f32,
) -> Image {
    let (w, h) = img.dimensions();
    let (len, lines) = if o.vertical { (h, w) } else { (w, h) };
    let buf: Vec<[f32; 3]> = img
        .pixels()
        .map(|p| util::px_f32(p).map(|v| (v - 0.5) * o.contrast + 0.5))
        .collect();
    let mut out = Image::new(w, h);
    let mut bleed_in = vec![[0f32; 3]; len as usize];
    let mut bleed_out = vec![[0f32; 3]; len as usize];
    let lk = pal.lookup();
    // Past these the kept error would grow without end.
    let (ema, bleed) = (o.ema.clamp(-0.98, 0.98), o.bleed.clamp(-1.0, 1.0));
    for a in 0..lines {
        let rev = o.serpentine && a % 2 == 1;
        let mut err = [0f32; 3];
        for i in 0..len {
            let pos = if rev { len - 1 - i } else { i };
            let (x, y) = if o.vertical { (a, pos) } else { (pos, a) };
            let src = buf[(y * w + x) as usize];
            let k = carry(pos, a, util::luma(src).clamp(0.0, 1.0));
            let b = bleed_in[pos as usize];
            let c: [f32; 3] =
                std::array::from_fn(|ch| (src[ch] + err[ch] * k + b[ch]).clamp(-1.0, 2.0));
            let mut t = bias(x, y);
            if o.noise != 0.0 {
                t += (util::hash2(x, y, o.seed ^ 0x11E5) - 0.5) * o.noise;
            }
            let qi = lk.index([c[0] + t, c[1] + t, c[2] + t]);
            let (q, qf) = (lk.color(qi), lk.color_f32(qi));
            out.put_pixel(x, y, Rgba([q.0, q.1, q.2, img.get_pixel(x, y)[3]]));
            for ch in 0..3 {
                let e = c[ch] - qf[ch];
                bleed_out[pos as usize][ch] = e * bleed;
                err[ch] = (ema * err[ch] + (1.0 - ema) * e) * (1.0 - bleed);
            }
        }
        std::mem::swap(&mut bleed_in, &mut bleed_out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bw() -> Palette {
        Palette::from_hex_list("BW", "T", "#000000 #ffffff")
    }
    fn white_ratio(img: &Image) -> f32 {
        img.pixels().filter(|p| p[0] == 255).count() as f32 / (img.width() * img.height()) as f32
    }

    #[test]
    fn horizontal_reproduces_mid_gray() {
        let img = Image::from_pixel(64, 32, Rgba([128, 128, 128, 255]));
        let out = line_diffuse(&img, &bw(), &LineOpts::default(), |_, _, _| 1.0, |_, _| 0.0);
        let r = white_ratio(&out);
        assert!((0.45..0.56).contains(&r), "{r}");
    }

    #[test]
    fn vertical_is_transposed_horizontal() {
        let img = Image::from_fn(20, 30, |x, y| {
            Rgba([(x * 12) as u8, (y * 8) as u8, 90, 255])
        });
        let t = Image::from_fn(30, 20, |x, y| *img.get_pixel(y, x));
        let v = line_diffuse(
            &img,
            &bw(),
            &LineOpts {
                vertical: true,
                ..Default::default()
            },
            |_, _, _| 1.0,
            |_, _| 0.0,
        );
        let hz = line_diffuse(&t, &bw(), &LineOpts::default(), |_, _, _| 1.0, |_, _| 0.0);
        for (x, y, p) in v.enumerate_pixels() {
            assert_eq!(p, hz.get_pixel(y, x));
        }
    }

    #[test]
    fn zero_carry_is_plain_quantization() {
        let img = Image::from_pixel(16, 16, Rgba([100, 100, 100, 255]));
        let out = line_diffuse(&img, &bw(), &LineOpts::default(), |_, _, _| 0.0, |_, _| 0.0);
        assert!(out.pixels().all(|p| p[0] == 0));
    }
}
