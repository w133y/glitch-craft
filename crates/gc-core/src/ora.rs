//! OpenRaster (.ora): the open layered format of Krita, MyPaint, GIMP and PhotoCraft.
//!
//! A ZIP holding `mimetype` (stored first, uncompressed), `stack.xml` (the layer tree, top
//! layer first), a PNG per layer, `mergedimage.png` (the flattened picture) and
//! `Thumbnails/thumbnail.png`. Pixel layers become picture layers with their groups, blend
//! modes, opacity and visibility.
use crate::{BlendMode, Document, Image, ImageLayer, Layer, LayerKind};
use std::io::{Read, Seek, Write};

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct OraError(String);

fn err<T>(m: impl Into<String>) -> Result<T, OraError> {
    Err(OraError(m.into()))
}

pub const MIMETYPE: &str = "image/openraster";
/// The biggest side accepted (as for any picture opened in the app).
const MAX_SIDE: u32 = 30_000;
/// The most layers read from one file.
const MAX_LAYERS: usize = 2_000;

/// An .ora file by its extension.
pub fn is_ora_path(p: &std::path::Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("ora"))
}

/// The OpenRaster name of a blend mode (`composite-op`).
pub fn op_name(b: BlendMode) -> &'static str {
    match b {
        BlendMode::Normal => "svg:src-over",
        BlendMode::Multiply => "svg:multiply",
        BlendMode::Screen => "svg:screen",
        BlendMode::Overlay => "svg:overlay",
        BlendMode::Darken => "svg:darken",
        BlendMode::Lighten => "svg:lighten",
        BlendMode::ColorDodge => "svg:color-dodge",
        BlendMode::ColorBurn => "svg:color-burn",
        BlendMode::HardLight => "svg:hard-light",
        BlendMode::SoftLight => "svg:soft-light",
        BlendMode::Difference => "svg:difference",
        // Not in the OpenRaster list, but written and read by the programs that have it.
        BlendMode::Exclusion => "svg:exclusion",
        BlendMode::Hue => "svg:hue",
        BlendMode::Saturation => "svg:saturation",
        BlendMode::Color => "svg:color",
        BlendMode::Luminosity => "svg:luminosity",
    }
}

fn op_mode(s: &str) -> Option<BlendMode> {
    BlendMode::ALL.into_iter().find(|b| op_name(*b) == s)
}

/// Read an OpenRaster document from a file.
pub fn open(p: &std::path::Path) -> Result<(Document, Vec<String>), OraError> {
    let f = std::fs::File::open(p).map_err(|e| OraError(e.to_string()))?;
    load(std::io::BufReader::new(f))
}

struct Reader<R: Read + Seek> {
    zip: zip::ZipArchive<R>,
    doc: Document,
    warnings: Vec<String>,
    layers: usize,
}

impl<R: Read + Seek> Reader<R> {
    fn png(&mut self, name: &str) -> Result<Image, String> {
        let mut f = self
            .zip
            .by_name(name.trim_start_matches('/'))
            .map_err(|_| format!("no {name} in the file"))?;
        let mut bytes = Vec::new();
        // A picture's PNG cannot sensibly be larger than this.
        (&mut f)
            .take(1 << 30)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        let mut r = image::ImageReader::new(std::io::Cursor::new(bytes));
        r.set_format(image::ImageFormat::Png);
        let img = r.decode().map_err(|e| e.to_string())?;
        if img.width() > MAX_SIDE || img.height() > MAX_SIDE {
            return Err(format!("{name} is too large"));
        }
        Ok(img.to_rgba8())
    }

