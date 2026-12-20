//! The `.gcraft` project format is a ZIP: `document.json`, `source.png`, `masks/<id>.png`, `images/<id>.png`.
use crate::Image;
use crate::doc::{Document, Layer, LayerKind, parse_layers};
use image::{GrayImage, ImageFormat};
use serde::{Deserialize, Serialize};
use std::io::{Cursor, Read, Seek, Write};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

pub const VERSION: u32 = 1;

#[derive(Debug, thiserror::Error)]
pub enum ProjectError {
    #[error("not a project archive: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("document.json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("{0}: {1}")]
    Image(String, image::ImageError),
    #[error("project version {0} is newer than supported ({VERSION})")]
    Version(u32),
}

#[derive(Serialize)]
struct DocOut<'a> {
    version: u32,
    width: u32,
    height: u32,
    next_id: u64,
    layers: &'a [Layer],
}

#[derive(Deserialize)]
struct DocIn {
    version: u32,
    width: u32,
    height: u32,
    #[serde(default)]
    next_id: u64,
    #[serde(default)]
    layers: Vec<serde_json::Value>,
}

fn png(img: &image::DynamicImage, name: &str) -> Result<Vec<u8>, ProjectError> {
    let mut buf = Vec::new();
    img.write_to(&mut Cursor::new(&mut buf), ImageFormat::Png)
        .map_err(|e| ProjectError::Image(name.into(), e))?;
    Ok(buf)
}

pub fn save<W: Write + Seek>(doc: &Document, w: W) -> Result<(), ProjectError> {
    let mut files: Vec<(String, Vec<u8>)> = vec![(
        "source.png".into(),
        png(
            &image::DynamicImage::ImageRgba8((*doc.source).clone()),
            "source.png",
        )?,
    )];
    let mut err = None;
    doc.walk(&mut |l| {
        let mut add = |path: String, img: image::DynamicImage| match png(&img, &path) {
            Ok(b) => files.push((path, b)),
            Err(e) => err = Some(e),
        };
        if let Some(m) = &l.mask
            && let Some(g) = GrayImage::from_raw(m.width, m.height, (*m.data).clone())
        {
            add(format!("masks/{}.png", l.id), g.into());
        }
        if let LayerKind::Image(im) = &l.kind {
            add(format!("images/{}.png", l.id), (*im.image).clone().into());
        }
    });
    if let Some(e) = err {
        return Err(e);
    }
    let mut z = ZipWriter::new(w);
    let deflate = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    z.start_file("document.json", deflate)?;
    let json = serde_json::to_vec_pretty(&DocOut {
        version: VERSION,
        width: doc.width,
        height: doc.height,
        next_id: doc.next_id,
        layers: &doc.layers,
    })?;
    z.write_all(&json)?;
    for (path, bytes) in files {
        z.start_file(path, stored)?;
        z.write_all(&bytes)?;
    }
    z.finish()?;
    Ok(())
}

fn read_entry<R: Read + Seek>(z: &mut ZipArchive<R>, name: &str) -> Option<Vec<u8>> {
    let mut f = z.by_name(name).ok()?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).ok()?;
    Some(buf)
}

fn decode(bytes: &[u8]) -> Option<image::DynamicImage> {
    image::load_from_memory_with_format(bytes, ImageFormat::Png).ok()
}

