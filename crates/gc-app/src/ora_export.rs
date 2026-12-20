//! A document as OpenRaster layers, for other painting programs (Krita, GIMP, MyPaint,
//! PhotoCraft…).
//!
//! The photo becomes the bottom «Background» layer. Pictures, text and shapes are written
//! each on its own (cropped to what they cover), with their blend mode, opacity and
//! visibility, and groups of them as groups. What other programs cannot redo — effect and
//! adjustment layers, clipped layers and the groups holding them — is written as the
//! finished picture up to that layer, named “… (baked)”.
use gc_core::ora::Node;
use gc_core::{BlendMode, Document, Image, Layer, LayerKind};

/// The layers to write and the flattened picture.
pub struct Layers {
    pub nodes: Vec<Node>,
    pub merged: Image,
    /// How many layers were written as finished pictures.
    pub baked: usize,
}

/// Something only this program can draw: written as the picture so far.
fn needs_bake(l: &Layer) -> bool {
    match &l.kind {
        LayerKind::Effect(_) | LayerKind::Adjustment(_) => true,
        LayerKind::Group { children, .. } => l.clip || children.iter().any(needs_bake),
        LayerKind::Image(_) | LayerKind::Text(_) | LayerKind::Path(_) => l.clip,
    }
}

/// The part of `img` that is not transparent, and where it lies.
fn crop(img: &Image) -> Option<(Image, i32, i32)> {
    let (w, h) = img.dimensions();
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for (x, y, p) in img.enumerate_pixels() {
        if p[3] > 0 {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x + 1);
            y1 = y1.max(y + 1);
        }
    }
    if x0 >= x1 {
        return None;
    }
    let part = image::imageops::crop_imm(img, x0, y0, x1 - x0, y1 - y0).to_image();
    Some((part, x0 as i32, y0 as i32))
}

struct Ctx<'a> {
    doc: &'a Document,
    render: &'a mut dyn FnMut(&Document) -> Image,
    baked: usize,
}

impl Ctx<'_> {
    /// A layer alone on transparency, as it is drawn (with its mask, style and own effects).
    fn alone(&mut self, l: &Layer) -> Option<(Image, i32, i32)> {
        let mut d = self.doc.clone();
        d.source = Image::new(d.width, d.height).into();
        let mut l = l.clone();
        l.blend = BlendMode::Normal;
        l.opacity = 1.0;
        l.visible = true;
        d.layers = vec![l];
        crop(&(self.render)(&d))
    }

    /// The finished picture up to and including the top-level layer `l`.
    fn bake(&mut self, l: &Layer) -> Option<Node> {
        let mut d = self.doc.clone();
        let mut upto = d.upto_layers(l.id)?;
        if let Some(last) = upto.last_mut() {
            // A hidden layer is written hidden, with its look, to be turned on later.
            last.visible = true;
        }
        d.layers = upto;
        self.baked += 1;
        Some(Node::Layer {
            name: format!("{} (baked)", l.name),
            image: (self.render)(&d),
            x: 0,
            y: 0,
            opacity: 1.0,
            visible: l.visible,
            blend: BlendMode::Normal,
        })
    }

    fn nodes(&mut self, layers: &[Layer], top: bool) -> Vec<Node> {
        let mut out = Vec::new();
        for l in layers {
            if top && needs_bake(l) {
                out.extend(self.bake(l));
                continue;
            }
            match &l.kind {
                LayerKind::Group { children, isolated } => out.push(Node::Stack {
                    name: l.name.clone(),
                    opacity: l.opacity,
                    visible: l.visible,
                    blend: l.blend,
                    isolated: *isolated,
                    children: self.nodes(children, false),
                }),
                _ => {
                    // An empty picture (all transparent) has nothing to write.
                    if let Some((image, x, y)) = self.alone(l) {
                        out.push(Node::Layer {
                            name: l.name.clone(),
                            image,
                            x,
                            y,
                            opacity: l.opacity,
                            visible: l.visible,
                            blend: l.blend,
                        });
                    }
                }
            }
        }
        out
    }
}

/// `doc` (the frame to write) as OpenRaster layers, drawn by `render`.
pub fn layers(doc: &Document, render: &mut dyn FnMut(&Document) -> Image) -> Layers {
    let merged = render(doc);
    let mut cx = Ctx {
        doc,
        render,
        baked: 0,
    };
    let mut nodes = vec![Node::Layer {
        name: "Background".into(),
        image: (*doc.source).clone(),
        x: 0,
        y: 0,
        opacity: 1.0,
        visible: true,
        blend: BlendMode::Normal,
    }];
    nodes.extend(cx.nodes(&doc.layers, true));
    Layers {
        nodes,
        merged,
        baked: cx.baked,
    }
}

