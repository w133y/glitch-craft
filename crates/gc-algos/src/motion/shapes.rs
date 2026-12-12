//! A library of vector shapes for the cell effects: distance to the border of a shape
//! inscribed in the [-1, 1]² square (y — up; negative — inside).
use std::f32::consts::{FRAC_1_SQRT_2, PI, SQRT_2};

/// All shapes in the order shown in the picker (`symbol` — a font symbol, drawn separately).
pub const SHAPES: &[&str] = &[
    "circle", "ring", "square", "rounded", "diamond", "triangle", "hexagon", "star", "sparkle",
    "heart", "plus", "cross", "moon", "drop", "flower", "arrow", "bat", "pumpkin", "ghost",
    "skull", "cat", "smiley", "symbol",
];

/// The same with a "none" option — for the second and third shapes of a mix.
pub const SHAPES_OR_NONE: &[&str] = &[
    "none", "circle", "ring", "square", "rounded", "diamond", "triangle", "hexagon", "star",
    "sparkle", "heart", "plus", "cross", "moon", "drop", "flower", "arrow", "bat", "pumpkin",
    "ghost", "skull", "cat", "smiley", "symbol",
];

/// Ready-made sets for the shape mix.
pub fn shape_set(set: &str) -> Option<&'static [&'static str]> {
    Some(match set {
        "halloween" => &["pumpkin", "bat", "ghost", "skull"],
        "love" => &["heart", "sparkle", "circle"],
        "geometric" => &["triangle", "square", "hexagon", "circle"],
        "cosmic" => &["star", "sparkle", "moon", "circle"],
        "nature" => &["flower", "drop", "circle"],
        "pixel" => &["square", "plus", "rounded"],
        _ => return None,
    })
}

fn len(x: f32, y: f32) -> f32 {
    x.hypot(y)
}

fn bx(x: f32, y: f32, hx: f32, hy: f32) -> f32 {
    let (qx, qy) = (x.abs() - hx, y.abs() - hy);
    len(qx.max(0.0), qy.max(0.0)) + qx.max(qy).min(0.0)
}

/// An approximate distance to an ellipse (enough for edge smoothing).
fn ell(x: f32, y: f32, rx: f32, ry: f32) -> f32 {
    (len(x / rx, y / ry) - 1.0) * rx.min(ry)
}

fn rot(x: f32, y: f32, a: f32) -> (f32, f32) {
    let (s, c) = a.sin_cos();
    (c * x - s * y, s * x + c * y)
}

/// An equilateral triangle pointing up, "radius" r, centred at (0, 0).
fn tri(x: f32, y: f32, r: f32) -> f32 {
    let k = 3f32.sqrt();
    let (mut px, mut py) = (x.abs() - r, y + r / k);
    if px + k * py > 0.0 {
        (px, py) = ((px - k * py) / 2.0, (-k * px - py) / 2.0);
    }
    px -= px.clamp(-2.0 * r, 0.0);
    -len(px, py) * py.signum()
}

fn heart(x: f32, y: f32) -> f32 {
    let s = 0.58;
    let (px, py) = (x.abs() * s, (y + 0.9) * s);
    let d = if px + py > 1.0 {
        len(px - 0.25, py - 0.75) - SQRT_2 / 4.0
    } else {
        let a = len(px, py - 1.0);
        let m = 0.5 * (px + py).max(0.0);
        a.min(len(px - m, py - m)) * (px - py).signum()
    };
    d / s
}

fn star5(x: f32, y: f32, r: f32, rf: f32) -> f32 {
    let (k1x, k1y) = (0.809_017, -0.587_785);
    let (k2x, k2y) = (-k1x, k1y);
    let (mut px, mut py) = (x.abs(), y);
    let d1 = (k1x * px + k1y * py).max(0.0) * 2.0;
    px -= d1 * k1x;
    py -= d1 * k1y;
    let d2 = (k2x * px + k2y * py).max(0.0) * 2.0;
    px -= d2 * k2x;
    py -= d2 * k2y;
    px = px.abs();
    py -= r;
    let (bax, bay) = (rf * -k1y, rf * k1x - 1.0);
    let h = ((px * bax + py * bay) / (bax * bax + bay * bay)).clamp(0.0, r);
    len(px - bax * h, py - bay * h) * (py * bax - px * bay).signum()
}

fn hexagon(x: f32, y: f32, r: f32) -> f32 {
    let (kx, ky, kz) = (-0.866_025_4, 0.5, 0.577_350_3);
    let (mut px, mut py) = (x.abs(), y.abs());
    let d = 2.0 * (kx * px + ky * py).min(0.0);
    px -= d * kx;
    py -= d * ky;
    px -= px.clamp(-kz * r, kz * r);
    py -= r;
    len(px, py) * py.signum()
}

