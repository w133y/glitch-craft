//! The live preview of the image export: the picture at the export size, rendered and
//! encoded on a background thread (a thumbnail, a 1:1 fragment and the exact file size).
use crate::image_export::{ImageOptions, as_saved, encoded_size, render_cancellable, scaled_size};
use eframe::egui::TextureHandle;
use gc_algos::Accel;
use gc_core::{Document, Image};
use image::imageops::{FilterType, resize};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

/// Larger pictures are not rendered for the preview (memory and time): only the size is shown.
pub const MAX_PREVIEW_PX: u64 = 64_000_000;
/// The thumbnail's longer side, px.
const THUMB: u32 = 640;
/// Settings must stay unchanged this long before a new render starts (dragging a slider).
const SETTLE: Duration = Duration::from_millis(250);

/// What a preview is made for: the picture (document state, frame, size, enlarging) and
/// the file (format, quality, background).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    pub picture: u64,
    pub file: u64,
}

impl Key {
    /// `doc` — what identifies the document state (tab, edit generation, frame).
    pub fn new(doc: (u64, u64, u64), o: &ImageOptions) -> Self {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        doc.hash(&mut h);
        o.scale.to_bits().hash(&mut h);
        (o.upscale as u8).hash(&mut h);
        let picture = h.finish();
        (o.format as u8, o.quality, o.background).hash(&mut h);
        Self {
            picture,
            file: h.finish(),
        }
    }
}

pub struct Done {
    pub key: Key,
    /// The picture at the export size (`None` — too large to preview).
    pub image: Option<Arc<Image>>,
    /// A reduced copy for the thumbnail.
    pub thumb: Arc<Image>,
    /// The picture and the thumbnail as the file shows them (compression, fewer colours, no
    /// transparency); `None` — the same as rendered.
    pub saved: Option<Arc<Image>>,
    pub saved_thumb: Option<Arc<Image>>,
    /// The file size in bytes, or the encoding error.
    pub bytes: Option<Result<u64, String>>,
}

struct Job {
    key: Key,
    cancel: Arc<AtomicBool>,
    rx: Receiver<Done>,
}

#[derive(Default)]
pub struct Preview {
    job: Option<Job>,
    /// The latest wanted key and since when it is unchanged.
    wanted: Option<(Key, Instant)>,
    pub done: Option<Done>,
    /// Incremented when `done` changes (the window reloads its textures).
    pub version: u64,
    /// The fragment centre in the picture, 0..1.
    pub focus: [f32; 2],
    /// The window's textures and what they were made from.
    pub thumb_tex: Option<(ThumbKey, TextureHandle)>,
    pub frag_tex: Option<(FragKey, TextureHandle)>,
    /// The fragment's zoom: steps of [`ZOOMS`] from 100 %.
    pub zoom: i32,
    /// Wheel turned short of a whole notch (a touchpad moves in small parts).
    wheel: f32,
}

/// The fragment's zooms: screen pixels per pixel of the file.
pub const ZOOMS: [f32; 10] = [0.25, 0.5, 1.0, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0, 16.0];
/// Where 100 % is in [`ZOOMS`].
const AT_ONE: i32 = 2;

/// The result version and the background (formats without transparency).
pub type ThumbKey = (u64, Option<[u8; 3]>);
/// Plus the fragment centre and its side in pixels.
pub type FragKey = (u64, Option<[u8; 3]>, [u32; 2], u32);

impl Preview {
    /// Screen pixels per pixel of the file in the fragment.
    pub fn zoom(&self) -> f32 {
        ZOOMS[(AT_ONE + self.zoom).clamp(0, ZOOMS.len() as i32 - 1) as usize]
    }