/// Write `doc` as an OpenRaster file; the number of baked layers.
pub fn write(
    doc: &Document,
    out: &std::path::Path,
    render: &mut dyn FnMut(&Document) -> Image,
) -> Result<usize, String> {
    let l = layers(doc, render);
    // Written beside and moved over, so a failed write leaves the old file whole.
    let tmp = out.with_extension("ora.part");
    let res = (|| {
        let f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
        gc_core::ora::write(std::io::BufWriter::new(f), &l.nodes, &l.merged)
            .map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, out).map_err(|e| e.to_string())
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res.map(|()| l.baked)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gc_core::{ImageLayer, Layer};

    fn render(d: &Document) -> Image {
        (*gc_algos::Renderer::new(64 << 20).render(d).image).clone()
    }

    fn picture(doc: &mut Document, name: &str, w: u32, h: u32, x: i32, y: i32) -> Layer {
        let img = Image::from_pixel(w, h, image::Rgba([200, 40, 40, 255]));
        Layer::new(
            doc.alloc_id(),
            name,
            LayerKind::Image(ImageLayer {
                image: img.into(),
                x,
                y,
                frame: None,
                round: 0.0,
            }),
        )
    }

    #[test]
    fn pictures_stay_layers_and_effects_are_baked() {
        let mut doc = Document::new(Image::from_pixel(32, 24, image::Rgba([20, 30, 40, 255])));
        let mut a = picture(&mut doc, "Sticker", 6, 4, 5, 7);
        a.blend = BlendMode::Screen;
        a.opacity = 0.6;
        let b = picture(&mut doc, "Inner", 3, 3, 1, 1);
        let mut c = picture(&mut doc, "Hidden", 2, 2, 20, 20);
        c.visible = false;
        let gid = doc.alloc_id();
        let group = Layer::new(
            gid,
            "Group",
            LayerKind::Group {
                children: vec![b, c],
                isolated: true,
            },
        );
        let adj = Layer::new(
            doc.alloc_id(),
            "Darker",
            LayerKind::Adjustment(gc_core::Adjustments {
                enabled: true,
                brightness: 60.0,
                ..Default::default()
            }),
        );
        doc.layers = vec![a, group, adj];
        let mut r = render;
        let l = layers(&doc, &mut r);
        assert_eq!(l.baked, 1);
        assert_eq!(l.nodes.len(), 4, "background, sticker, group, baked");
        let Node::Layer { name, image, .. } = &l.nodes[0] else {
            panic!()
        };
        assert_eq!((name.as_str(), image.width()), ("Background", 32));
        let Node::Layer {
            image,
            x,
            y,
            opacity,
            blend,
            ..
        } = &l.nodes[1]
        else {
            panic!()
        };
        assert_eq!((image.width(), image.height(), *x, *y), (6, 4, 5, 7));
        assert_eq!((*opacity, *blend), (0.6, BlendMode::Screen));
        // Drawn as itself, not with its blend mode.
        assert_eq!(image.get_pixel(0, 0).0, [200, 40, 40, 255]);
        let Node::Stack {
            children, isolated, ..
        } = &l.nodes[2]
        else {
            panic!()
        };
        assert!(isolated);
        assert_eq!(children.len(), 2);
        let Node::Layer { visible, x, .. } = &children[1] else {
            panic!()
        };
        assert!(!visible, "a hidden layer is written, hidden");
        assert_eq!(*x, 20);
        let Node::Layer { name, image, .. } = &l.nodes[3] else {
            panic!()
        };
        assert_eq!(name, "Darker (baked)");
        assert_eq!(
            image, &l.merged,
            "the last baked layer is the finished picture"
        );

        // And it is read back.
        let dir = std::env::temp_dir().join(format!("gc-ora-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("x.ora");
        assert_eq!(write(&doc, &out, &mut r), Ok(1));
        // Opened as a document of the app, with its layers.
        let (tab, warnings) = crate::state::open_path(&out).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        let back = &tab.doc;
        assert_eq!(back.layers.len(), 4);
        assert_eq!(back.layers[0].name, "Background");
        assert_eq!(back.layers[3].name, "Darker (baked)");
        assert_eq!(render(back), l.merged, "it looks the same");
        assert!(!dir.join("x.ora.part").exists());
        // Without what has to be baked, the layers themselves give the same picture.
        doc.layers.pop();
        let flat = render(&doc);
        assert_eq!(write(&doc, &out, &mut r), Ok(0));
        let (tab, _) = crate::state::open_path(&out).unwrap();
        let diff = render(&tab.doc)
            .pixels()
            .zip(flat.pixels())
            .map(|(a, b)| (0..4).map(|i| a[i].abs_diff(b[i])).max().unwrap_or(0))
            .max();
        assert!(diff <= Some(2), "max difference {diff:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
