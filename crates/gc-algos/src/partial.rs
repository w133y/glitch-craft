//! An effect run again on only the part of its input that changed (a stroke, a moved
//! picture): for effects whose pixel depends only on the input within a known distance, the
//! result there is the same as running them on the whole frame — the rest is the previous
//! output as it was. Which effects those are and how far they look: [`local_reach`].
use gc_core::{EffectInstance, Image};
use rayon::prelude::*;

/// A rectangle of pixels: x0, y0, x1, y1 (the ends excluded).
pub type Rect = [u32; 4];

/// Where `a` and `b` (the same size) differ: the box around all such pixels, `None` — nowhere.
pub fn changed_rect(a: &Image, b: &Image) -> Option<Rect> {
    let (w, h) = a.dimensions();
    if b.dimensions() != (w, h) || w == 0 {
        return Some([0, 0, w, h]);
    }
    let row = (w * 4) as usize;
    let rows: Vec<Option<(u32, u32)>> = a
        .as_raw()
        .par_chunks(row)
        .zip(b.as_raw().par_chunks(row))
        .map(|(ra, rb)| {
            let px = |i: usize| ra[i * 4..i * 4 + 4] != rb[i * 4..i * 4 + 4];
            let first = (0..w as usize).find(|&i| px(i))?;
            let last = (0..w as usize).rev().find(|&i| px(i))?;
            Some((first as u32, last as u32 + 1))
        })
        .collect();
    let mut out: Option<Rect> = None;
    for (y, r) in rows.iter().enumerate() {
        if let Some((x0, x1)) = *r {
            let y = y as u32;
            out = Some(match out {
                None => [x0, y, x1, y + 1],
                Some(o) => [o[0].min(x0), o[1], o[2].max(x1), y + 1],
            });
        }
    }
    out
}

/// `r` grown by `d` on every side, within a `w`×`h` frame.
fn grow(r: Rect, d: u32, w: u32, h: u32) -> Rect {
    [
        r[0].saturating_sub(d),
        r[1].saturating_sub(d),
        (r[2] + d).min(w),
        (r[3] + d).min(h),
    ]
}

/// The piece of the frame `run` is given for a change within `changed`: the change grown by
/// `reach` twice (the output that can differ, and the input that output depends on), its
/// corners on multiples of `align` (the effect's cells and patterns then fall as they do on
/// the whole frame). Returns (the piece, the output part to take from it).
pub fn piece(changed: Rect, reach: u32, align: u32, w: u32, h: u32) -> (Rect, Rect) {
    let out = grow(changed, reach, w, h);
    let c = grow(out, reach, w, h);
    let a = align.max(1);
    let piece = [
        c[0] / a * a,
        c[1] / a * a,
        (c[2].div_ceil(a) * a).min(w),
        (c[3].div_ceil(a) * a).min(h),
    ];
    (piece, out)
}

/// The output of `run` on the whole of `input` — given its output `before` for an input
/// that differs from `input` only within `changed` — by running it on a piece of `input`
/// only (see [`piece`]). Exact for an effect that looks no further than `reach` pixels and
/// draws the same wherever its cells and patterns fall the same (every `align` pixels).
pub fn recompute(
    run: &dyn Fn(&Image) -> Result<Image, String>,
    before: &Image,
    input: &Image,
    changed: Rect,
    reach: u32,
    align: u32,
) -> Result<Image, String> {
    let (w, h) = input.dimensions();
    let (p, o) = piece(changed, reach, align, w, h);
    let crop = image::imageops::crop_imm(input, p[0], p[1], p[2] - p[0], p[3] - p[1]).to_image();
    let done = run(&crop)?;
    if done.dimensions() != crop.dimensions() || before.dimensions() != (w, h) {
        return Err("the effect changed the size".into());
    }
    let mut out = before.clone();
    let (dw, ow) = (done.width() as usize * 4, w as usize * 4);
    let (x0, x1) = (o[0] as usize * 4, o[2] as usize * 4);
    let px = p[0] as usize * 4;
    let (src, dst): (&[u8], &mut [u8]) = (done.as_raw(), &mut out);
    for y in o[1]..o[3] {
        let s = (y - p[1]) as usize * dw;
        let d = y as usize * ow;
        dst[d + x0..d + x1].copy_from_slice(&src[s + x0 - px..s + x1 - px]);
    }
    Ok(out)
}

