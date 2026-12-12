//! The raster of a path layer: fill (even-odd) and an anti-aliased stroke within the path.
use crate::typeset::Raster;
use gc_core::Image;
use gc_core::path::{PathLayer, coverage, stroke_coverage};

/// The layer raster in a `w × h` document; `None` — nothing is visible.
pub fn rasterize(p: &PathLayer, w: u32, h: u32) -> Option<Raster> {
    let line = p.polyline();
    if line.is_empty() || (p.fill.is_none() && p.stroke.is_none()) {
        return None;
    }
    let pad = if p.stroke.is_some() {
        p.width / 2.0 + 2.0
    } else {
        1.0
    };
    let (mut lo, mut hi) = (line[0], line[0]);
    for q in &line {
        lo = [lo[0].min(q[0]), lo[1].min(q[1])];
        hi = [hi[0].max(q[0]), hi[1].max(q[1])];
    }
    let x0 = ((lo[0] - pad).floor() as i32).max(0);
    let y0 = ((lo[1] - pad).floor() as i32).max(0);
    let x1 = ((hi[0] + pad).ceil() as i32).min(w as i32);
    let y1 = ((hi[1] + pad).ceil() as i32).min(h as i32);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let (bw, bh) = ((x1 - x0) as u32, (y1 - y0) as u32);
    let fill = match p.fill {
        Some(_) if p.closed && line.len() >= 3 => {
            let shifted: Vec<[f32; 2]> = line
                .iter()
                .map(|q| [q[0] - x0 as f32, q[1] - y0 as f32])
                .collect();
            coverage(&shifted, bw, bh)
        }
        _ => Vec::new(),
    };
    let stroke = match p.stroke {
        Some(_) => stroke_coverage(&line, p.closed, p.width, (x0, y0, bw, bh)),
        None => Vec::new(),
    };
    let f = p
        .fill
        .map_or([0.0; 3], |c| [c.0 as f32, c.1 as f32, c.2 as f32]);
    let s = p
        .stroke
        .map_or([0.0; 3], |c| [c.0 as f32, c.1 as f32, c.2 as f32]);
    let image = Image::from_fn(bw, bh, |x, y| {
        let i = (y * bw + x) as usize;
        let cf = fill.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
        let cs = stroke.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
        // The stroke over the fill.
        let a = cs + cf * (1.0 - cs);
        if a <= 0.0 {
            return image::Rgba([0; 4]);
        }
        let c = |k: usize| ((f[k] * cf * (1.0 - cs) + s[k] * cs) / a).round() as u8;
        image::Rgba([c(0), c(1), c(2), (a * 255.0).round() as u8])
    });
    Some(Raster {
        image,
        x: x0,
        y: y0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gc_core::path::PenNode;
    use gc_palette::Rgb;

    #[test]
    fn fill_and_stroke_land_where_expected() {
        let sq = |a: f32, b: f32| {
            vec![
                PenNode::corner([a, a]),
                PenNode::corner([b, a]),
                PenNode::corner([b, b]),
                PenNode::corner([a, b]),
            ]
        };
        let p = PathLayer {
            nodes: sq(10.0, 30.0),
            fill: Some(Rgb(255, 0, 0)),
            stroke: Some(Rgb(0, 0, 255)),
            width: 4.0,
            ..Default::default()
        };
        let r = rasterize(&p, 50, 50).unwrap();
        let at = |x: i32, y: i32| r.image.get_pixel((x - r.x) as u32, (y - r.y) as u32).0;
        assert_eq!(at(20, 20), [255, 0, 0, 255]);
        assert_eq!(at(10, 20), [0, 0, 255, 255]);
        assert!(r.x >= 6 && r.x <= 8);
        let open = PathLayer {
            closed: false,
            fill: Some(Rgb(255, 0, 0)),
            stroke: None,
            ..p.clone()
        };
        assert!(rasterize(&open, 50, 50).is_none_or(|r| r.image.pixels().all(|q| q[3] == 0)));
        let off = PathLayer {
            nodes: sq(100.0, 120.0),
            ..p
        };
        assert!(rasterize(&off, 50, 50).is_none());
    }
}
