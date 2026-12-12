//! Effects made of pieces (tiles, cells, shapes, shards) taken apart into objects.
//!
//! The effect draws itself as usual and tells which piece each pixel belongs to (`key`).
//! Edited pieces are then drawn again on top: moved, stretched about their centre, filled
//! with their own colour or hidden; where a piece left, the `hole` shows. Without edits the
//! picture is exactly the effect's own.
use crate::EffectCtx;
use gc_core::Image;
use image::Rgba;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};

/// No piece (a gap, a line between pieces).
const NONE: u32 = u32::MAX;

/// A piece number from grid coordinates and a part of the cell: the same between renders
/// and versions (never `u32::MAX`).
pub fn pack(col: i64, row: i64, part: u8) -> u32 {
    ((col as u32 & 0x3FFF) << 17) | ((row as u32 & 0x3FFF) << 3) | (part as u32 & 7)
}

/// Edits applied to `base` (the effect's output); where a piece left, the input shows.
pub fn finish(
    input: &Image,
    base: Image,
    ctx: &EffectCtx,
    key: impl Fn(u32, u32) -> Option<u32> + Sync,
) -> Image {
    finish_with(base, ctx, key, |x, y| *input.get_pixel(x, y))
}

/// Edits applied to `base`; where a piece left, `hole` shows.
pub fn finish_with(
    base: Image,
    ctx: &EffectCtx,
    key: impl Fn(u32, u32) -> Option<u32> + Sync,
    hole: impl Fn(u32, u32) -> Rgba<u8> + Sync,
) -> Image {
    if ctx.objects.is_none() && ctx.probe.is_none() {
        return base;
    }
    let (w, h) = base.dimensions();
    if w == 0 || h == 0 {
        return base;
    }
    let ids: Vec<u32> = (0..w * h)
        .into_par_iter()
        .map(|i| key(i % w, i / w).unwrap_or(NONE))
        .collect();
    // Each piece's bounding box (runs along rows: one update per run).
    let mut boxes: HashMap<u32, [u32; 4]> = HashMap::new();
    for y in 0..h {
        let row = &ids[(y * w) as usize..((y + 1) * w) as usize];
        let mut x = 0usize;
        while x < row.len() {
            let id = row[x];
            let start = x;
            while x < row.len() && row[x] == id {
                x += 1;
            }
            if id == NONE {
                continue;
            }
            let b = boxes
                .entry(id)
                .or_insert([start as u32, y, x as u32 - 1, y]);
            b[0] = b[0].min(start as u32);
            b[2] = b[2].max(x as u32 - 1);
            b[3] = y;
        }
    }
    let centre = |b: &[u32; 4]| {
        [
            (b[0] + b[2] + 1) as f32 * 0.5,
            (b[1] + b[3] + 1) as f32 * 0.5,
        ]
    };
    let half = |b: &[u32; 4]| {
        [
            (b[2] + 1 - b[0]) as f32 * 0.5,
            (b[3] + 1 - b[1]) as f32 * 0.5,
        ]
    };
    let mut order: Vec<u32> = boxes.keys().copied().collect();
    order.sort_unstable();
    let (wf, hf) = (w as f32, h as f32);
    // Edited pieces in number order (the later lies on top); hidden ones only leave a hole.
    let mut moved = HashSet::new();
    let mut shown = Vec::new();
    for &id in &order {
        if !ctx.edited(id) {
            continue;
        }
        moved.insert(id);
        if let Some(m) = ctx.object(id, wf, hf) {
            shown.push((id, centre(&boxes[&id]), half(&boxes[&id]), m));
        }
    }
    if ctx.probe.is_some() {
        for &id in order.iter().filter(|id| !moved.contains(id)) {
            let (c, hs) = (centre(&boxes[&id]), half(&boxes[&id]));
            ctx.mark_rect(id, c[0], c[1], hs[0], hs[1]);
        }
        for (id, c, hs, m) in &shown {
            ctx.mark_rect(*id, c[0] + m.dx, c[1] + m.dy, hs[0] * m.sx, hs[1] * m.sy);
        }
        // Only looking up where the pieces are: the picture is not needed.
        return base;
    }
    if moved.is_empty() {
        return base;
    }
    let mut out = base.clone();
    let wu = w as usize;
    out.par_chunks_mut(wu * 4).enumerate().for_each(|(y, row)| {
        let py = y as f32 + 0.5;
        for x in 0..wu {
            let px = x as f32 + 0.5;
            let mut got = None;
            for (id, c, _, m) in shown.iter().rev() {
                if m.sx <= 1e-3 || m.sy <= 1e-3 {
                    continue;
                }
                let qx = c[0] + (px - c[0] - m.dx) / m.sx;
                let qy = c[1] + (py - c[1] - m.dy) / m.sy;
                if !(0.0..wf).contains(&qx) || !(0.0..hf).contains(&qy) {
                    continue;
                }
                let (qx, qy) = (qx as u32, qy as u32);
                if ids[(qy * w + qx) as usize] == *id {
                    let b = *base.get_pixel(qx, qy);
                    got = Some(match m.color {
                        Some(k) => {
                            let k = k.map(|v| (v * 255.0).round().clamp(0.0, 255.0) as u8);
                            Rgba([k[0], k[1], k[2], b[3]])
                        }
                        None => b,
                    });
                    break;
                }
            }
            let i = y * wu + x;
            let p = got.unwrap_or_else(|| {
                if moved.contains(&ids[i]) {
                    hole(x as u32, y as u32)
                } else {
                    *base.get_pixel(x as u32, y as u32)
                }
            });
            row[x * 4..x * 4 + 4].copy_from_slice(&p.0);
        }
    });
    out
}

/// Whether pieces are edited or looked up now (otherwise a piece map is not needed).
pub fn active(ctx: &EffectCtx) -> bool {
    ctx.objects.is_some() || ctx.probe.is_some()
}

/// A colour 0…1 as a pixel with alpha `a`.
pub fn rgba(c: [f32; 3], a: u8) -> Rgba<u8> {
    let v = |k: f32| (k.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    Rgba([v(c[0]), v(c[1]), v(c[2]), a])
}