/// The distance to shape `name` at point (x, y).
pub fn shape_sd(name: &str, x: f32, y: f32) -> f32 {
    let (ax, ay) = (x.abs(), y.abs());
    match name {
        "ring" => (len(x, y) - 0.72).abs() - 0.28,
        "square" => bx(x, y, 1.0, 1.0),
        "rounded" => bx(x, y, 0.55, 0.55) - 0.45,
        "diamond" => (ax + ay - 1.0) * FRAC_1_SQRT_2,
        "triangle" => tri(x, y + 0.27, 0.95),
        "hexagon" => hexagon(y, x, 0.9),
        "star" => star5(x, y + 0.08, 1.0, 0.45),
        "sparkle" => (ax.sqrt() + ay.sqrt() - 1.0) * 0.5,
        "heart" => heart(x, y),
        "plus" => bx(x, y, 1.0, 0.34).min(bx(x, y, 0.34, 1.0)),
        "cross" => {
            let (u, v) = rot(x, y, PI / 4.0);
            bx(u, v, 1.2, 0.3).min(bx(u, v, 0.3, 1.2))
        }
        "moon" => (len(x, y) - 1.0).max(-(len(x - 0.45, y - 0.25) - 0.82)),
        "drop" => {
            let c = len(x, y + 0.32) - 0.62;
            let w = 0.62 * (1.0 - (y + 0.32) / 1.3);
            let cone = ((ax - w) * 0.9).max(y - 0.98).max(-0.32 - y);
            c.min(cone)
        }
        "flower" => {
            let a = y.atan2(x);
            let petals = (len(x, y) - (0.72 + 0.26 * (5.0 * a).cos())) * 0.7;
            petals.min(len(x, y) - 0.5)
        }
        "arrow" => tri(x, y - 0.35, 0.6).min(bx(x, y + 0.45, 0.2, 0.5)),
        "bat" => {
            let body = ell(x, y + 0.02, 0.22, 0.42);
            let head = len(x, y - 0.32) - 0.2;
            let ears = tri(ax - 0.11, y - 0.52, 0.11);
            let t = (ax - 0.15).max(0.0);
            let top = 0.12 + 0.5 * t.powf(1.3);
            let scallop = (PI * t / 0.283).sin().abs();
            let bot = top - (0.62 - 0.5 * t) + 0.2 * scallop;
            let wing = ((y - top).max(bot - y).max(ax - 1.0).max(0.12 - ax)) * 0.7;
            body.min(head).min(ears).min(wing)
        }
        "pumpkin" => {
            let mid = ell(x, y + 0.12, 0.42, 0.66);
            let side = ell(ax - 0.36, y + 0.14, 0.5, 0.6);
            let stem = bx(x - 0.04, y - 0.62, 0.08, 0.2);
            let body = mid.min(side).min(stem);
            let eyes = tri(ax - 0.27, y - 0.02, 0.15);
            let mouth = bx(x, y + 0.38, 0.38, 0.08);
            body.max(-eyes).max(-mouth)
        }
        "ghost" => {
            let head = len(x, y - 0.22) - 0.62;
            let hem = -0.82 + 0.13 * (x * PI / 0.21).cos();
            let skirt = (ax - 0.62).max(y - 0.22).max(hem - y);
            let eyes = ell(ax - 0.22, y - 0.28, 0.1, 0.15);
            head.min(skirt).max(-eyes)
        }
        "skull" => {
            let top = len(x, y - 0.2) - 0.68;
            let jaw = bx(x, y + 0.45, 0.4, 0.25) - 0.06;
            let eyes = len(ax - 0.26, y - 0.1) - 0.19;
            let nose = (ax + (y + 0.15).abs() - 0.1) * FRAC_1_SQRT_2;
            let teeth =
                bx((ax - 0.12).abs(), y + 0.6, 0.025, 0.14).min(bx(x, y + 0.6, 0.025, 0.14));
            top.min(jaw).max(-eyes).max(-nose).max(-teeth)
        }
        "cat" => {
            let head = ell(x, y + 0.12, 0.78, 0.66);
            let ears = tri(ax - 0.45, y - 0.55, 0.32);
            head.min(ears)
        }
        "smiley" => {
            let face = len(x, y) - 1.0;
            let eyes = ell(ax - 0.33, y - 0.3, 0.12, 0.2);
            let mouth = ((len(x, y - 0.1) - 0.58).abs() - 0.09).max(y + 0.12);
            face.max(-eyes).max(-mouth)
        }
        _ => len(x, y) - 1.0,
    }
}

/// A `px`×`px` shape icon (coverage 0…1 by rows) — for the shape picker in the UI.
pub fn shape_icon(name: &str, px: u32) -> Vec<f32> {
    let s = px as f32;
    let aa = 2.4 / s;
    (0..px * px)
        .map(|i| {
            let (x, y) = ((i % px) as f32, (i / px) as f32);
            let u = ((x + 0.5) / s * 2.0 - 1.0) / 0.86;
            let v = (1.0 - (y + 0.5) / s * 2.0) / 0.86;
            let d = if name == "symbol" {
                // An "A" of two strokes and a crossbar — the "font symbol" mark.
                let leg = |sx: f32| {
                    let (a, b) = rot(u - sx * 0.3, v, -sx * 0.33);
                    bx(a, b, 0.11, 0.95)
                };
                leg(-1.0)
                    .min(leg(1.0))
                    .min(bx(u, v + 0.2, 0.32, 0.1))
                    .max(v.abs() - 0.9)
            } else {
                shape_sd(name, u, v)
            };
            ((aa - d) / (2.0 * aa)).clamp(0.0, 1.0)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shape_covers_its_centre_area_and_fits_the_cell() {
        for &s in SHAPES.iter().filter(|&&s| s != "symbol") {
            let icon = shape_icon(s, 48);
            let filled = icon.iter().filter(|&&c| c > 0.5).count();
            assert!(filled > 48 * 48 / 12, "{s}: too small ({filled})");
            assert!(filled < 48 * 48 * 95 / 100, "{s}: fills everything");
            // The cell corners are empty (except for the square).
            if s != "square" {
                assert!(icon[0] < 0.5 && icon[48 * 48 - 1] < 0.5, "{s}: corner");
            }
        }
        for set in [
            "halloween",
            "love",
            "geometric",
            "cosmic",
            "nature",
            "pixel",
        ] {
            assert!(shape_set(set).unwrap().iter().all(|s| SHAPES.contains(s)));
        }
    }
}
