//! Effect and preset thumbnails: a separate thread, a LIFO queue (just requested ones first).
use gc_algos::Renderer;
use gc_core::{Document, Image, Layer};
use image::imageops::{FilterType, resize};
use std::collections::HashSet;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Condvar, Mutex};

struct Job {
    key: String,
    source: Arc<Image>,
    layers: Vec<Layer>,
    /// Downscale masks / Image layers this many times (the source is already reduced).
    scale: f64,
}

#[derive(Default)]
struct Queue {
    jobs: Vec<Job>,
    closed: bool,
}

pub struct ThumbWorker {
    queue: Arc<(Mutex<Queue>, Condvar)>,
    rx: Receiver<(String, Image)>,
    pending: HashSet<String>,
}

/// The document as it looks, reduced, for library thumbnails to be drawn over.
#[derive(Default)]
pub struct Base {
    /// Grows with every new image (thumbnail keys carry it).
    pub serial: u64,
    pub image: Option<Arc<Image>>,
    /// The document edit generation the image shows.
    pub edits: Option<u64>,
    /// The edit generation being rendered now.
    pub asked: Option<u64>,
}

impl Base {
    /// The key of its background job.
    pub fn key(uid: u64, size: [u32; 2], edits: u64) -> String {
        format!("base/{uid}/{}x{}/{edits}", size[0], size[1])
    }

    /// (tab, size, edits) from a job key made by [`Base::key`].
    pub fn parse(key: &str) -> Option<(u64, [u32; 2], u64)> {
        let mut it = key.strip_prefix("base/")?.split('/');
        let uid = it.next()?.parse().ok()?;
        let (w, h) = it.next()?.split_once('x')?;
        let edits = it.next()?.parse().ok()?;
        Some((uid, [w.parse().ok()?, h.parse().ok()?], edits))
    }
}

/// Reduce the source to fit in `max_w`×`max_h` (no upscaling).
pub fn thumb_source(src: &Image, max_w: u32, max_h: u32) -> Image {
    let s = (max_w as f32 / src.width() as f32)
        .min(max_h as f32 / src.height() as f32)
        .min(1.0);
    let w = ((src.width() as f32 * s).round() as u32).max(1);
    let h = ((src.height() as f32 * s).round() as u32).max(1);
    resize(src, w, h, FilterType::Triangle)
}

impl ThumbWorker {
    pub fn new(repaint: Option<eframe::egui::Context>) -> Self {
        let queue: Arc<(Mutex<Queue>, Condvar)> = Arc::default();
        let (tx, rx) = channel();
        let q = queue.clone();
        std::thread::Builder::new()
            .name("gc-thumbs".into())
            .spawn(move || {
                let mut r = Renderer::new(64 << 20);
                loop {
                    let job = {
                        let (m, cv) = &*q;
                        let mut g = m.lock().expect("queue");
                        loop {
                            if g.closed {
                                return;
                            }
                            if let Some(j) = g.jobs.pop() {
                                break j;
                            }
                            g = cv.wait(g).expect("queue");
                        }
                    };
                    let mut layers = job.layers;
                    if job.scale < 1.0 {
                        crate::preview::scale_layers(&mut layers, job.scale);
                    }
                    let doc = Document {
                        width: job.source.width(),
                        height: job.source.height(),
                        source: job.source.clone().into(),
                        layers,
                        next_id: 1,
                        anim: Default::default(),
                    };
                    let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        r.render(&doc).image
                    }))
                    .map(|i| (*i).clone())
                    .unwrap_or_else(|_| {
                        r = Renderer::new(64 << 20);
                        (*doc.source).clone()
                    });
                    if tx.send((job.key, out)).is_err() {
                        return;
                    }
                    if let Some(c) = &repaint {
                        c.request_repaint();
                    }
                }
            })
            .expect("spawn thumbs thread");
        Self {
            queue,
            rx,
            pending: HashSet::new(),
        }
    }

    /// Queue it if it is not in progress yet.
    pub fn request(&mut self, key: &str, source: Arc<Image>, layers: Vec<Layer>) {
        self.request_scaled(key, source, layers, 1.0);
    }

    /// Like `request`, but masks and Image layers are downscaled `scale` times in the thread.
    pub fn request_scaled(
        &mut self,
        key: &str,
        source: Arc<Image>,
        layers: Vec<Layer>,
        scale: f64,
    ) {
        if !self.pending.insert(key.to_string()) {
            return;
        }
        let (m, cv) = &*self.queue;
        m.lock().expect("queue").jobs.push(Job {
            key: key.to_string(),
            source,
            layers,
            scale,
        });
        cv.notify_one();
    }

    pub fn busy(&self) -> bool {
        !self.pending.is_empty()
    }

    pub fn is_pending(&self, key: &str) -> bool {
        self.pending.contains(key)
    }

    /// Drop jobs not yet started (e.g. the palette changed — old thumbnails are not needed).
    pub fn clear_queue(&mut self) {
        let (m, _) = &*self.queue;
        for j in m.lock().expect("queue").jobs.drain(..) {
            self.pending.remove(&j.key);
        }
    }

    pub fn poll(&mut self) -> Vec<(String, Image)> {
        let out: Vec<_> = self.rx.try_iter().collect();
        for (k, _) in &out {
            self.pending.remove(k);
        }
        out
    }
}

impl Drop for ThumbWorker {
    fn drop(&mut self) {
        let (m, cv) = &*self.queue;
        m.lock().expect("queue").closed = true;
        cv.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gc_core::{EffectInstance, LayerKind};
    use std::time::{Duration, Instant};

    #[test]
    fn renders_all_effects() {
        let src = Arc::new(thumb_source(
            &Image::from_fn(400, 300, |x, y| {
                image::Rgba([(x % 256) as u8, (y % 256) as u8, ((x + y) % 256) as u8, 255])
            }),
            96,
            64,
        ));
        assert_eq!(src.dimensions(), (85, 64));
        let mut w = ThumbWorker::new(None);
        for e in gc_algos::all() {
            let id = e.meta().id;
            let mut inst = EffectInstance::new(id);
            inst.params = crate::state::default_params(id);
            let l = Layer::new(1, id, LayerKind::Effect(Box::new(inst)));
            w.request(id, src.clone(), vec![l]);
        }
        let n = gc_algos::all().len();
        let mut got = Vec::new();
        let t0 = Instant::now();
        while got.len() < n && t0.elapsed() < Duration::from_secs(120) {
            got.extend(w.poll());
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(got.len(), n);
        assert!(got.iter().all(|(_, i)| i.dimensions() == (85, 64)));
        assert!(!w.is_pending("atkinson"));
    }
}
