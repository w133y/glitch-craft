//! The document model: a source + a layer tree (effects, adjustments, images, groups) with masks.
use crate::anim::{Animation, Motion};
use crate::fx::{Adjustments, BlendMode, PostFx};
use crate::{Image, ParamMap};
use gc_palette::{Palette, find_builtin};
use serde::{Deserialize, Serialize};

pub type LayerId = u64;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DocError {
    #[error("layer {0} not found")]
    NoLayer(LayerId),
    #[error("layer {0} is not a group")]
    NotGroup(LayerId),
    #[error("layer {0} has no mask")]
    NoMask(LayerId),
    #[error("index out of range")]
    BadIndex,
    #[error("the picture has another size")]
    BadSize,
}

/// A layer mask, 8 bits: 255 — the layer is fully visible, 0 — not visible.
/// The pixels are not serialised to JSON (in `.gcraft` they are a separate PNG).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mask {
    pub width: u32,
    pub height: u32,
    #[serde(skip)]
    pub data: crate::Shared<Vec<u8>>,
}

impl Mask {
    pub fn filled(width: u32, height: u32, v: u8) -> Self {
        Self {
            width,
            height,
            data: vec![v; (width * height) as usize].into(),
        }
    }

    /// The value at (x, y); outside the bounds or without data — 255.
    pub fn get(&self, x: u32, y: u32) -> u8 {
        if x < self.width && y < self.height {
            self.data
                .get((y * self.width + x) as usize)
                .copied()
                .unwrap_or(255)
        } else {
            255
        }
    }

    pub fn set(&mut self, x: u32, y: u32, v: u8) {
        if x < self.width && y < self.height {
            self.data[(y * self.width + x) as usize] = v;
        }
    }
}

/// An algorithm instance in a layer with all pipeline settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EffectInstance {
    pub algo_id: String,
    pub params: ParamMap,
    pub palette: Palette,
    /// 2–256.
    pub color_depth: usize,
    /// 1–16.
    pub dpi_scale: u32,
    /// −1…1.
    pub lum_threshold: f32,
    pub seed: u64,
    pub pre: Adjustments,
    pub post: PostFx,
    /// Motion in the animation (boiling, parameter oscillation).
    #[serde(skip_serializing_if = "Motion::is_off")]
    pub motion: Motion,
    /// The animation cycle phase 0…1 for this frame (set by the frame snapshot; in a saved
    /// document — 0).
    #[serde(skip_serializing_if = "is_zero")]
    pub phase: f32,
    /// Particles taken apart into objects (particle effects only).
    #[serde(skip_serializing_if = "crate::Objects::is_off")]
    pub objects: crate::Objects,
    /// Where the effect's result is drawn: moved and scaled about the canvas centre.
    #[serde(skip_serializing_if = "Place::is_identity")]
    pub place: Place,
    /// Cells (pixels of several pixels, blocks, symbols) at the edge of a picture or mask.
    #[serde(skip_serializing_if = "CellEdges::is_cut")]
    pub cell_edges: CellEdges,
}

/// What an effect that draws in cells does with the cells at the edge of a picture or mask.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CellEdges {
    /// Cut along the edge, as any layer is.
    #[default]
    Cut,
    /// Whole cells, covered as much as their most covered spot; the picture's own edge shows
    /// through them.
    Soft,
    /// Whole cells, opaque wherever the picture reaches them at all.
    Solid,
}

impl CellEdges {
    pub fn is_cut(&self) -> bool {
        *self == Self::Cut
    }
}

fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

/// The position of an effect layer's result. `x`, `y` — the shift in fractions of the canvas
/// width and height (so it stays right in previews and enlarged exports), `scale` — about
/// the centre (1 — as is).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Place {
    pub x: f32,
    pub y: f32,
    pub scale: f32,
}

impl Default for Place {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            scale: 1.0,
        }
    }
}

impl Place {
    pub fn is_identity(&self) -> bool {
        *self == Self::default()
    }

    /// How far the shift goes, in widths and heights of the canvas.
    pub const SHIFT: f32 = 100.0;
    /// The scale's ends either way of zero; a negative one turns the result about the centre.
    pub const SCALE: (f32, f32) = (0.01, 100.0);

