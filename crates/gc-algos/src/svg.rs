//! Reading simple SVG pictures as a coverage mask: icons and shapes people draw or download
//! (paths, rectangles, circles, ellipses, lines, polygons and polylines; groups with
//! transforms; fill with the non-zero or even-odd rule, strokes). Colours are not kept — the
//! picture is a shape. Text, images, gradients, masks and filters are skipped.
use kurbo::{Affine, BezPath, Shape};

/// Coverage 0…1 of the picture fitted into a `size`×`size` square (centred, proportions
/// kept), by rows.
pub fn rasterize(svg: &str, size: u32) -> Result<Vec<f32>, String> {
    let doc = roxmltree::Document::parse(svg).map_err(|e| e.to_string())?;
    let root = doc.root_element();
    if root.tag_name().name() != "svg" {
        return Err("not an SVG picture".into());
    }
    let (vx, vy, vw, vh) = view_box(&root).ok_or("the picture has no size")?;
    let s = size as f64;
    let k = s / vw.max(vh);
    let fit = Affine::translate(((s - vw * k) / 2.0, (s - vh * k) / 2.0))
        * Affine::scale(k)
        * Affine::translate((-vx, -vy));
    let mut out = Drawn::default();
    walk(&root, fit, &Style::default(), &mut out);
    if out.fills.is_empty() && out.strokes.is_empty() {
        return Err("nothing to draw in the picture".into());
    }
    let mut cov = vec![0f32; (size * size) as usize];
    for (polys, nonzero) in &out.fills {
        let c = fill(polys, *nonzero, size, size);
        for (a, b) in cov.iter_mut().zip(c) {
            *a = (*a + b).min(1.0);
        }
    }
    for (line, closed, width) in &out.strokes {
        let line: Vec<[f32; 2]> = line.iter().map(|p| [p[0] as f32, p[1] as f32]).collect();
        let c = gc_core::path::stroke_coverage(&line, *closed, *width as f32, (0, 0, size, size));
        for (a, b) in cov.iter_mut().zip(c) {
            *a = (*a + b).min(1.0);
        }
    }
    Ok(cov)
}

#[derive(Default)]
struct Drawn {
    /// Filled outlines (sub-paths) and whether the rule is non-zero.
    fills: Vec<(Vec<Vec<[f64; 2]>>, bool)>,
    /// Stroked lines: points, closed, width.
    strokes: Vec<(Vec<[f64; 2]>, bool, f64)>,
}

#[derive(Clone)]
struct Style {
    fill: bool,
    nonzero: bool,
    stroke: bool,
    stroke_width: f64,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            fill: true,
            nonzero: true,
            stroke: false,
            stroke_width: 1.0,
        }
    }
}

fn view_box(n: &roxmltree::Node) -> Option<(f64, f64, f64, f64)> {
    if let Some(v) = n.attribute("viewBox") {
        let v: Vec<f64> = numbers(v);
        if v.len() == 4 && v[2] > 0.0 && v[3] > 0.0 {
            return Some((v[0], v[1], v[2], v[3]));
        }
    }
    let w = n.attribute("width").and_then(length)?;
    let h = n.attribute("height").and_then(length)?;
    (w > 0.0 && h > 0.0).then_some((0.0, 0.0, w, h))
}

/// A length: a number with an optional unit (px and unitless; others are taken as is).
fn length(s: &str) -> Option<f64> {
    let s = s.trim();
    let end = s
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E')))
        .unwrap_or(s.len());
    s[..end].parse().ok()
}

fn numbers(s: &str) -> Vec<f64> {
    s.split(|c: char| c == ',' || c.is_whitespace())
        .filter(|t| !t.is_empty())
        .filter_map(|t| t.parse().ok())
        .collect()
}

/// The element's own style over the inherited one: attributes, then `style="…"`.
fn style_of(n: &roxmltree::Node, parent: &Style) -> Style {
    let mut st = parent.clone();
    let mut set = |key: &str, v: &str| {
        let v = v.trim();
        match key {
            "fill" => st.fill = v != "none" && v != "transparent",
            "fill-rule" => st.nonzero = v != "evenodd",
            "stroke" => st.stroke = v != "none" && v != "transparent",
            "stroke-width" => {
                if let Some(w) = length(v) {
                    st.stroke_width = w;
                }
            }
            _ => {}
        }
    };
    for key in ["fill", "fill-rule", "stroke", "stroke-width"] {
        if let Some(v) = n.attribute(key) {
            set(key, v);
        }
    }
    if let Some(css) = n.attribute("style") {
        for part in css.split(';') {
            if let Some((k, v)) = part.split_once(':') {
                set(k.trim(), v);
            }
        }
    }
    st
}

