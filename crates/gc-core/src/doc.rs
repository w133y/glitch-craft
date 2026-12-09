//! Модель документа: джерело + дерево шарів (ефекти, корекції, зображення, групи) з масками.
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
}

/// Маска шару, 8 біт: 255 — шар видно повністю, 0 — не видно.
/// Пікселі не серіалізуються в JSON (у `.gcraft` вони лежать окремим PNG).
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

    /// Значення в (x, y); за межами або без даних — 255.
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

/// Екземпляр алгоритму в шарі з усіма налаштуваннями пайплайна.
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
    /// Рух у анімації (кипіння, коливання параметрів).
    #[serde(skip_serializing_if = "Motion::is_off")]
    pub motion: Motion,
    /// Фаза циклу анімації 0…1 для цього кадру (ставить знімок кадру; у збереженому
    /// документі — 0).
    #[serde(skip_serializing_if = "is_zero")]
    pub phase: f32,
}

fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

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
        }
    }
}

/// Растровий шар; пікселі не серіалізуються в JSON.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ImageLayer {
    #[serde(skip)]
    pub image: crate::Shared<Image>,
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum LayerKind {
    Effect(Box<EffectInstance>),
    Adjustment(Adjustments),
    Image(ImageLayer),
    Group {
        children: Vec<Layer>,
    },
    Text(Box<crate::text::TextLayer>),
    /// Контур пера із заливкою / обведенням.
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
    /// Заблокований шар не змінюється, не переміщується й не видаляється (видимість — можна).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    /// Розподіл по картинці (центр, розмір, розсіяння, колір за відстанню).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub falloff: Option<crate::falloff::Falloff>,
    /// Обтравочна маска: вихід шару обмежено альфою найближчого необтравленого шару під ним.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub clip: bool,
    /// Стиль шару (тіні, світіння, обведення…).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<Box<crate::style::LayerStyle>>,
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
        }
    }

    pub fn children(&self) -> Option<&Vec<Layer>> {
        match &self.kind {
            LayerKind::Group { children } => Some(children),
            _ => None,
        }
    }

    pub fn children_mut(&mut self) -> Option<&mut Vec<Layer>> {
        match &mut self.kind {
            LayerKind::Group { children } => Some(children),
            _ => None,
        }
    }

    /// Обхід шару і всіх вкладених (у глибину, знизу вгору).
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

/// Документ. `layers[0]` — найнижчий шар.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Document {
    pub width: u32,
    pub height: u32,
    #[serde(skip)]
    pub source: crate::Shared<Image>,
    pub layers: Vec<Layer>,
    pub next_id: LayerId,
    /// Тривалість і частота кадрів анімації.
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

    /// Документ, чий рендер — накопичене зображення одразу після шару `id` у його списку.
    /// Вхід групи — те, що під нею, тож рівні вкладеності зводяться в один список:
    /// шари під кожною батьківською групою, далі сусіди під `id` і сам `id`.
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

    /// Шари документа `upto(id)` (без копіювання джерела).
    pub fn upto_layers(&self, id: LayerId) -> Option<Vec<Layer>> {
        fn go(ls: &[Layer], id: LayerId, out: &mut Vec<Layer>) -> bool {
            for l in ls {
                if l.id == id {
                    out.push(l.clone());
                    return true;
                }
                if let Some(ch) = l.children() {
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

    /// Батьківська група (`None` — корінь) і індекс шару в ній.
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

/// Розібрати шари по одному: шар, що не парситься, пропускається з попередженням.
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

/// Видати нові id усім шарам (напр. для вставленого пресета).
pub fn reassign_ids(layers: &mut [Layer], alloc: &mut dyn FnMut() -> LayerId) {
    for l in layers {
        l.walk_mut(&mut |x| x.id = alloc());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let mut grp = Layer::new(g, "group", LayerKind::Group { children: vec![] });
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
        // Маска повертається з розмірами, але без пікселів.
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
        // Незаблокований шар не пише поле; заблокований — пише й читає назад.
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
