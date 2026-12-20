//! The current colour: the eyedropper picks it; the bucket, the shapes and the colour layer paint with it.
use crate::Shell;
use gc_core::{Image, LayerKind, PathLayer, PenNode};
use gc_palette::Rgb;
use std::collections::VecDeque;

/// Pixels whose colour (with alpha) differs from the one at `at` by at most `tol` in every
/// channel; `contiguous` — only those connected to it.
pub fn region(img: &Image, at: [u32; 2], tol: u8, contiguous: bool) -> Vec<bool> {
    let (w, h) = img.dimensions();
    let mut out = vec![false; (w as usize) * (h as usize)];
    if at[0] >= w || at[1] >= h {
        return out;
    }
    let raw = img.as_raw();
    let seed = img.get_pixel(at[0], at[1]).0;
    let close = |i: usize| (0..4).all(|c| raw[i * 4 + c].abs_diff(seed[c]) <= tol);
    if !contiguous {
        for (i, o) in out.iter_mut().enumerate() {
            *o = close(i);
        }
        return out;
    }
    let mut queue = VecDeque::from([(at[0], at[1])]);
    out[(at[1] * w + at[0]) as usize] = true;
    while let Some((x, y)) = queue.pop_front() {
        let near = [
            (x.wrapping_sub(1), y),
            (x + 1, y),
            (x, y.wrapping_sub(1)),
            (x, y + 1),
        ];
        for (nx, ny) in near {
            if nx >= w || ny >= h {
                continue;
            }
            let i = (ny * w + nx) as usize;
            if !out[i] && close(i) {
                out[i] = true;
                queue.push_back((nx, ny));
            }
        }
    }
    out
}

/// Paint `color` over `area` of `img`; `cover(x, y)` (0–1) — how much of pixel (x, y) may change.
fn paint(img: &mut Image, area: &[bool], color: Rgb, cover: impl Fn(u32, u32) -> f32) {
    let w = img.width();
    let to = [color.0, color.1, color.2, 255];
    for (i, px) in img.pixels_mut().enumerate() {
        if !area[i] {
            continue;
        }
        let k = cover(i as u32 % w, i as u32 / w);
        if k <= 0.0 {
            continue;
        }
        for (v, t) in px.0.iter_mut().zip(to) {
            *v = (*v as f32 + (t as f32 - *v as f32) * k.min(1.0)).round() as u8;
        }
    }
}

impl Shell {
    /// The eyedropper: the colour of the shown image at `at` (document pixels) becomes the current one.
    pub fn pick_color(&mut self, at: [f32; 2]) -> bool {
        let Some(c) = self.color_at(at) else {
            return false;
        };
        self.color = c;
        true
    }

    /// A layer of the current colour over the whole picture: a filled path, so its colour can be
    /// changed in the inspector and it can be moved, masked or transformed like any shape.
    pub fn add_color_layer(&mut self) {
        let (c, name) = (self.color, self.tr("layer-color-fill"));
        self.with_tab(|t| {
            let (w, h) = (t.doc.width as f32, t.doc.height as f32);
            let path = PathLayer {
                nodes: [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]]
                    .into_iter()
                    .map(PenNode::corner)
                    .collect(),
                closed: true,
                round: 0.0,
                fill: Some(c),
                stroke: None,
                width: 1.0,
                ..PathLayer::default()
            };
            t.add_path(&name, path);
        });
    }

    /// The bucket at `at` (document pixels): the selected picture layer is filled in place where
    /// its colour is like the clicked one; otherwise the area of the shown image like the clicked
    /// point is filled on a new layer. A selection limits the fill. `false` — nothing to fill.
    pub fn bucket(&mut self, at: [f32; 2]) -> bool {
        let (tol, contiguous, color) = (
            self.bucket_tolerance.round().clamp(0.0, 255.0) as u8,
            self.bucket_contiguous,
            self.color,
        );
        let Some(t) = self.tab() else {
            return false;
        };
        if at[0] < 0.0 || at[1] < 0.0 {
            return false;
        }
        let (w, h) = (t.doc.width, t.doc.height);
        let (ax, ay) = (at[0] as u32, at[1] as u32);
        let sel = t.selection.as_ref().map(|s| s.mask(w, h));
        let cover = move |x: i64, y: i64| match &sel {
            Some(m) if x >= 0 && y >= 0 => m.get(x as u32, y as u32) as f32 / 255.0,
            Some(_) => 0.0,
            None => 1.0,
        };
        let layer = t.selected.and_then(|id| match &t.doc.find(id)?.kind {
            LayerKind::Image(im) => Some((id, im.x, im.y)),
            _ => None,
        });
        if let Some((id, x, y)) = layer {
            let mut done = false;
            self.with_tab(|t| {
                if t.check_locked(id) {
                    return;
                }
                let (lx, ly) = (ax as i64 - x as i64, ay as i64 - y as i64);
                let Some(LayerKind::Image(im)) = t.doc.find(id).map(|l| &l.kind) else {
                    return;
                };
                let (iw, ih) = im.image.dimensions();
                if lx < 0 || ly < 0 || lx >= iw as i64 || ly >= ih as i64 {
                    return;
                }
                let area = region(&im.image, [lx as u32, ly as u32], tol, contiguous);
                t.begin_edit_as(id, "Fill");
                if let Some(LayerKind::Image(im)) = t.doc.find_mut(id).map(|l| &mut l.kind) {
                    paint(&mut im.image, &area, color, |px, py| {
                        cover(px as i64 + x as i64, py as i64 + y as i64)
                    });
                }
                t.commit_edit();
                done = true;
            });
            return done;
        }
        if ax >= w || ay >= h {
            return false;
        }
        let Some(shown) = self.result_image() else {
            return false;
        };
        let area = region(&shown, [ax, ay], tol, contiguous);
        let mut img = Image::new(w, h);
        paint(&mut img, &area, color, |px, py| cover(px as i64, py as i64));
        let name = self.tr("layer-fill");
        self.with_tab(|t| {
            t.place_image(img, &name);
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_region_stops_at_other_colours_unless_it_need_not_be_connected() {
        // Two red halves split by a blue column.
        let img = Image::from_fn(9, 3, |x, _| {
            if x == 4 {
                image::Rgba([0, 0, 255, 255])
            } else {
                image::Rgba([255, 0, 0, 255])
            }
        });
        let near = region(&img, [0, 0], 0, true);
        assert_eq!(near.iter().filter(|&&v| v).count(), 12);
        let all = region(&img, [0, 0], 0, false);
        assert_eq!(all.iter().filter(|&&v| v).count(), 24);
        // A large tolerance spreads past the column.
        assert!(region(&img, [0, 0], 255, true).iter().all(|&v| v));
        // Transparency is a colour of its own.
        let clear = Image::from_fn(3, 1, |x, _| {
            image::Rgba([0, 0, 0, if x == 1 { 255 } else { 0 }])
        });
        assert_eq!(region(&clear, [0, 0], 10, false), vec![true, false, true]);
    }
}