    /// The children of a `<stack>`, bottom first (the file lists the top one first).
    fn stack(&mut self, node: roxmltree::Node, depth: usize) -> Vec<Layer> {
        let mut out = Vec::new();
        if depth > 64 {
            self.warnings
                .push("groups nested too deep were left out".into());
            return out;
        }
        for c in node.children().filter(roxmltree::Node::is_element) {
            if self.layers >= MAX_LAYERS {
                self.warnings
                    .push(format!("only the first {MAX_LAYERS} layers were read"));
                break;
            }
            let name = c.attribute("name").unwrap_or("").to_string();
            let kind = match c.tag_name().name() {
                "stack" => {
                    let children = self.stack(c, depth + 1);
                    LayerKind::Group {
                        children,
                        isolated: c.attribute("isolation") == Some("isolate"),
                    }
                }
                "layer" => {
                    let Some(src) = c.attribute("src") else {
                        continue;
                    };
                    if !src.to_ascii_lowercase().ends_with(".png") {
                        self.warnings
                            .push(format!("«{name}»: {src} is not a PNG, left out"));
                        continue;
                    }
                    match self.png(src) {
                        Ok(img) => LayerKind::Image(ImageLayer {
                            image: img.into(),
                            x: num(c, "x") as i32,
                            y: num(c, "y") as i32,
                            frame: None,
                            round: 0.0,
                        }),
                        Err(e) => {
                            self.warnings.push(format!("«{name}»: {e}"));
                            continue;
                        }
                    }
                }
                // Text and other non-pixel elements of newer versions.
                other => {
                    self.warnings
                        .push(format!("a <{other}> element was left out"));
                    continue;
                }
            };
            self.layers += 1;
            let id = self.doc.alloc_id();
            let mut l = Layer::new(id, &name, kind);
            l.opacity = c
                .attribute("opacity")
                .and_then(|v| v.trim().parse::<f32>().ok())
                .filter(|v| v.is_finite())
                .map_or(1.0, |v| v.clamp(0.0, 1.0));
            l.visible = c.attribute("visibility") != Some("hidden");
            if let Some(op) = c.attribute("composite-op") {
                l.blend = op_mode(op).unwrap_or_else(|| {
                    self.warnings
                        .push(format!("«{name}»: blend mode “{op}” → Normal"));
                    BlendMode::Normal
                });
            }
            out.push(l);
        }
        out.reverse();
        out
    }
}

fn num(n: roxmltree::Node, k: &str) -> f64 {
    n.attribute(k)
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite())
        .map_or(0.0, |v| v.clamp(-1e6, 1e6))
}

/// Read an OpenRaster document.
pub fn load<R: Read + Seek>(r: R) -> Result<(Document, Vec<String>), OraError> {
    let mut zip = zip::ZipArchive::new(r).map_err(|e| OraError(e.to_string()))?;
    if let Ok(mut m) = zip.by_name("mimetype") {
        let mut s = String::new();
        let _ = (&mut m).take(64).read_to_string(&mut s);
        if s.trim() != MIMETYPE {
            return err(format!("not an OpenRaster file ({})", s.trim()));
        }
    }
    let xml = {
        let mut f = zip
            .by_name("stack.xml")
            .map_err(|_| OraError("no stack.xml: not an OpenRaster file".into()))?;
        let mut s = String::new();
        (&mut f)
            .take(32 << 20)
            .read_to_string(&mut s)
            .map_err(|e| OraError(e.to_string()))?;
        s
    };
    let tree = roxmltree::Document::parse(&xml).map_err(|e| OraError(e.to_string()))?;
    let image = tree.root_element();
    if image.tag_name().name() != "image" {
        return err("stack.xml has no <image>");
    }
    let (w, h) = (num(image, "w") as u32, num(image, "h") as u32);
    if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE {
        return err(format!("unsupported picture size {w}×{h}"));
    }
    let mut rd = Reader {
        zip,
        doc: Document::new(Image::new(w, h)),
        warnings: Vec::new(),
        layers: 0,
    };
    let top = image
        .children()
        .find(|c| c.tag_name().name() == "stack")
        .ok_or_else(|| OraError("stack.xml has no layers".into()))?;
    let layers = rd.stack(top, 0);
    let mut doc = rd.doc;
    doc.layers = layers;
    if doc.layers.is_empty() {
        // Nothing readable: the flattened picture, if there is one.
        let mut rd2 = Reader {
            zip: rd.zip,
            doc: Document::new(Image::new(w, h)),
            warnings: Vec::new(),
            layers: 0,
        };
        let merged = rd2
            .png("mergedimage.png")
            .map_err(|_| OraError("the file has no layers that can be read".into()))?;
        return Ok((Document::new(merged), rd.warnings));
    }
    Ok((doc, rd.warnings))
}

/// A layer or a group to write.
pub enum Node {
    Layer {
        name: String,
        image: Image,
        x: i32,
        y: i32,
        opacity: f32,
        visible: bool,
        blend: BlendMode,
    },
    Stack {
        name: String,
        opacity: f32,
        visible: bool,
        blend: BlendMode,
        isolated: bool,
        /// Bottom first.
        children: Vec<Node>,
    },
}