    /// Turn the wheel by `notches` (up — closer): each whole notch is a step of [`ZOOMS`].
    pub fn wheel(&mut self, notches: f32) {
        if !notches.is_finite() || notches == 0.0 {
            return;
        }
        if self.wheel * notches < 0.0 {
            self.wheel = 0.0;
        }
        self.wheel += notches;
        while self.wheel.abs() >= 1.0 {
            let step = self.wheel.signum();
            self.wheel -= step;
            self.zoom = (self.zoom + step as i32).clamp(-AT_ONE, ZOOMS.len() as i32 - 1 - AT_ONE);
        }
    }

    /// Whether the shown result is not for `key` yet (being computed or waiting).
    pub fn stale(&self, key: Key) -> bool {
        self.done.as_ref().is_none_or(|d| d.key != key)
    }

    pub fn busy(&self) -> bool {
        self.job.is_some() || self.wanted.is_some()
    }

    /// Call every frame while the window is open: picks up a finished render and starts
    /// the next one once `key` has settled. `doc` gives the document for that key.
    /// Returns whether a repaint is needed soon (waiting or computing).
    pub fn update(
        &mut self,
        key: Key,
        doc: impl FnOnce() -> Option<Document>,
        opts: &ImageOptions,
        accel: Option<Arc<dyn Accel>>,
    ) -> bool {
        self.poll();
        if !self.stale(key) {
            self.wanted = None;
            return self.job.is_some();
        }
        if self.job.as_ref().is_some_and(|j| j.key == key) {
            return true;
        }
        let now = Instant::now();
        match self.wanted {
            Some((k, since)) if k == key => {
                if now.duration_since(since) < SETTLE {
                    return true;
                }
            }
            _ => {
                self.wanted = Some((key, now));
                // The first request (the window has just opened) starts at once.
                if self.done.is_some() || self.job.is_some() {
                    return true;
                }
            }
        }
        let Some(doc) = doc() else {
            self.wanted = None;
            return false;
        };
        self.start(key, doc, opts.clone(), accel);
        self.wanted = None;
        true
    }

    fn start(
        &mut self,
        key: Key,
        doc: Document,
        opts: ImageOptions,
        accel: Option<Arc<dyn Accel>>,
    ) {
        if let Some(j) = self.job.take() {
            j.cancel.store(true, Ordering::Relaxed);
        }
        // The same picture with another format: only encode again.
        let reuse = self
            .done
            .as_ref()
            .filter(|d| d.key.picture == key.picture)
            .map(|d| (d.image.clone(), d.thumb.clone()));
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = channel();
        let c = cancel.clone();
        std::thread::Builder::new()
            .name("export-preview".into())
            .spawn(move || {
                if let Some(d) = work(key, &doc, &opts, accel, reuse, &c) {
                    let _ = tx.send(d);
                }
            })
            .expect("thread");
        self.job = Some(Job { key, cancel, rx });
    }

    fn poll(&mut self) {
        let Some(j) = &self.job else { return };
        match j.rx.try_recv() {
            Ok(d) => {
                self.done = Some(d);
                self.version += 1;
                self.job = None;
            }
            Err(TryRecvError::Disconnected) => self.job = None,
            Err(TryRecvError::Empty) => {}
        }
    }

    /// Stop the running render (the window was closed).
    pub fn cancel(&mut self) {
        if let Some(j) = self.job.take() {
            j.cancel.store(true, Ordering::Relaxed);
        }
        self.wanted = None;
    }

    /// Wait for the running render (tests).
    pub fn wait(&mut self, timeout: Duration) {
        let t0 = Instant::now();
        while self.job.is_some() && t0.elapsed() < timeout {
            std::thread::sleep(Duration::from_millis(10));
            self.poll();
        }
    }
}

type Reused = (Option<Arc<Image>>, Arc<Image>);