/// How far the effect looks (pixels of the frame it runs on, `k` — the resolution scale) and
/// what its cells and patterns repeat by — for an effect whose pixel depends only on the
/// input that near; `None` — it cannot be run on a piece (it looks at the whole frame, its
/// size, or draws far from what it is given).
pub fn local_reach(e: &EffectInstance, k: f32) -> Option<(u32, u32)> {
    // At another resolution sizes are scaled: patterns need not repeat every `align` then.
    if k != 1.0
        || !e.place.is_identity()
        || !e.pre.is_identity()
        || e.post != gc_core::PostFx::default()
        || !e.objects.is_off()
    {
        return None;
    }
    let cells = local_cells(&e.algo_id)?;
    let effect = crate::registry::get(&e.algo_id)?;
    // Patterns turned or of another size need not repeat every `align` pixels.
    let own = |c: &&gc_core::ControlDef| SHAPING.contains(&c.id);
    let off = |c: &gc_core::ControlDef| {
        e.params
            .0
            .get(c.id)
            .is_some_and(|v| *v != c.default_value())
    };
    if effect.meta().controls.iter().filter(own).any(off) {
        return None;
    }
    let dpi = if effect.meta().features.dpi {
        e.dpi_scale.clamp(1, gc_core::MAX_PIXEL)
    } else {
        1
    };
    // The pixel size the pipeline works in (see `pipeline::prepared`).
    let scale = dpi;
    // The effect's own cells (symbols, blocks) fall from the frame's corner too.
    let own = crate::render::effect_cell(e, 1.0).unwrap_or((1, 1));
    let unit = scale.max(own.0).max(own.1);
    // Patterns repeat within 64 cells. A change can cover part of a cell: the cell it is in
    // is one more of the reach.
    let reach = if unit > 1 { (cells + 1) * unit } else { cells };
    let align = lcm(lcm(64 * scale, own.0.max(1)), own.1.max(1));
    Some((reach, align))
}

fn lcm(a: u32, b: u32) -> u32 {
    let (mut x, mut y) = (a, b);
    while y != 0 {
        (x, y) = (y, x % y);
    }
    a / x.max(1) * b
}

/// The effects that look no further than this many cells (pixels at pixel size 1).
fn local_cells(id: &str) -> Option<u32> {
    LOCAL.iter().find(|(i, _)| *i == id).map(|(_, r)| *r)
}

/// Found by running each effect on a piece and on the whole frame with random settings, and
/// kept only where no setting made it look further (the test `pieces_match_the_whole_frame`
/// checks every one of them). Not here: effects whose reach grows with a setting (dot and
/// line sizes, low-poly, diffusion) and ones that move or look at the whole frame.
const LOCAL: &[(&str, u32)] = &[
    ("palette-snap", 0),
    ("gradient-map", 0),
    ("bayer-matrix", 0),
    ("checkers", 0),
    ("street-grid", 0),
    ("stippling", 0),
    ("edge-hatch", 1),
    // Shapes on 8-pixel cells coloured by the whole cell: 7 pixels past a change.
    ("diamond-grid", 7),
    ("grout-tiles", 7),
    ("circle-grid", 7),
];