/// `transform="…"`: matrix, translate, scale, rotate, skewX, skewY in order.
fn transform(s: &str) -> Affine {
    let mut t = Affine::IDENTITY;
    for part in s.split(')') {
        let Some((name, args)) = part.split_once('(') else {
            continue;
        };
        let a = numbers(args);
        let get = |i: usize, d: f64| a.get(i).copied().unwrap_or(d);
        let m = match name.trim().trim_start_matches(',').trim() {
            "matrix" if a.len() == 6 => Affine::new([a[0], a[1], a[2], a[3], a[4], a[5]]),
            "translate" => Affine::translate((get(0, 0.0), get(1, 0.0))),
            "scale" => Affine::scale_non_uniform(get(0, 1.0), get(1, get(0, 1.0))),
            "rotate" => {
                let r = Affine::rotate(get(0, 0.0).to_radians());
                let (cx, cy) = (get(1, 0.0), get(2, 0.0));
                Affine::translate((cx, cy)) * r * Affine::translate((-cx, -cy))
            }
            "skewX" => Affine::skew(get(0, 0.0).to_radians().tan(), 0.0),
            "skewY" => Affine::skew(0.0, get(0, 0.0).to_radians().tan()),
            _ => Affine::IDENTITY,
        };
        t *= m;
    }
    t
}

fn attr(n: &roxmltree::Node, k: &str) -> f64 {
    n.attribute(k).and_then(length).unwrap_or(0.0)
}

fn walk(n: &roxmltree::Node, at: Affine, parent: &Style, out: &mut Drawn) {
    for c in n.children().filter(roxmltree::Node::is_element) {
        let name = c.tag_name().name();
        if matches!(
            name,
            "defs"
                | "clipPath"
                | "mask"
                | "symbol"
                | "marker"
                | "pattern"
                | "style"
                | "title"
                | "desc"
                | "metadata"
                | "linearGradient"
                | "radialGradient"
                | "filter"
        ) || c.attribute("display") == Some("none")
            || c.attribute("visibility") == Some("hidden")
        {
            continue;
        }
        let at = match c.attribute("transform") {
            Some(t) => at * transform(t),
            None => at,
        };
        let st = style_of(&c, parent);
        let path = match name {
            "g" | "svg" | "a" => {
                walk(&c, at, &st, out);
                continue;
            }
            "path" => c.attribute("d").and_then(|d| BezPath::from_svg(d).ok()),
            "rect" => {
                let (w, h) = (attr(&c, "width"), attr(&c, "height"));
                let (rx, ry) = (attr(&c, "rx"), attr(&c, "ry"));
                let r = if rx > 0.0 { rx } else { ry };
                (w > 0.0 && h > 0.0).then(|| {
                    kurbo::RoundedRect::new(
                        attr(&c, "x"),
                        attr(&c, "y"),
                        attr(&c, "x") + w,
                        attr(&c, "y") + h,
                        r.min(w / 2.0).min(h / 2.0),
                    )
                    .to_path(0.1)
                })
            }
            "circle" => {
                let r = attr(&c, "r");
                (r > 0.0)
                    .then(|| kurbo::Circle::new((attr(&c, "cx"), attr(&c, "cy")), r).to_path(0.1))
            }
            "ellipse" => {
                let (rx, ry) = (attr(&c, "rx"), attr(&c, "ry"));
                (rx > 0.0 && ry > 0.0).then(|| {
                    kurbo::Ellipse::new((attr(&c, "cx"), attr(&c, "cy")), (rx, ry), 0.0)
                        .to_path(0.1)
                })
            }
            "line" => {
                let mut p = BezPath::new();
                p.move_to((attr(&c, "x1"), attr(&c, "y1")));
                p.line_to((attr(&c, "x2"), attr(&c, "y2")));
                Some(p)
            }
            "polygon" | "polyline" => {
                let v = numbers(c.attribute("points").unwrap_or(""));
                let mut p = BezPath::new();
                for (i, q) in v.as_chunks::<2>().0.iter().enumerate() {
                    if i == 0 {
                        p.move_to((q[0], q[1]));
                    } else {
                        p.line_to((q[0], q[1]));
                    }
                }
                if name == "polygon" {
                    p.close_path();
                }
                Some(p)
            }
            _ => None,
        };
        let Some(path) = path else { continue };
        let path = at * path;
        let lines = flatten(&path);
        // A line has no inside: drawn only when stroked.
        if st.fill && name != "line" && name != "polyline" || name == "polyline" && st.fill {
            let polys: Vec<Vec<[f64; 2]>> = lines
                .iter()
                .filter(|l| l.0.len() >= 3)
                .map(|l| l.0.clone())
                .collect();
            if !polys.is_empty() {
                out.fills.push((polys, st.nonzero));
            }
        }
        if st.stroke {
            // The stroke width grows with the transform (its average scale).
            let k = at.determinant().abs().sqrt();
            for (pts, closed) in lines {
                out.strokes.push((pts, closed, st.stroke_width * k));
            }
        }
    }
}