    /// Finite values within [`Self::SHIFT`] and [`Self::SCALE`].
    pub fn clamp(&mut self) {
        let fin = |v: f32, d: f32| if v.is_finite() { v } else { d };
        self.x = fin(self.x, 0.0).clamp(-Self::SHIFT, Self::SHIFT);
        self.y = fin(self.y, 0.0).clamp(-Self::SHIFT, Self::SHIFT);
        let s = fin(self.scale, 1.0);
        self.scale = s.abs().clamp(Self::SCALE.0, Self::SCALE.1).copysign(s);
    }

    /// Where document point `p` of the unmoved result lands on a `w`×`h` canvas.
    pub fn apply(&self, p: [f32; 2], w: f32, h: f32) -> [f32; 2] {
        let (cx, cy) = (w / 2.0, h / 2.0);
        [
            cx + (p[0] - cx) * self.scale + self.x * w,
            cy + (p[1] - cy) * self.scale + self.y * h,
        ]
    }
}

/// The largest pixel size of an effect ("Pixel size", `EffectInstance::dpi_scale`).
pub const MAX_PIXEL: u32 = 256;

impl Default for EffectInstance {
    fn default() -> Self {
        Self::new("floyd-steinberg")
    }
}

impl EffectInstance {
    pub fn new(algo_id: &str) -> Self {
        Self {
            algo_id: algo_id.into(),
            params: ParamMap::new(),
            palette: find_builtin("1-Bit").expect("built-in").clone(),
            color_depth: 256,
            dpi_scale: 1,
            lum_threshold: 0.0,
            seed: 0,
            pre: Adjustments {
                enabled: false,
                ..Adjustments::default()
            },
            post: PostFx::default(),
            motion: Motion::default(),
            phase: 0.0,
            objects: crate::Objects::default(),
            place: Place::default(),
            cell_edges: CellEdges::Cut,
        }
    }
}

/// A raster layer; the pixels are not serialised to JSON.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ImageLayer {
    #[serde(skip)]
    pub image: crate::Shared<Image>,
    pub x: i32,
    pub y: i32,
    /// The picture's own outline when it is turned or slanted: four corners clockwise from
    /// its top left, in the layer's pixels (relative to `x`, `y`). `None` — the image's rectangle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<[[f32; 2]; 4]>,
    /// Corner rounding 0–1 (of half the shorter side), as for a shape.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub round: f32,
}

impl ImageLayer {
    /// The picture's outline in document pixels: four corners clockwise from its top left.
    pub fn corners(&self) -> [[f32; 2]; 4] {
        let (x, y) = (self.x as f32, self.y as f32);
        match self.frame {
            Some(f) => f.map(|p| [x + p[0], y + p[1]]),
            None => {
                let (w, h) = (self.image.width() as f32, self.image.height() as f32);
                [[x, y], [x + w, y], [x + w, y + h], [x, y + h]]
            }
        }
    }