/// The settings that change where the patterns and cells of those effects fall.
const SHAPING: &[&str] = &["angle", "patternScale", "cellSize", "lineSpacing"];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::Renderer;
    use gc_core::params::{Control, ParamValue};
    use gc_core::{CellEdges, Document, Layer, LayerKind};

    fn photo(w: u32, h: u32) -> Image {
        Image::from_fn(w, h, |x, y| {
            let n =
                (x.wrapping_mul(73_856_093) ^ y.wrapping_mul(19_349_663)).wrapping_mul(0x5bd1_e995);
            let j = ((n >> 24) & 31) as i32 - 16;
            let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
            let d = ((fx - 0.6).powi(2) + (fy - 0.4).powi(2)).sqrt();
            let v = |b: f32| ((b * 255.0) as i32 + j).clamp(0, 255) as u8;
            image::Rgba([v(fx), v((1.0 - d * 1.6).clamp(0.0, 1.0)), v(fy), 255])
        })
    }

    fn patch(img: &Image, [x0, y0, x1, y1]: Rect) -> Image {
        let mut o = img.clone();
        for y in y0..y1 {
            for x in x0..x1 {
                o.put_pixel(
                    x,
                    y,
                    image::Rgba([(x * 37 % 256) as u8, 250, (y * 11) as u8, 255]),
                );
            }
        }
        o
    }

    fn doc(src: &Image, e: &EffectInstance) -> Document {
        let mut d = Document::new(src.clone());
        d.layers = vec![Layer::new(1, "fx", LayerKind::Effect(Box::new(e.clone())))];
        d.next_id = 2;
        d
    }

    /// Every effect said to look only nearby, with each of its choices and the ends of its
    /// sliders, pixel sizes and cell edges: a stroke (in the middle, at the
    /// edges, in a corner) re-run on a piece gives the very bytes of the whole frame re-run,
    /// and the piece is what was run.
    #[test]
    fn pieces_match_the_whole_frame() {
        // Frames that cells divide and that they do not (a grid centred in the frame shows).
        for (w, h) in [(448, 288), (471, 301)] {
            matches_on(w, h);
        }
    }

    fn matches_on(w: u32, h: u32) {
        let old = photo(w, h);
        let mut rng = 0x2545_f491_4f6c_dd1du64;
        let mut next = move || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };
        for (id, _) in LOCAL {
            let mut pieces = 0;
            let controls = crate::registry::get(id).unwrap().meta().controls;
            // Enough settings that every choice of every dropdown comes up.
            let choices = controls
                .iter()
                .filter_map(|c| match c.control {
                    Control::Dropdown { options, .. } => Some(options.len()),
                    _ => None,
                })
                .max()
                .unwrap_or(1);
            for v in 0..choices.max(8) {
                let mut e = EffectInstance::new(id);
                for c in controls {
                    if SHAPING.contains(&c.id) {
                        // Drawn whole at any other value.
                        let mut e = EffectInstance::new(id);
                        e.params.set(c.id, 7.0);
                        assert!(local_reach(&e, 1.0).is_none(), "{id} {}", c.id);
                        continue;
                    }
                    match c.control {
                        Control::Slider {
                            min, max, default, ..
                        } => {
                            let x = [min, max, default, (min + max) / 2.0][(v + c.id.len()) % 4];
                            e.params.set(c.id, x);
                        }
                        Control::Dial { .. } => {
                            e.params.set(c.id, (next() % 360) as f64);
                        }
                        Control::Toggle { .. } => {
                            e.params.set(c.id, next() % 2 == 0);
                        }
                        Control::Dropdown { options, .. } => {
                            let o = options[v % options.len()].to_string();
                            e.params.set(c.id, ParamValue::Text(o));
                        }
                        _ => {}
                    }
                }
                e.seed = next() % 1000;
                e.phase = [0.0, 0.37, 0.8][v % 3];
                e.dpi_scale = [1, 2, 3, 1, 5][v % 5];
                e.cell_edges = [CellEdges::Cut, CellEdges::Soft, CellEdges::Solid][v % 3];
                assert!(local_reach(&e, 1.0).is_some(), "{id}");
                assert!(local_reach(&e, 1.5).is_none(), "{id}");
                let mut r = Renderer::new(1 << 30);
                r.render(&doc(&old, &e));
                // Strokes at the edges, in a corner and anywhere (their ends fall anywhere in a
                // cell), one after another.
                let mut strokes = vec![[0, h - 18, 30, h], [w - 18, 0, w, 9]];
                for _ in 0..5 {
                    let (x, y) = ((next() % w as u64) as u32, (next() % h as u64) as u32);
                    let (sw, sh) = (1 + next() % 24, 1 + next() % 24);
                    strokes.push([x, y, (x + sw as u32).min(w), (y + sh as u32).min(h)]);
                }
                let mut new = old.clone();
                for s in strokes {
                    new = patch(&new, s);
                    let got = r.render(&doc(&new, &e)).image;
                    let want = Renderer::new(1 << 30).render(&doc(&new, &e)).image;
                    assert!(
                        got.as_raw() == want.as_raw(),
                        "{id} {:?} seed {} phase {} dpi {} {:?} stroke {s:?}",
                        e.params,
                        e.seed,
                        e.phase,
                        e.dpi_scale,
                        e.cell_edges
                    );
                }
                pieces += r.stats().partial_runs;
            }
            // Large pixel sizes align pieces to most of this frame: those run whole.
            assert!(pieces > 0, "{id}: no piece was run");
        }
    }

    #[test]
    fn a_piece_covers_the_change_and_stays_in_the_frame() {
        let (p, o) = piece([100, 50, 110, 60], 3, 64, 300, 200);
        assert_eq!(o, [97, 47, 113, 63]);
        assert_eq!(p, [64, 0, 128, 128]);
        assert_eq!(piece([0, 0, 300, 200], 5, 64, 300, 200).0, [0, 0, 300, 200]);
        let (a, b) = (photo(40, 30), photo(40, 30));
        assert_eq!(changed_rect(&a, &b), None);
        assert_eq!(
            changed_rect(&a, &patch(&b, [5, 7, 9, 8])),
            Some([5, 7, 9, 8])
        );
        assert_eq!(changed_rect(&a, &photo(41, 30)), Some([0, 0, 40, 30]));
    }
}