/// Sub-paths as polylines, and whether each is closed.
fn flatten(p: &BezPath) -> Vec<(Vec<[f64; 2]>, bool)> {
    let mut out: Vec<(Vec<[f64; 2]>, bool)> = Vec::new();
    kurbo::flatten(p, 0.15, |el| match el {
        kurbo::PathEl::MoveTo(q) => out.push((vec![[q.x, q.y]], false)),
        kurbo::PathEl::LineTo(q) => {
            if out.is_empty() {
                out.push((Vec::new(), false));
            }
            out.last_mut().expect("a sub-path").0.push([q.x, q.y]);
        }
        kurbo::PathEl::ClosePath => {
            if let Some(l) = out.last_mut() {
                l.1 = true;
            }
        }
        _ => {}
    });
    out
}

/// Fill polygons into a `w`×`h` coverage mask: 5 sample rows per pixel row, exact spans
/// along them.
fn fill(polys: &[Vec<[f64; 2]>], nonzero: bool, w: u32, h: u32) -> Vec<f32> {
    const SUB: usize = 5;
    let (wu, hu) = (w as usize, h as usize);
    let mut cov = vec![0f32; wu * hu];
    let mut xs: Vec<(f64, i32)> = Vec::new();
    for y in 0..hu {
        for sub in 0..SUB {
            let sy = y as f64 + (sub as f64 + 0.5) / SUB as f64;
            xs.clear();
            for p in polys {
                for i in 0..p.len() {
                    let (a, b) = (p[i], p[(i + 1) % p.len()]);
                    if (a[1] <= sy) != (b[1] <= sy) {
                        let x = a[0] + (sy - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
                        xs.push((x, if b[1] > a[1] { 1 } else { -1 }));
                    }
                }
            }
            xs.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut wind = 0;
            for i in 0..xs.len() {
                wind += xs[i].1;
                let inside = if nonzero { wind != 0 } else { wind % 2 != 0 };
                if !inside || i + 1 == xs.len() {
                    continue;
                }
                let (x0, x1) = (
                    xs[i].0.clamp(0.0, w as f64),
                    xs[i + 1].0.clamp(0.0, w as f64),
                );
                if x1 <= x0 {
                    continue;
                }
                let row = &mut cov[y * wu..(y + 1) * wu];
                let (c0, c1) = (x0.floor() as usize, (x1.ceil() as usize).min(wu));
                for (cx, v) in row.iter_mut().enumerate().take(c1).skip(c0) {
                    let part = (x1.min(cx as f64 + 1.0) - x0.max(cx as f64)).max(0.0);
                    *v += (part / SUB as f64) as f32;
                }
            }
        }
    }
    for v in &mut cov {
        *v = v.min(1.0);
    }
    cov
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(c: &[f32], size: u32, x: u32, y: u32) -> f32 {
        c[(y * size + x) as usize]
    }

    #[test]
    fn shapes_fill_their_area() {
        // A square of the whole view box, a circle cut out of it (even-odd).
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10">
            <path fill-rule="evenodd" d="M0 0H10V10H0Z M5 2 A3 3 0 1 0 5.001 2Z"/>
        </svg>"#;
        let c = rasterize(svg, 40).unwrap();
        assert!(at(&c, 40, 2, 2) > 0.99);
        assert!(at(&c, 40, 20, 20) < 0.01, "the hole");
        // A wide picture sits in the middle, proportions kept.
        let wide = r#"<svg viewBox="0 0 20 10"><rect x="0" y="0" width="20" height="10"/></svg>"#;
        let c = rasterize(wide, 40).unwrap();
        assert!(at(&c, 40, 20, 5) < 0.01 && at(&c, 40, 20, 20) > 0.99);
        // Total coverage of a circle ≈ its area.
        let circle = r#"<svg width="100" height="100"><circle cx="50" cy="50" r="40"/></svg>"#;
        let c = rasterize(circle, 100).unwrap();
        let area: f32 = c.iter().sum();
        assert!(
            (area - std::f32::consts::PI * 1600.0).abs() < 40.0,
            "{area}"
        );
    }

    #[test]
    fn groups_transforms_strokes_and_styles() {
        let svg = r#"<svg viewBox="0 0 100 100">
            <g transform="translate(50 0) scale(0.5)">
              <rect width="100" height="100" style="fill:#000"/>
            </g>
            <line x1="0" y1="90" x2="40" y2="90" stroke="black" stroke-width="6"/>
            <rect width="20" height="20" fill="none"/>
            <defs><rect width="100" height="100"/></defs>
        </svg>"#;
        let c = rasterize(svg, 100).unwrap();
        assert!(at(&c, 100, 75, 25) > 0.99, "moved and scaled");
        assert!(at(&c, 100, 25, 25) < 0.01, "outside it");
        assert!(at(&c, 100, 20, 90) > 0.9, "the stroke");
        assert!(
            at(&c, 100, 5, 5) < 0.01,
            "an unfilled rectangle and defs are not drawn"
        );
    }

    #[test]
    fn rejects_what_is_not_a_picture() {
        assert!(rasterize("<html/>", 10).is_err());
        assert!(rasterize("not xml", 10).is_err());
        assert!(rasterize(r#"<svg viewBox="0 0 1 1"></svg>"#, 10).is_err());
    }
}