    /// Set the outline from document-pixel corners (after `image`, `x`, `y` are set). When
    /// they are just the image's rectangle (in any order: a flip or a quarter turn of the
    /// pixels), `None` is stored.
    pub fn set_corners(&mut self, c: [[f32; 2]; 4]) {
        let (x, y) = (self.x as f32, self.y as f32);
        let rel = c.map(|p| [p[0] - x, p[1] - y]);
        let (w, h) = (self.image.width() as f32, self.image.height() as f32);
        let rect = [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]];
        let near =
            |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01;
        let same = rect.iter().all(|&r| rel.iter().any(|&p| near(p, r)));
        let sane = rel.iter().flatten().all(|v| v.is_finite() && v.abs() < 1e7);
        self.frame = (!same && sane).then_some(rel);
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum LayerKind {
    Effect(Box<EffectInstance>),
    Adjustment(Adjustments),
    Image(ImageLayer),
    Group {
        children: Vec<Layer>,
        /// Isolated: the content is rendered on transparency, the effects inside act only on it,
        /// and the result is composited with the group's blend and opacity. Otherwise (the
        /// default, and every older group) the layers inside act on everything below.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        isolated: bool,
    },
    Text(Box<crate::text::TextLayer>),
    /// A pen path with fill / stroke.
    Path(Box<crate::path::PathLayer>),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    pub id: LayerId,
    pub name: String,
    pub kind: LayerKind,
    #[serde(default)]
    pub blend: BlendMode,
    /// 0–1.
    #[serde(default = "one")]
    pub opacity: f32,
    #[serde(default = "yes")]
    pub visible: bool,
    #[serde(default)]
    pub mask: Option<Mask>,
    /// A locked layer is not changed, moved or deleted (visibility can change).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    /// The blend over the picture (centre, size, spread, colour by distance).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub falloff: Option<crate::falloff::Falloff>,
    /// A clipping mask: the layer output is limited by the alpha of the nearest unclipped layer below it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub clip: bool,
    /// Layer style (shadows, glows, stroke…).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<Box<crate::style::LayerStyle>>,
    /// Keyframed position, size, opacity… of a picture, text or shape layer (effect layers
    /// keep theirs in `Motion::tracks`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tracks: Vec<crate::anim::Track>,
    /// Effects and adjustments of a picture (image, text, shape) that act on it alone, bottom
    /// to top; the Layers panel shows them under it. Rendered as an isolated group of the
    /// picture and them (see [`expand_filters`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filters: Vec<Layer>,
    /// The filters act on the whole canvas, empty pixels around the picture included;
    /// otherwise (the default) only where the picture is.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub filters_everywhere: bool,
}

fn one() -> f32 {
    1.0
}
fn yes() -> bool {
    true
}

impl Layer {
    pub fn new(id: LayerId, name: &str, kind: LayerKind) -> Self {
        Self {
            id,
            name: name.into(),
            kind,
            blend: BlendMode::Normal,
            opacity: 1.0,
            visible: true,
            mask: None,
            locked: false,
            falloff: None,
            clip: false,
            style: None,
            tracks: Vec::new(),
            filters: Vec::new(),
            filters_everywhere: false,
        }
    }

    pub fn is_group(&self) -> bool {
        matches!(self.kind, LayerKind::Group { .. })
    }

    /// A picture that can have its own effects ([`Layer::filters`]).
    pub fn takes_filters(&self) -> bool {
        matches!(
            self.kind,
            LayerKind::Image(_) | LayerKind::Text(_) | LayerKind::Path(_)
        )
    }

    /// An effect or adjustment: it can be one of a picture's filters.
    pub fn is_filter(&self) -> bool {
        matches!(self.kind, LayerKind::Effect(_) | LayerKind::Adjustment(_))
    }

    /// The layers nested in this one: a group's children, or a picture's filters (when it has
    /// any — a picture without filters, like an effect, has none).
    pub fn children(&self) -> Option<&Vec<Layer>> {
        match &self.kind {
            LayerKind::Group { children, .. } => Some(children),
            _ if !self.filters.is_empty() => Some(&self.filters),
            _ => None,
        }
    }

    /// The list nested layers go into: a group's children, a picture's filters (even empty).
    pub fn children_mut(&mut self) -> Option<&mut Vec<Layer>> {
        let takes = self.takes_filters();
        match &mut self.kind {
            LayerKind::Group { children, .. } => Some(children),
            _ if takes || !self.filters.is_empty() => Some(&mut self.filters),
            _ => None,
        }
    }

    /// Walk a layer and all nested ones (depth-first, bottom to top).
    pub fn walk<'a>(&'a self, f: &mut dyn FnMut(&'a Layer)) {
        f(self);
        if let Some(ch) = self.children() {
            for l in ch {
                l.walk(f);
            }
        }
    }

    pub fn walk_mut(&mut self, f: &mut dyn FnMut(&mut Layer)) {
        f(self);
        if let Some(ch) = self.children_mut() {
            for l in ch {
                l.walk_mut(f);
            }
        }
    }
}

/// A document. `layers[0]` is the bottom layer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Document {
    pub width: u32,
    pub height: u32,
    #[serde(skip)]
    pub source: crate::Shared<Image>,
    pub layers: Vec<Layer>,
    pub next_id: LayerId,
    /// The animation duration and frame rate.
    #[serde(default, skip_serializing_if = "Animation::is_default")]
    pub anim: Animation,
}

