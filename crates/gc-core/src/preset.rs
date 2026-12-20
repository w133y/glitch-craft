//! Layer or stack presets: `{version, kind: "layer"|"stack", layers}`.
//! Masks are not saved, raster layers are skipped.
use crate::doc::{Layer, LayerKind, parse_layers};
use serde::{Deserialize, Serialize};

pub const VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PresetKind {
    Layer,
    Stack,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Preset {
    pub version: u32,
    pub kind: PresetKind,
    pub layers: Vec<Layer>,
}

#[derive(Debug, thiserror::Error)]
pub enum PresetError {
    #[error("preset: {0}")]
    Json(#[from] serde_json::Error),
    #[error("preset version {0} is newer than supported ({VERSION})")]
    Version(u32),
}

#[derive(Deserialize)]
struct PresetIn {
    #[serde(default)]
    version: u32,
    kind: PresetKind,
    #[serde(default)]
    layers: Vec<serde_json::Value>,
}

fn strip(layers: &[Layer]) -> Vec<Layer> {
    layers
        .iter()
        .filter(|l| !matches!(l.kind, LayerKind::Image(_)))
        .map(|l| {
            let mut c = l.clone();
            c.mask = None;
            if let Some(ch) = c.children_mut() {
                *ch = strip(ch);
            }
            c
        })
        .collect()
}

impl Preset {
    pub fn from_layers(kind: PresetKind, layers: &[Layer]) -> Self {
        Self {
            version: VERSION,
            kind,
            layers: strip(layers),
        }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("preset serializes")
    }

    /// Parsing with warnings: corrupt layers are skipped, the rest is loaded.
    pub fn from_json(s: &str) -> Result<(Self, Vec<String>), PresetError> {
        let p: PresetIn = serde_json::from_str(s)?;
        if p.version > VERSION {
            return Err(PresetError::Version(p.version));
        }
        let mut warnings = Vec::new();
        let layers = strip(&parse_layers(p.layers, &mut warnings));
        Ok((
            Self {
                version: VERSION,
                kind: p.kind,
                layers,
            },
            warnings,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Image;
    use crate::doc::{EffectInstance, ImageLayer, Mask};

    #[test]
    fn round_trip_strips_masks_and_images() {
        let mut fx = Layer::new(
            1,
            "fx",
            LayerKind::Effect(Box::new(EffectInstance::new("burkes"))),
        );
        fx.mask = Some(Mask::filled(2, 2, 0));
        fx.opacity = 0.4;
        let img = Layer::new(
            2,
            "img",
            LayerKind::Image(ImageLayer {
                image: Image::new(1, 1).into(),
                x: 0,
                y: 0,
                frame: None,
                round: 0.0,
            }),
        );
        let grp = Layer::new(
            3,
            "g",
            LayerKind::Group {
                children: vec![img.clone(), fx.clone()],
                isolated: false,
            },
        );
        let p = Preset::from_layers(PresetKind::Stack, &[fx, img, grp]);
        assert_eq!(p.layers.len(), 2);
        assert!(p.layers[0].mask.is_none());
        assert_eq!(p.layers[1].children().unwrap().len(), 1);
        let (back, w) = Preset::from_json(&p.to_json()).unwrap();
        assert!(w.is_empty());
        assert_eq!(back, p);
    }

    #[test]
    fn errors_and_warnings() {
        assert!(Preset::from_json("{").is_err());
        assert!(matches!(
            Preset::from_json(r#"{"version":5,"kind":"layer"}"#),
            Err(PresetError::Version(5))
        ));
        let (p, w) = Preset::from_json(
            r#"{"version":1,"kind":"layer","layers":[{"id":1,"name":"a","kind":{"type":"adjustment"}},{"name":"b"}]}"#,
        )
        .unwrap();
        assert_eq!((p.layers.len(), w.len()), (1, 1));
    }
}
