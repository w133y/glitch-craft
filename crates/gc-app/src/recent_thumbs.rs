//! Recent file thumbnails for the start screen: a separate thread reads the file (a project —
//! renders a reduced copy with all layers), the UI picks up the ready pictures.
use gc_core::{Document, Image};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::SystemTime;

/// The largest thumbnail side, px.
pub const SIZE: u32 = 320;

/// Key: the path and the file's modification time (a changed file — a new thumbnail).
type Key = (PathBuf, Option<SystemTime>);

pub enum Thumb {
    Ready(eframe::egui::TextureHandle),
    /// A video, missing or unreadable file — show an icon.
    None,
}

pub struct RecentThumbs {
    jobs: Option<Sender<Key>>,
    done: Receiver<(Key, Option<Image>)>,
    pending: HashSet<Key>,
    ready: HashMap<PathBuf, (Option<SystemTime>, Thumb)>,
}

fn key(p: &Path) -> Key {
    let t = std::fs::metadata(p).and_then(|m| m.modified()).ok();
    (p.to_path_buf(), t)
}

/// Reduce to fit in `SIZE`×`SIZE`.
fn fit(img: &Image) -> Image {
    crate::thumbs::thumb_source(img, SIZE, SIZE)
}

/// A file thumbnail: a picture as is, a project — rendered with its layers, a video — none.
pub fn render(path: &Path) -> Option<Image> {
    if gc_video::is_video_path(path)
        && !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("gif"))
    {
        return None;
    }
    let is_project = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("gcraft"));
    let is_psd = gc_core::psd::is_psd_path(path);
    let is_ora = gc_core::ora::is_ora_path(path);
    if !is_project && !is_psd && !is_ora {
        return Some(fit(&image::open(path).ok()?.to_rgba8()));
    }
    let (mut doc, _) = if is_psd {
        gc_core::psd::open(path).ok()?
    } else if is_ora {
        gc_core::ora::open(path).ok()?
    } else {
        let f = std::fs::File::open(path).ok()?;
        gc_core::project::load(std::io::BufReader::new(f)).ok()?
    };
    gc_algos::sanitize_layers(&mut doc.layers);
    let src = fit(&doc.source);
    let scale = src.width() as f64 / doc.width.max(1) as f64;
    let mut layers = doc.layers;
    if scale < 1.0 {
        crate::preview::scale_layers(&mut layers, scale);
    }
    let small = Document {
        width: src.width(),
        height: src.height(),
        source: src.into(),
        layers,
        next_id: doc.next_id,
        anim: doc.anim,
    };
    let mut r = gc_algos::Renderer::new(64 << 20);
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| r.render(&small).image))
        .ok()
        .map(|i| (*i).clone())
}

impl RecentThumbs {
    pub fn new(repaint: Option<eframe::egui::Context>) -> Self {
        let (jobs, rx) = channel::<Key>();
        let (tx, done) = channel();
        std::thread::Builder::new()
            .name("gc-recent-thumbs".into())
            .spawn(move || {
                for k in rx {
                    let img = render(&k.0);
                    if tx.send((k, img)).is_err() {
                        return;
                    }
                    if let Some(c) = &repaint {
                        c.request_repaint();
                    }
                }
            })
            .ok();
        Self {
            jobs: Some(jobs),
            done,
            pending: HashSet::new(),
            ready: HashMap::new(),
        }
    }

    /// A path thumbnail; `None` — still being prepared (the request is already queued).
    pub fn get(&mut self, ctx: &eframe::egui::Context, path: &Path) -> Option<&Thumb> {
        while let Ok(((p, t), img)) = self.done.try_recv() {
            self.pending.remove(&(p.clone(), t));
            let thumb = match img {
                Some(img) => Thumb::Ready(ctx.load_texture(
                    format!("recent/{}", p.display()),
                    crate::color_image(&img),
                    eframe::egui::TextureOptions::LINEAR,
                )),
                None => Thumb::None,
            };
            self.ready.insert(p, (t, thumb));
        }
        let k = key(path);
        let fresh = self.ready.get(path).is_some_and(|(t, _)| *t == k.1);
        if !fresh && !self.pending.contains(&k) {
            if let Some(j) = &self.jobs {
                let _ = j.send(k.clone());
            }
            self.pending.insert(k);
        }
        self.ready.get(path).map(|(_, t)| t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_images_and_projects_small() {
        let dir = std::env::temp_dir().join(format!("gc-recent-thumbs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let img = Image::from_pixel(800, 400, image::Rgba([10, 200, 30, 255]));
        let png = dir.join("a.png");
        img.save(&png).unwrap();
        let t = render(&png).expect("png");
        assert_eq!(t.dimensions(), (SIZE, SIZE / 2));
        let proj = dir.join("b.gcraft");
        let doc = Document::new(img);
        gc_core::project::save(&doc, std::fs::File::create(&proj).unwrap()).unwrap();
        let t = render(&proj).expect("project");
        assert_eq!(t.width(), SIZE);
        assert!(render(&dir.join("missing.png")).is_none());
        assert!(render(&dir.join("clip.mp4")).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