fn work(
    key: Key,
    doc: &Document,
    opts: &ImageOptions,
    accel: Option<Arc<dyn Accel>>,
    reuse: Option<Reused>,
    cancel: &AtomicBool,
) -> Option<Done> {
    let (image, thumb) = match reuse {
        Some(r) => r,
        None => {
            let (w, h) = scaled_size(doc.width, doc.height, opts.scale);
            if w as u64 * h as u64 > MAX_PREVIEW_PX {
                // Too large: the thumbnail from a 1× render, no file size.
                let one = ImageOptions {
                    scale: 1.0,
                    ..opts.clone()
                };
                let r = render_cancellable(doc, &one, accel, cancel)?;
                (None, Arc::new(fit(&r.image)))
            } else {
                let r = render_cancellable(doc, opts, accel, cancel)?;
                let thumb = Arc::new(fit(&r.image));
                (Some(r.image), thumb)
            }
        }
    };
    if cancel.load(Ordering::Relaxed) {
        return None;
    }
    let (bytes, saved, saved_thumb) = match image.as_ref() {
        Some(i) => match as_saved(i, opts) {
            None => (Some(encoded_size(i, opts)), None, None),
            Some(Ok((b, back))) => {
                let t = Arc::new(fit(&back));
                (Some(Ok(b.len() as u64)), Some(Arc::new(back)), Some(t))
            }
            Some(Err(e)) => (Some(Err(e)), None, None),
        },
        // Too large: the look of the format on the thumbnail.
        None => (
            None,
            None,
            as_saved(&thumb, opts)
                .and_then(Result::ok)
                .map(|(_, t)| Arc::new(t)),
        ),
    };
    Some(Done {
        key,
        image,
        thumb,
        saved,
        saved_thumb,
        bytes,
    })
}

impl Done {
    /// The thumbnail and the full picture as the file will look.
    pub fn shown(&self) -> (Arc<Image>, Option<Arc<Image>>) {
        (
            self.saved_thumb
                .clone()
                .unwrap_or_else(|| self.thumb.clone()),
            self.saved.clone().or_else(|| self.image.clone()),
        )
    }
}

/// Reduce to the thumbnail size (a smaller picture stays as is).
fn fit(img: &Image) -> Image {
    let long = img.width().max(img.height());
    if long <= THUMB {
        return img.clone();
    }
    let s = THUMB as f32 / long as f32;
    let (w, h) = (
        ((img.width() as f32 * s).round() as u32).max(1),
        ((img.height() as f32 * s).round() as u32).max(1),
    );
    resize(img, w, h, FilterType::Triangle)
}

/// The `w`×`h` part of `img` around `focus` (0..1), kept inside the picture.
pub fn fragment(img: &Image, focus: [f32; 2], w: u32, h: u32) -> Image {
    let (w, h) = (w.min(img.width()), h.min(img.height()));
    let at = |f: f32, size: u32, part: u32| {
        let c = (f.clamp(0.0, 1.0) * size as f32).round() as i64 - part as i64 / 2;
        c.clamp(0, (size - part) as i64) as u32
    };
    let (x, y) = (at(focus[0], img.width(), w), at(focus[1], img.height(), h));
    image::imageops::crop_imm(img, x, y, w, h).to_image()
}