fn esc(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '&' => "&amp;".into(),
            '<' => "&lt;".into(),
            '>' => "&gt;".into(),
            '"' => "&quot;".into(),
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => " ".into(),
            c => c.to_string(),
        })
        .collect()
}

fn png_bytes(img: &Image) -> Result<Vec<u8>, OraError> {
    let mut v = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut v), image::ImageFormat::Png)
        .map_err(|e| OraError(e.to_string()))?;
    Ok(v)
}

/// Write an OpenRaster file: `nodes` bottom first, `merged` — the flattened picture.
pub fn write<W: Write + Seek>(out: W, nodes: &[Node], merged: &Image) -> Result<(), OraError> {
    let e = |e: zip::result::ZipError| OraError(e.to_string());
    let io = |e: std::io::Error| OraError(e.to_string());
    let mut z = zip::ZipWriter::new(out);
    let stored =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    // PNGs are compressed already.
    z.start_file("mimetype", stored).map_err(e)?;
    z.write_all(MIMETYPE.as_bytes()).map_err(io)?;
    let mut xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<image version=\"0.0.6\" w=\"{}\" h=\"{}\">\n",
        merged.width(),
        merged.height()
    );
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    fn walk(
        nodes: &[Node],
        depth: usize,
        xml: &mut String,
        files: &mut Vec<(String, Vec<u8>)>,
    ) -> Result<(), OraError> {
        let pad = "  ".repeat(depth);
        for n in nodes.iter().rev() {
            match n {
                Node::Layer {
                    name,
                    image,
                    x,
                    y,
                    opacity,
                    visible,
                    blend,
                } => {
                    let src = format!("data/layer{}.png", files.len());
                    xml.push_str(&format!(
                        "{pad}<layer name=\"{}\" src=\"{src}\" x=\"{x}\" y=\"{y}\" opacity=\"{:.3}\" visibility=\"{}\" composite-op=\"{}\"/>\n",
                        esc(name),
                        opacity.clamp(0.0, 1.0),
                        if *visible { "visible" } else { "hidden" },
                        op_name(*blend),
                    ));
                    files.push((src, png_bytes(image)?));
                }
                Node::Stack {
                    name,
                    opacity,
                    visible,
                    blend,
                    isolated,
                    children,
                } => {
                    xml.push_str(&format!(
                        "{pad}<stack name=\"{}\" opacity=\"{:.3}\" visibility=\"{}\" composite-op=\"{}\" isolation=\"{}\">\n",
                        esc(name),
                        opacity.clamp(0.0, 1.0),
                        if *visible { "visible" } else { "hidden" },
                        op_name(*blend),
                        if *isolated { "isolate" } else { "auto" },
                    ));
                    walk(children, depth + 1, xml, files)?;
                    xml.push_str(&format!("{pad}</stack>\n"));
                }
            }
        }
        Ok(())
    }
    xml.push_str("  <stack>\n");
    walk(nodes, 2, &mut xml, &mut files)?;
    xml.push_str("  </stack>\n</image>\n");
    let deflate = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .large_file(true);
    z.start_file("stack.xml", deflate).map_err(e)?;
    z.write_all(xml.as_bytes()).map_err(io)?;
    for (name, bytes) in files {
        z.start_file(name, stored.large_file(true)).map_err(e)?;
        z.write_all(&bytes).map_err(io)?;
    }
    z.start_file("mergedimage.png", stored.large_file(true))
        .map_err(e)?;
    z.write_all(&png_bytes(merged)?).map_err(io)?;
    let k = 256.0 / merged.width().max(merged.height()) as f32;
    let thumb = if k < 1.0 {
        image::imageops::thumbnail(
            merged,
            ((merged.width() as f32 * k).round() as u32).max(1),
            ((merged.height() as f32 * k).round() as u32).max(1),
        )
    } else {
        merged.clone()
    };
    z.start_file("Thumbnails/thumbnail.png", stored)
        .map_err(e)?;
    z.write_all(&png_bytes(&thumb)?).map_err(io)?;
    z.finish().map_err(e)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, c: [u8; 4]) -> Image {
        Image::from_pixel(w, h, image::Rgba(c))
    }

    fn sample() -> Vec<Node> {
        vec![
            Node::Layer {
                name: "Paper".into(),
                image: solid(8, 6, [240, 230, 210, 255]),
                x: 0,
                y: 0,
                opacity: 1.0,
                visible: true,
                blend: BlendMode::Normal,
            },
            Node::Stack {
                name: "Ink & <dots>".into(),
                opacity: 0.5,
                visible: true,
                blend: BlendMode::Multiply,
                isolated: true,
                children: vec![
                    Node::Layer {
                        name: "Dot".into(),
                        image: solid(2, 3, [200, 0, 0, 255]),
                        x: 1,
                        y: 2,
                        opacity: 0.75,
                        visible: true,
                        blend: BlendMode::Exclusion,
                    },
                    Node::Layer {
                        name: "Off".into(),
                        image: solid(1, 1, [0, 0, 255, 255]),
                        x: -3,
                        y: 4,
                        opacity: 1.0,
                        visible: false,
                        blend: BlendMode::Screen,
                    },
                ],
            },
        ]
    }

    #[test]
    fn written_files_read_back_with_their_layers() {
        let mut buf = std::io::Cursor::new(Vec::new());
        write(&mut buf, &sample(), &solid(8, 6, [1, 2, 3, 255])).unwrap();
        // The mimetype comes first and is stored: readers check it at a fixed offset.
        let bytes = buf.into_inner();
        assert_eq!(&bytes[30..38], b"mimetype");
        assert_eq!(&bytes[38..38 + MIMETYPE.len()], MIMETYPE.as_bytes());
        let (doc, warnings) = load(std::io::Cursor::new(&bytes)).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!((doc.width, doc.height), (8, 6));
        assert_eq!(doc.layers.len(), 2);
        assert_eq!(doc.layers[0].name, "Paper", "the bottom layer first");
        let g = &doc.layers[1];
        assert_eq!(g.name, "Ink & <dots>");
        assert_eq!((g.blend, g.opacity), (BlendMode::Multiply, 0.5));
        let LayerKind::Group { children, isolated } = &g.kind else {
            panic!("a group")
        };
        assert!(isolated);
        assert_eq!(children[0].name, "Dot");
        assert_eq!(children[0].blend, BlendMode::Exclusion);
        assert_eq!(children[0].opacity, 0.75);
        assert!(!children[1].visible);
        let LayerKind::Image(dot) = &children[0].kind else {
            panic!("pixels")
        };
        assert_eq!(
            (dot.x, dot.y, dot.image.width(), dot.image.height()),
            (1, 2, 2, 3)
        );
        assert_eq!(dot.image.get_pixel(0, 0).0, [200, 0, 0, 255]);
        let LayerKind::Image(off) = &children[1].kind else {
            panic!("pixels")
        };
        assert_eq!((off.x, off.y), (-3, 4));
        // Ids are unique.
        let mut ids = Vec::new();
        for l in &doc.layers {
            l.walk(&mut |x| ids.push(x.id));
        }
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 4);
    }

    /// A file as other programs write it: compressed mimetype absent, attributes missing,
    /// an unknown mode, a missing PNG.
    #[test]
    fn files_from_other_programs() {
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut buf);
            let o = zip::write::SimpleFileOptions::default();
            z.start_file("stack.xml", o).unwrap();
            z.write_all(
                br#"<image w="4" h="4"><stack>
                    <layer src="data/a.png" composite-op="krita:grain-merge" name="A"/>
                    <layer src="data/missing.png" name="B"/>
                    <text name="T"/>
                    <layer src="data/c.png"/>
                </stack></image>"#,
            )
            .unwrap();
            for f in ["data/a.png", "data/c.png"] {
                z.start_file(f, o).unwrap();
                z.write_all(&png_bytes(&solid(4, 4, [9, 9, 9, 255])).unwrap())
                    .unwrap();
            }
            z.finish().unwrap();
        }
        let (doc, warnings) = load(std::io::Cursor::new(buf.into_inner())).unwrap();
        assert_eq!(doc.layers.len(), 2);
        assert_eq!(doc.layers[1].name, "A");
        assert_eq!(doc.layers[1].blend, BlendMode::Normal);
        assert_eq!(warnings.len(), 3, "{warnings:?}");
        // Not OpenRaster at all.
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut buf);
            let o = zip::write::SimpleFileOptions::default();
            z.start_file("mimetype", o).unwrap();
            z.write_all(b"application/zip").unwrap();
            z.finish().unwrap();
        }
        assert!(load(std::io::Cursor::new(buf.into_inner())).is_err());
        assert!(load(std::io::Cursor::new(b"PK nonsense".to_vec())).is_err());
    }
}
