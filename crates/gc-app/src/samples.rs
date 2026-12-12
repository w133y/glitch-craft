//! Sample images for "Try on a sample": our own, procedural — with smooth
//! gradients and details where dithering and glitch show well.
use gc_core::Image;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sample {
    Spheres,
    Sunset,
    Ribbons,
}

impl Sample {
    pub const ALL: [Sample; 3] = [Sample::Spheres, Sample::Sunset, Sample::Ribbons];

    /// The name translation key.
    pub fn key(self) -> &'static str {
        match self {
            Sample::Spheres => "sample-spheres",
            Sample::Sunset => "sample-sunset",
            Sample::Ribbons => "sample-ribbons",
        }
    }

    /// An image of any size (coordinates are normalised — the thumbnail looks the same).
    pub fn image(self, w: u32, h: u32) -> Image {
        let f = match self {
            Sample::Spheres => spheres,
            Sample::Sunset => sunset,
            Sample::Ribbons => ribbons,
        };
        let aspect = w as f32 / h as f32;
        Image::from_fn(w, h, |x, y| {
            // u ∈ [0, aspect], v ∈ [0, 1]: circles stay circles.
            let u = (x as f32 + 0.5) / h as f32;
            let v = (y as f32 + 0.5) / h as f32;
            let [r, g, b] = f(u, v, aspect);
            let c = |c: f32| (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            image::Rgba([c(r), c(g), c(b), 255])
        })
    }
}

type Rgb = [f32; 3];