/// "1.4 MB", "820 KB", "96 B".
pub fn human_size(bytes: u64) -> String {
    const K: f64 = 1024.0;
    let b = bytes as f64;
    if b < K {
        format!("{bytes} B")
    } else if b < K * K {
        format!("{:.0} KB", b / K)
    } else if b < K * K * K {
        format!("{:.1} MB", b / K / K)
    } else {
        format!("{:.2} GB", b / K / K / K)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image_export::ImageFormat;
    use image::Rgba;

    fn doc() -> Document {
        Document::new(Image::from_fn(40, 30, |x, y| {
            Rgba([(x * 6) as u8, (y * 8) as u8, 90, 255])
        }))
    }

    fn run(p: &mut Preview, key: Key, opts: &ImageOptions) {
        let t0 = Instant::now();
        while p.stale(key) && t0.elapsed() < Duration::from_secs(20) {
            p.update(key, || Some(doc()), opts, None);
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!p.stale(key));
    }

    #[test]
    fn renders_at_the_export_size_and_measures_the_file() {
        let mut p = Preview::default();
        let opts = ImageOptions {
            scale: 2.0,
            ..Default::default()
        };
        let key = Key::new((1, 1, 0), &opts);
        run(&mut p, key, &opts);
        let d = p.done.as_ref().unwrap();
        assert_eq!(d.image.as_ref().unwrap().dimensions(), (80, 60));
        let png = *d.bytes.as_ref().unwrap().as_ref().unwrap();
        assert!(png > 100);
        // Another format: the same picture, another size.
        let jpg = ImageOptions {
            format: ImageFormat::Jpeg,
            quality: 30,
            ..opts.clone()
        };
        let k2 = Key::new((1, 1, 0), &jpg);
        assert_eq!(k2.picture, key.picture);
        assert_ne!(k2.file, key.file);
        run(&mut p, k2, &jpg);
        let b = *p
            .done
            .as_ref()
            .unwrap()
            .bytes
            .as_ref()
            .unwrap()
            .as_ref()
            .unwrap();
        assert_ne!(b, png);
        // The preview shows what the file holds: JPEG at the lowest quality loses detail.
        let low = ImageOptions {
            format: ImageFormat::Jpeg,
            quality: 1,
            ..opts.clone()
        };
        let k3 = Key::new((1, 1, 0), &low);
        run(&mut p, k3, &low);
        let d = p.done.as_ref().unwrap();
        let (thumb, full) = d.shown();
        let (img, full) = (d.image.as_ref().unwrap(), full.unwrap());
        assert_eq!(full.dimensions(), img.dimensions());
        assert_eq!(thumb.dimensions(), d.thumb.dimensions());
        let diff: u64 = full
            .pixels()
            .zip(img.pixels())
            .map(|(a, b)| a.0[0].abs_diff(b.0[0]) as u64)
            .sum();
        assert!(diff > 1000, "{diff}");
        // PNG: the picture as rendered.
        run(&mut p, key, &opts);
        assert!(p.done.as_ref().unwrap().saved.is_none());
    }

    #[test]
    fn the_wheel_steps_the_zoom_within_its_range() {
        let mut p = Preview::default();
        assert_eq!(p.zoom(), 1.0, "100 % at first");
        p.wheel(1.0);
        assert_eq!(p.zoom(), 2.0);
        // A touchpad: small parts add up to a notch; turning back starts over.
        p.wheel(0.4);
        p.wheel(0.4);
        assert_eq!(p.zoom(), 2.0);
        p.wheel(0.4);
        assert_eq!(p.zoom(), 3.0);
        p.wheel(-0.5);
        assert_eq!(p.zoom(), 3.0);
        p.wheel(-3.0);
        assert_eq!(p.zoom(), 0.5);
        p.wheel(-9.0);
        assert_eq!(p.zoom(), 0.25);
        p.wheel(40.0);
        assert_eq!(p.zoom(), 16.0);
        p.wheel(f32::NAN);
        assert_eq!(p.zoom(), 16.0);
    }

    #[test]
    fn fragment_stays_inside_and_sizes_read_well() {
        let img = Image::from_fn(100, 50, |x, y| Rgba([x as u8, y as u8, 0, 255]));
        let f = fragment(&img, [1.0, 0.0], 30, 20);
        assert_eq!(f.dimensions(), (30, 20));
        assert_eq!(f.get_pixel(0, 0).0[..2], [70, 0]);
        assert_eq!(fragment(&img, [0.5, 0.5], 400, 400).dimensions(), (100, 50));
        assert_eq!(human_size(512), "512 B");
        assert_eq!(human_size(2048), "2 KB");
        assert_eq!(human_size(3 * 1024 * 1024 / 2), "1.5 MB");
    }
}