/// Load a project. Damaged layers, masks or images are skipped with a warning.
pub fn load<R: Read + Seek>(r: R) -> Result<(Document, Vec<String>), ProjectError> {
    let mut z = ZipArchive::new(r)?;
    let json = read_entry(&mut z, "document.json").ok_or(zip::result::ZipError::FileNotFound)?;
    let f: DocIn = serde_json::from_slice(&json)?;
    if f.version > VERSION {
        return Err(ProjectError::Version(f.version));
    }
    let mut warnings = Vec::new();
    let source_bytes =
        read_entry(&mut z, "source.png").ok_or(zip::result::ZipError::FileNotFound)?;
    let source: Image = image::load_from_memory_with_format(&source_bytes, ImageFormat::Png)
        .map_err(|e| ProjectError::Image("source.png".into(), e))?
        .to_rgba8();
    if source.dimensions() != (f.width, f.height) {
        warnings.push(format!(
            "document size {}×{} differs from source {}×{}; using source",
            f.width,
            f.height,
            source.width(),
            source.height()
        ));
    }
    let mut doc = Document::new(source);
    doc.layers = parse_layers(f.layers, &mut warnings);
    let (w, h) = (doc.width, doc.height);
    let mut max_id = 0;
    doc.walk_mut(&mut |l| {
        max_id = max_id.max(l.id);
        if l.mask.is_some() {
            let path = format!("masks/{}.png", l.id);
            match read_entry(&mut z, &path)
                .and_then(|b| decode(&b))
                .map(|i| i.to_luma8())
            {
                Some(g) if g.dimensions() == (w, h) => {
                    let m = l.mask.as_mut().expect("checked");
                    (m.width, m.height, m.data) = (w, h, g.into_raw().into());
                }
                _ => {
                    warnings.push(format!(
                        "layer '{}': mask missing or wrong size, removed",
                        l.name
                    ));
                    l.mask = None;
                }
            }
        }
        if let LayerKind::Image(im) = &mut l.kind {
            let path = format!("images/{}.png", l.id);
            match read_entry(&mut z, &path).and_then(|b| decode(&b)) {
                Some(img) => im.image = img.to_rgba8().into(),
                None => warnings.push(format!("layer '{}': image missing", l.name)),
            }
        }
    });
    doc.next_id = f.next_id.max(max_id + 1);
    Ok((doc, warnings))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::{EffectInstance, ImageLayer, Mask};
    use crate::fx::{Adjustments, BlendMode};
    use image::Rgba;

    pub(crate) fn sample() -> Document {
        let src = Image::from_fn(20, 10, |x, y| Rgba([x as u8 * 12, y as u8 * 25, 99, 255]));
        let mut d = Document::new(src);
        let mut fx = Layer::new(
            1,
            "fx",
            LayerKind::Effect(Box::new(EffectInstance::new("stucki"))),
        );
        fx.blend = BlendMode::Multiply;
        let mut m = Mask::filled(20, 10, 200);
        m.set(3, 4, 7);
        fx.mask = Some(m);
        let img = Image::from_pixel(5, 3, Rgba([1, 2, 3, 128]));
        let pic = Layer::new(
            3,
            "pic",
            LayerKind::Image(ImageLayer {
                image: img.into(),
                x: -2,
                y: 4,
                frame: None,
                round: 0.0,
            }),
        );
        let adj = Layer::new(4, "adj", LayerKind::Adjustment(Adjustments::default()));
        let mut grp = Layer::new(
            2,
            "grp",
            LayerKind::Group {
                children: vec![pic, adj],
                isolated: false,
            },
        );
        grp.mask = Some(Mask::filled(20, 10, 50));
        d.layers = vec![fx, grp];
        d.next_id = 5;
        d
    }

    fn save_bytes(d: &Document) -> Vec<u8> {
        let mut buf = Cursor::new(Vec::new());
        save(d, &mut buf).unwrap();
        buf.into_inner()
    }

    #[test]
    fn round_trip_is_lossless() {
        let d = sample();
        let (back, warnings) = load(Cursor::new(save_bytes(&d))).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(back, d);
    }

    #[test]
    fn broken_parts_become_warnings() {
        let d = sample();
        let bytes = save_bytes(&d);
        // Repack the archive without a mask and with a damaged layer.
        let mut src = ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut out = ZipWriter::new(Cursor::new(Vec::new()));
        for i in 0..src.len() {
            let mut f = src.by_index(i).unwrap();
            let name = f.name().unwrap().to_string();
            let mut data = Vec::new();
            f.read_to_end(&mut data).unwrap();
            if name == "masks/2.png" {
                continue;
            }
            if name == "document.json" {
                data = String::from_utf8(data)
                    .unwrap()
                    .replace("\"stucki\"", "42")
                    .into_bytes();
            }
            out.start_file(name, SimpleFileOptions::default()).unwrap();
            out.write_all(&data).unwrap();
        }
        let bytes = out.finish().unwrap().into_inner();
        let (back, warnings) = load(Cursor::new(bytes)).unwrap();
        assert_eq!(back.layers.len(), 1, "broken effect layer skipped");
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert!(back.find(2).unwrap().mask.is_none(), "missing mask removed");
        assert!(back.find(3).is_some());
    }

    #[test]
    fn rejects_newer_version_and_garbage() {
        assert!(matches!(
            load(Cursor::new(b"not a zip".to_vec())),
            Err(ProjectError::Zip(_))
        ));
        let mut out = ZipWriter::new(Cursor::new(Vec::new()));
        out.start_file("document.json", SimpleFileOptions::default())
            .unwrap();
        out.write_all(br#"{"version":99,"width":1,"height":1}"#)
            .unwrap();
        let bytes = out.finish().unwrap().into_inner();
        assert!(matches!(
            load(Cursor::new(bytes)),
            Err(ProjectError::Version(99))
        ));
    }
}