impl Document {
    pub fn new(source: Image) -> Self {
        Self {
            width: source.width(),
            height: source.height(),
            source: source.into(),
            layers: Vec::new(),
            next_id: 1,
            anim: Animation::default(),
        }
    }

    /// A document whose render is the accumulated image right after layer `id` in its list.
    /// A group's input is what is below it, so the nesting levels flatten into one list:
    /// the layers under each parent group, then the siblings under `id`, and `id` itself.
    pub fn upto(&self, id: LayerId) -> Option<Document> {
        self.upto_layers(id).map(|layers| Document {
            width: self.width,
            height: self.height,
            source: self.source.clone(),
            layers,
            next_id: self.next_id,
            anim: self.anim,
        })
    }

    /// The layers of document `upto(id)` (without copying the source).
    pub fn upto_layers(&self, id: LayerId) -> Option<Vec<Layer>> {
        fn go(ls: &[Layer], id: LayerId, out: &mut Vec<Layer>) -> bool {
            for l in ls {
                if l.id == id {
                    out.push(l.clone());
                    return true;
                }
                if !l.is_group() {
                    // A filter's result is the picture with the filters up to it.
                    if let Some(k) = l.filters.iter().position(|f| f.id == id) {
                        let mut p = l.clone();
                        p.filters.truncate(k + 1);
                        out.push(p);
                        return true;
                    }
                } else if let Some(ch) = l.children() {
                    let n = out.len();
                    if go(ch, id, out) {
                        return true;
                    }
                    out.truncate(n);
                }
                out.push(l.clone());
            }
            false
        }
        let mut layers = Vec::new();
        go(&self.layers, id, &mut layers).then_some(layers)
    }