fn hex(c: u32) -> Rgb {
    [
        ((c >> 16) & 255) as f32 / 255.0,
        ((c >> 8) & 255) as f32 / 255.0,
        (c & 255) as f32 / 255.0,
    ]
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn scale(a: Rgb, k: f32) -> Rgb {
    [a[0] * k, a[1] * k, a[2] * k]
}

fn smooth(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Three lit spheres on a checkered floor in perspective.
fn spheres(u: f32, v: f32, aspect: f32) -> Rgb {
    const HORIZON: f32 = 0.58;
    let balls = [
        (aspect * 0.28, 0.60, 0.20, hex(0xE4572E)),
        (aspect * 0.55, 0.70, 0.24, hex(0x29A0B1)),
        (aspect * 0.80, 0.55, 0.14, hex(0xF3C14B)),
    ];
    let light = {
        let l = [-0.55f32, -0.65, 0.55];
        let n = (l[0] * l[0] + l[1] * l[1] + l[2] * l[2]).sqrt();
        [l[0] / n, l[1] / n, l[2] / n]
    };
    // Nearer (lower) spheres are on top.
    let mut hit: Option<Rgb> = None;
    let mut best = f32::MIN;
    for &(cx, cy, r, col) in &balls {
        let (dx, dy) = ((u - cx) / r, (v - cy) / r);
        let d2 = dx * dx + dy * dy;
        if d2 < 1.0 && cy > best {
            best = cy;
            let n = [dx, dy, (1.0 - d2).sqrt()];
            let diff = (n[0] * light[0] + n[1] * light[1] + n[2] * light[2]).max(0.0);
            // The reflected ray for the highlight.
            let rz = 2.0 * diff * n[2] - light[2];
            let spec = rz.max(0.0).powf(40.0);
            let rim = (1.0 - n[2]).powi(3) * 0.35;
            let base = scale(col, 0.12 + 0.88 * diff);
            hit = Some(mix(mix(base, hex(0x7FA7D9), rim), [1.0; 3], spec));
        }
    }
    if let Some(c) = hit {
        return c;
    }
    if v < HORIZON {
        let t = v / HORIZON;
        return mix(hex(0x14213D), hex(0x9DB4C0), t.powf(1.4));
    }
    // Floor: a perspective checkerboard fading towards the horizon.
    let depth = 0.25 / (v - HORIZON).max(1e-3);
    let fx = (u - aspect * 0.5) * depth;
    let check = ((fx * 2.0).floor() + (depth * 2.0).floor()) as i32 & 1 == 0;
    let tile = if check { hex(0xE9E4D8) } else { hex(0x3B3F4A) };
    let mut c = mix(tile, hex(0x9DB4C0), smooth(2.0, 10.0, depth));
    // Soft shadows under the spheres.
    for &(cx, cy, r, _) in &balls {
        let sy = cy + r * 0.95;
        let (dx, dy) = ((u - cx - r * 0.35) / (r * 1.1), (v - sy) / (r * 0.28));
        let k = smooth(1.0, 0.2, (dx * dx + dy * dy).sqrt());
        c = scale(c, 1.0 - 0.6 * k);
    }
    c
}

/// Sunset: the sky, a sun with a halo, three layers of mountains and water with reflections.
fn sunset(u: f32, v: f32, aspect: f32) -> Rgb {
    const WATER: f32 = 0.74;
    let sun = (aspect * 0.62, 0.50, 0.10);
    let sky_at = |v: f32| {
        if v < 0.45 {
            mix(hex(0x1B1340), hex(0xB33F6B), v / 0.45)
        } else {
            mix(hex(0xB33F6B), hex(0xFFB867), (v - 0.45) / (WATER - 0.45))
        }
    };
    let sky = |u: f32, v: f32| {
        let (dx, dy) = (u - sun.0, v - sun.1);
        let d = (dx * dx + dy * dy).sqrt();
        let glow = (sun.2 * 2.2 / d.max(1e-3)).min(4.0).powi(2) * 0.06;
        let mut c = mix(sky_at(v), hex(0xFFE7B0), glow);
        if d < sun.2 {
            // Stripes on the sun — a classic retro motif.
            let band = v > sun.1 && ((v - sun.1) * 70.0).fract() < (v - sun.1) * 9.0;
            c = if band {
                sky_at(v)
            } else {
                mix(
                    hex(0xFFF3C4),
                    hex(0xFF8A5B),
                    (v - sun.1 + sun.2) / (2.0 * sun.2),
                )
            };
        }
        c
    };
    let ridge = |u: f32, base: f32, amp: f32, f: f32, seed: f32| {
        base - amp
            * (0.55 * (u * f + seed).sin()
                + 0.30 * (u * f * 2.3 + seed * 1.7).sin()
                + 0.15 * (u * f * 5.1 + seed * 0.3).sin())
            .abs()
    };
    let layers = [
        (ridge(u, 0.66, 0.16, 3.1, 0.4), hex(0x5B2A5C)),
        (ridge(u, 0.70, 0.12, 4.7, 2.1), hex(0x3A1C45)),
        (ridge(u, 0.745, 0.10, 7.3, 4.2), hex(0x1E0F2B)),
    ];
    // Above the water: nearer mountain layers on top; far ones dissolve into the haze.
    let scene = |u: f32, v: f32| {
        for (i, &(top, col)) in layers.iter().enumerate().rev() {
            if v > top {
                let haze = 0.35 - i as f32 * 0.15;
                return mix(col, sky_at(top), haze * (1.0 - (v - top) * 4.0).max(0.0));
            }
        }
        sky(u, v)
    };
    if v < WATER {
        return scene(u, v);
    }
    // Water: a mirrored scene with waves, a path from the sun, darker towards the viewer.
    let d = v - WATER;
    let wave = (d * 260.0 / (d * 8.0 + 0.2)).sin() * 0.010 + (u * 40.0 + d * 90.0).sin() * 0.003;
    let mut c = scale(scene(u + wave, (WATER - d * 1.6 + wave).max(0.0)), 0.8);
    let streak = (1.0 - (u - sun.0).abs() / (sun.2 * (1.0 + d * 6.0))).max(0.0);
    if ((d * 300.0).sin() + (u * 25.0).sin() * 0.5) > 0.6 {
        c = mix(c, hex(0xFFE0A0), streak * 0.8);
    }
    mix(c, hex(0x120A24), d * 2.4)
}

/// Glossy wavy ribbons on a dark background.
fn ribbons(u: f32, v: f32, aspect: f32) -> Rgb {
    let x = u / aspect;
    let r = ((x - 0.5).powi(2) + (v - 0.45).powi(2)).sqrt();
    let mut c = mix(hex(0x2A1B4D), hex(0x07060F), smooth(0.0, 0.8, r));
    let colors = [
        hex(0xFF5D8F),
        hex(0xFF9F45),
        hex(0xFFD86B),
        hex(0x4FD1C5),
        hex(0x5B8CFF),
        hex(0xA66CFF),
    ];
    // From back to front: each next one is on top.
    for (i, &col) in colors.iter().enumerate() {
        let k = i as f32;
        let center =
            0.22 + k * 0.11 + 0.10 * (x * 5.0 + k * 0.9).sin() + 0.04 * (x * 11.0 - k * 1.7).sin();
        let half = 0.028 + 0.018 * (x * 3.0 + k).sin().abs();
        let d = (v - center) / half;
        if d.abs() < 1.0 {
            // A tube: light from above, a highlight along it, shadow below.
            let n = (1.0 - d * d).sqrt();
            let light = 0.25 + 0.75 * (n * 0.8 - d * 0.45).max(0.0);
            let spec = ((-d - 0.35).abs() < 0.12) as i32 as f32 * n * 0.6;
            c = mix(scale(col, light), [1.0; 3], spec);
        } else if d > 1.0 && d < 2.2 {
            // A soft shadow on what is below.
            c = scale(c, 0.55 + 0.45 * smooth(1.0, 2.2, d));
        }
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_have_contrast_and_detail() {
        for s in Sample::ALL {
            let img = s.image(240, 160);
            let lum: Vec<f32> = img
                .pixels()
                .map(|p| 0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32)
                .collect();
            let min = lum.iter().cloned().fold(f32::MAX, f32::min);
            let max = lum.iter().cloned().fold(f32::MIN, f32::max);
            assert!(max - min > 150.0, "{s:?}: {min}..{max}");
            let mut levels = [false; 32];
            for l in &lum {
                levels[(*l as usize / 8).min(31)] = true;
            }
            assert!(
                levels.iter().filter(|b| **b).count() > 16,
                "{s:?}: few tones"
            );
        }
    }
}