    pub fn alloc_id(&mut self) -> LayerId {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn walk<'a>(&'a self, f: &mut dyn FnMut(&'a Layer)) {
        for l in &self.layers {
            l.walk(f);
        }
    }

    pub fn walk_mut(&mut self, f: &mut dyn FnMut(&mut Layer)) {
        for l in &mut self.layers {
            l.walk_mut(f);
        }
    }

    pub fn find(&self, id: LayerId) -> Option<&Layer> {
        let mut found = None;
        self.walk(&mut |l| {
            if l.id == id && found.is_none() {
                found = Some(l);
            }
        });
        found
    }

    pub fn find_mut(&mut self, id: LayerId) -> Option<&mut Layer> {
        fn go(ls: &mut [Layer], id: LayerId) -> Option<&mut Layer> {
            for l in ls {
                if l.id == id {
                    return Some(l);
                }
                if let Some(ch) = l.children_mut()
                    && let Some(r) = go(ch, id)
                {
                    return Some(r);
                }
            }
            None
        }
        go(&mut self.layers, id)
    }

    /// The parent group (`None` — the root) and the layer's index in it.
    pub fn locate(&self, id: LayerId) -> Option<(Option<LayerId>, usize)> {
        fn go(
            ls: &[Layer],
            parent: Option<LayerId>,
            id: LayerId,
        ) -> Option<(Option<LayerId>, usize)> {
            for (i, l) in ls.iter().enumerate() {
                if l.id == id {
                    return Some((parent, i));
                }
                if let Some(ch) = l.children()
                    && let Some(r) = go(ch, Some(l.id), id)
                {
                    return Some(r);
                }
            }
            None
        }
        go(&self.layers, None, id)
    }

    pub fn siblings_mut(&mut self, parent: Option<LayerId>) -> Result<&mut Vec<Layer>, DocError> {
        match parent {
            None => Ok(&mut self.layers),
            Some(p) => self
                .find_mut(p)
                .ok_or(DocError::NoLayer(p))?
                .children_mut()
                .ok_or(DocError::NotGroup(p)),
        }
    }

    pub fn insert(
        &mut self,
        parent: Option<LayerId>,
        index: usize,
        layer: Layer,
    ) -> Result<(), DocError> {
        let sib = self.siblings_mut(parent)?;
        if index > sib.len() {
            return Err(DocError::BadIndex);
        }
        sib.insert(index, layer);
        Ok(())
    }

    pub fn remove(&mut self, id: LayerId) -> Result<(Option<LayerId>, usize, Layer), DocError> {
        let (parent, index) = self.locate(id).ok_or(DocError::NoLayer(id))?;
        let layer = self.siblings_mut(parent)?.remove(index);
        Ok((parent, index, layer))
    }
}

/// Pictures with filters as what they render as: an isolated group of the picture and its
/// filters, with the picture's id, place in the blend and opacity, mask, style… (the picture
/// inside keeps only its content and position). `None` if no layer here has filters.
pub fn expand_filters(layers: &[Layer]) -> Option<Vec<Layer>> {
    if layers.iter().all(|l| l.filters.is_empty() || l.is_group()) {
        return None;
    }
    Some(
        layers
            .iter()
            .map(|l| {
                if l.filters.is_empty() || l.is_group() {
                    return l.clone();
                }
                let mut pic = Layer::new(FILTERED_PICTURE | l.id, &l.name, l.kind.clone());
                pic.tracks = l.tracks.clone();
                let mut children = Vec::with_capacity(l.filters.len() + 1);
                children.push(pic);
                // Only on the picture: the filters are clipped to it.
                children.extend(l.filters.iter().map(|f| Layer {
                    clip: f.clip || !l.filters_everywhere,
                    ..f.clone()
                }));
                Layer {
                    kind: LayerKind::Group {
                        children,
                        isolated: true,
                    },
                    filters: Vec::new(),
                    tracks: Vec::new(),
                    ..l.clone_shallow()
                }
            })
            .collect(),
    )
}

/// The id bit of the picture inside an expanded picture with filters.
pub const FILTERED_PICTURE: LayerId = 1 << 62;

impl Layer {
    /// The layer without its content (an adjustment) and filters: for building another
    /// layer with its properties.
    fn clone_shallow(&self) -> Layer {
        Layer {
            id: self.id,
            name: self.name.clone(),
            kind: LayerKind::Adjustment(Default::default()),
            blend: self.blend,
            opacity: self.opacity,
            visible: self.visible,
            mask: self.mask.clone(),
            locked: self.locked,
            falloff: self.falloff.clone(),
            clip: self.clip,
            style: self.style.clone(),
            tracks: Vec::new(),
            filters: Vec::new(),
            filters_everywhere: self.filters_everywhere,
        }
    }
}

/// Parse layers one by one: a layer that does not parse is skipped with a warning.
pub fn parse_layers(values: Vec<serde_json::Value>, warnings: &mut Vec<String>) -> Vec<Layer> {
    values
        .into_iter()
        .enumerate()
        .filter_map(|(i, v)| {
            let name = v
                .get("name")
                .and_then(|n| n.as_str())
                .map_or_else(|| format!("#{}", i + 1), |n| format!("'{n}'"));
            serde_json::from_value::<Layer>(v)
                .map_err(|e| warnings.push(format!("layer {name} skipped: {e}")))
                .ok()
        })
        .collect()
}

/// Give new ids to all layers (e.g. for a pasted preset).
pub fn reassign_ids(layers: &mut [Layer], alloc: &mut dyn FnMut() -> LayerId) {
    for l in layers {
        l.walk_mut(&mut |x| x.id = alloc());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pictures_filters_are_clipped_to_it_unless_they_take_the_whole_canvas() {
        let mut pic = Layer::new(
            1,
            "photo",
            LayerKind::Image(ImageLayer {
                image: Image::new(2, 2).into(),
                x: 0,
                y: 0,
                frame: None,
                round: 0.0,
            }),
        );
        pic.filters.push(Layer::new(
            2,
            "fx",
            LayerKind::Effect(Box::new(EffectInstance::new("atkinson"))),
        ));
        let clips = |pic: &Layer| {
            let out = expand_filters(std::slice::from_ref(pic)).expect("expanded");
            let Some(ch) = out[0].children() else {
                panic!("a group")
            };
            ch.iter().map(|l| l.clip).collect::<Vec<_>>()
        };
        assert_eq!(clips(&pic), [false, true]);
        pic.filters_everywhere = true;
        assert_eq!(clips(&pic), [false, false]);
        // An older file without the field: only on the picture.
        let json = serde_json::to_value(Layer {
            filters_everywhere: false,
            ..pic.clone()
        })
        .unwrap();
        assert!(json.get("filters_everywhere").is_none());
        let back: Layer = serde_json::from_value(json).unwrap();
        assert!(!back.filters_everywhere);
    }

    fn doc() -> Document {
        let mut d = Document::new(Image::new(4, 3));
        let a = d.alloc_id();
        let g = d.alloc_id();
        let b = d.alloc_id();
        d.layers.push(Layer::new(
            a,
            "fx",
            LayerKind::Effect(Box::new(EffectInstance::new("atkinson"))),
        ));
        let mut grp = Layer::new(
            g,
            "group",
            LayerKind::Group {
                children: vec![],
                isolated: false,
            },
        );
        grp.children_mut().unwrap().push(Layer::new(
            b,
            "adj",
            LayerKind::Adjustment(Adjustments::default()),
        ));
        grp.mask = Some(Mask::filled(4, 3, 128));
        d.layers.push(grp);
        d
    }

    #[test]
    fn locate_find_insert_remove() {
        let mut d = doc();
        assert_eq!(d.locate(3), Some((Some(2), 0)));
        assert_eq!(d.locate(1), Some((None, 0)));
        assert_eq!(d.find(3).unwrap().name, "adj");
        let before = d.clone();
        let (parent, index, layer) = d.remove(3).unwrap();
        assert!(d.find(3).is_none());
        d.insert(parent, index, layer).unwrap();
        assert_eq!(d, before);
        assert_eq!(
            d.insert(Some(1), 0, before.layers[0].clone()),
            Err(DocError::NotGroup(1))
        );
        assert_eq!(
            d.insert(None, 9, before.layers[0].clone()),
            Err(DocError::BadIndex)
        );
        assert_eq!(d.remove(42).unwrap_err(), DocError::NoLayer(42));
    }

    #[test]
    fn serde_round_trip_without_pixels() {
        let d = doc();
        let json = serde_json::to_string(&d).unwrap();
        let back: Document = serde_json::from_str(&json).unwrap();
        assert_eq!(back.layers.len(), 2);
        assert_eq!(back.next_id, d.next_id);
        // The mask comes back with dimensions but without pixels.
        let m = back.find(2).unwrap().mask.as_ref().unwrap();
        assert_eq!((m.width, m.height, m.data.len()), (4, 3, 0));
        assert_eq!(back.find(1), d.find(1));
    }

    #[test]
    fn parse_layers_skips_broken_ones() {
        let vals: Vec<serde_json::Value> = serde_json::from_str(
            r#"[{"id":1,"name":"ok","kind":{"type":"adjustment"}},
                {"id":2,"name":"bad","kind":{"type":"adjustment","hue":"red"}},
                {"id":3,"name":"x","kind":{"type":"warp-drive"}}]"#,
        )
        .unwrap();
        let mut w = Vec::new();
        let ls = parse_layers(vals, &mut w);
        assert_eq!(ls.len(), 1);
        assert_eq!(w.len(), 2);
        assert!(w[0].contains("'bad'"), "{w:?}");
        let mut d = doc();
        let mut n = 100;
        reassign_ids(&mut d.layers, &mut || {
            n += 1;
            n
        });
        assert_eq!(d.locate(103), Some((Some(102), 0)));
    }

    #[test]
    fn minimal_layer_json_uses_defaults() {
        let l: Layer = serde_json::from_str(
            r#"{"id":7,"name":"x","kind":{"type":"effect","algo_id":"stucki"}}"#,
        )
        .unwrap();
        assert_eq!(l.opacity, 1.0);
        assert!(l.visible);
        assert!(!l.locked);
        // An unlocked layer does not write the field; a locked one writes it and reads it back.
        assert!(!serde_json::to_string(&l).unwrap().contains("locked"));
        let mut lk = l.clone();
        lk.locked = true;
        let back: Layer = serde_json::from_str(&serde_json::to_string(&lk).unwrap()).unwrap();
        assert!(back.locked);
        let LayerKind::Effect(e) = &l.kind else {
            panic!()
        };
        assert_eq!(e.algo_id, "stucki");
        assert_eq!(e.palette.name, "1-Bit");
    }
}
