//! Фоновий рендер: окремий потік з власними `Renderer` для preview і повної роздільності.
//! Новий запит скасовує попередній (між шарами), черга стискається до останнього запиту.
use crate::preview::{preview_scale, scale_document, scale_image};
use gc_algos::{Accel, Renderer};
use gc_core::{Document, Image, LayerId};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Бюджет пікселів preview.
pub const PREVIEW_PX: u64 = 2_000_000;
const FULL_CACHE: usize = 1 << 30;
const PREVIEW_CACHE: usize = 256 << 20;

const MIP_MIN_SIDE: u32 = 64;

/// Зменшення вдвічі усередненням 2×2 (непарний край — з повторенням останнього пікселя).
pub fn half(img: &Image) -> Image {
    let (w, h) = img.dimensions();
    let (nw, nh) = (w.div_ceil(2).max(1), h.div_ceil(2).max(1));
    let src = img.as_raw();
    let mut out = vec![0u8; (nw * nh * 4) as usize];
    for y in 0..nh {
        let y0 = (2 * y).min(h - 1) as usize;
        let y1 = (2 * y + 1).min(h - 1) as usize;
        for x in 0..nw {
            let x0 = (2 * x).min(w - 1) as usize;
            let x1 = (2 * x + 1).min(w - 1) as usize;
            let o = ((y * nw + x) * 4) as usize;
            for c in 0..4 {
                let at = |yy: usize, xx: usize| src[(yy * w as usize + xx) * 4 + c] as u32;
                out[o + c] = ((at(y0, x0) + at(y0, x1) + at(y1, x0) + at(y1, x1) + 2) / 4) as u8;
            }
        }
    }
    Image::from_raw(nw, nh, out).expect("size")
}

/// Рівні ½, ¼, … поки більша сторона не стане ≤ `min_side`.
pub fn mip_chain(img: &Image, min_side: u32) -> Vec<Image> {
    let mut out: Vec<Image> = Vec::new();
    loop {
        let last = out.last().unwrap_or(img);
        if last.width().max(last.height()) <= min_side {
            return out;
        }
        let next = half(last);
        out.push(next);
    }
}

pub struct RenderResult {
    pub generation: u64,
    pub image: Arc<Image>,
    /// Зменшені копії (½, ¼, …) для показу при масштабі < 100 % без муару.
    pub mips: Vec<Image>,
    pub errors: Vec<(LayerId, String)>,
    pub elapsed: Duration,
    pub preview: bool,
}

struct Job {
    doc: Arc<Document>,
    generation: u64,
    preview: bool,
    cancel: Arc<AtomicBool>,
}

pub struct RenderWorker {
    tx: Option<Sender<Job>>,
    rx: Receiver<RenderResult>,
    cancel: Arc<AtomicBool>,
    latest: Option<(u64, bool)>,
    thread: Option<JoinHandle<()>>,
}

struct Thread {
    full: Renderer,
    preview: Renderer,
    accel: Option<Arc<dyn Accel>>,
    /// Зменшене джерело: (хеш оригіналу, зображення).
    scaled_source: Option<(blake3::Hash, Image)>,
}

impl Thread {
    fn new(accel: Option<Arc<dyn Accel>>) -> Self {
        let mk = |limit| {
            let mut r = Renderer::new(limit);
            r.set_accel(accel.clone());
            r
        };
        Self {
            full: mk(FULL_CACHE),
            preview: mk(PREVIEW_CACHE),
            accel,
            scaled_source: None,
        }
    }

    fn preview_doc(&mut self, doc: &Document) -> Document {
        let s = preview_scale(doc.width, doc.height, PREVIEW_PX);
        if s >= 1.0 {
            return doc.clone();
        }
        let h = blake3::Hasher::new()
            .update(&doc.width.to_le_bytes())
            .update(&doc.height.to_le_bytes())
            .update_rayon(doc.source.as_raw())
            .finalize();
        if self.scaled_source.as_ref().is_none_or(|(k, _)| *k != h) {
            self.scaled_source = Some((h, scale_image(&doc.source, s)));
        }
        scale_document(doc, PREVIEW_PX, self.scaled_source.as_ref().map(|(_, i)| i))
    }

    fn run(&mut self, job: &Job) -> Option<RenderResult> {
        let t0 = Instant::now();
        let out = catch_unwind(AssertUnwindSafe(|| {
            if job.preview {
                let d = self.preview_doc(&job.doc);
                self.preview.render_cancellable(&d, &job.cancel)
            } else {
                self.full.render_cancellable(&job.doc, &job.cancel)
            }
        }));
        let rendered = match out {
            Ok(r) => r?,
            Err(p) => {
                // Стан кешу після паніки ненадійний — починаємо з чистого.
                *self = Self::new(self.accel.clone());
                let msg = p
                    .downcast_ref::<&str>()
                    .map(|s| s.to_string())
                    .or_else(|| p.downcast_ref::<String>().cloned())
                    .unwrap_or_else(|| "panic".into());
                gc_algos::Rendered {
                    image: Arc::new(job.doc.source.clone()),
                    errors: vec![(0, format!("render: {msg}"))],
                }
            }
        };
        let mips = mip_chain(&rendered.image, MIP_MIN_SIDE);
        Some(RenderResult {
            generation: job.generation,
            mips,
            image: rendered.image,
            errors: rendered.errors,
            elapsed: t0.elapsed(),
            preview: job.preview,
        })
    }
}

impl RenderWorker {
    /// `repaint` — контекст egui, який будити після кожного результату.
    pub fn new(accel: Option<Arc<dyn Accel>>, repaint: Option<eframe::egui::Context>) -> Self {
        let (tx, jobs) = channel::<Job>();
        let (done, rx) = channel();
        let thread = std::thread::Builder::new()
            .name("gc-render".into())
            .spawn(move || {
                let mut t = Thread::new(accel);
                while let Ok(mut job) = jobs.recv() {
                    // Лише найсвіжіший запит.
                    while let Ok(next) = jobs.try_recv() {
                        job = next;
                    }
                    if job.cancel.load(Ordering::Relaxed) {
                        continue;
                    }
                    if let Some(r) = t.run(&job) {
                        if done.send(r).is_err() {
                            break;
                        }
                        if let Some(ctx) = &repaint {
                            ctx.request_repaint();
                        }
                    }
                }
            })
            .expect("spawn render thread");
        Self {
            tx: Some(tx),
            rx,
            cancel: Arc::new(AtomicBool::new(false)),
            latest: None,
            thread: Some(thread),
        }
    }

    pub fn request(&mut self, doc: Arc<Document>, generation: u64, preview: bool) {
        self.cancel.store(true, Ordering::Relaxed);
        self.cancel = Arc::new(AtomicBool::new(false));
        self.latest = Some((generation, preview));
        if let Some(tx) = &self.tx {
            let _ = tx.send(Job {
                doc,
                generation,
                preview,
                cancel: self.cancel.clone(),
            });
        }
    }

    /// Найсвіжіший готовий результат (старіші відкидаються).
    pub fn poll(&mut self) -> Option<RenderResult> {
        let mut last = None;
        while let Ok(r) = self.rx.try_recv() {
            if self.latest == Some((r.generation, r.preview)) {
                self.latest = None;
            }
            last = Some(r);
        }
        last
    }

    /// Чи очікується ще результат останнього запиту.
    pub fn busy(&self) -> bool {
        self.latest.is_some()
    }
}

impl Drop for RenderWorker {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.tx = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gc_core::{EffectInstance, Layer, LayerKind};

    fn wait(w: &mut RenderWorker) -> RenderResult {
        let t0 = Instant::now();
        loop {
            if let Some(r) = w.poll()
                && !w.busy()
            {
                return r;
            }
            assert!(t0.elapsed() < Duration::from_secs(60), "worker timeout");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn doc_with(algo: &str, w: u32, h: u32) -> Document {
        let src = Image::from_fn(w, h, |x, y| {
            image::Rgba([(x % 256) as u8, (y % 256) as u8, 128, 255])
        });
        let mut d = Document::new(src);
        let id = d.alloc_id();
        d.layers.push(Layer::new(
            id,
            algo,
            LayerKind::Effect(Box::new(EffectInstance::new(algo))),
        ));
        d
    }

    #[test]
    fn mips_average_and_shrink() {
        // Шахівниця 1 px → рівень ½ сірий.
        let img = Image::from_fn(9, 5, |x, y| {
            let v = if (x + y) % 2 == 0 { 0 } else { 255 };
            image::Rgba([v, v, v, 255])
        });
        let m = mip_chain(&img, 2);
        assert_eq!(m[0].dimensions(), (5, 3));
        assert!((126..=129).contains(&m[0].get_pixel(1, 1).0[0]));
        assert!(m.last().unwrap().width().max(m.last().unwrap().height()) <= 2);
    }

    #[test]
    fn only_latest_generation_is_delivered_last() {
        let mut w = RenderWorker::new(None, None);
        let d = Arc::new(doc_with("atkinson", 512, 512));
        for g in 1..=5 {
            w.request(d.clone(), g, false);
        }
        let r = wait(&mut w);
        assert_eq!(r.generation, 5);
        assert!(!r.preview);
        assert!(r.errors.is_empty());
        assert_eq!(r.image.dimensions(), (512, 512));
    }

    #[test]
    fn preview_is_downscaled() {
        let mut w = RenderWorker::new(None, None);
        w.request(Arc::new(doc_with("atkinson", 2400, 1800)), 1, true);
        let r = wait(&mut w);
        assert!(r.preview);
        let (pw, ph) = r.image.dimensions();
        assert!(pw as u64 * ph as u64 <= PREVIEW_PX && pw < 2400);
    }

    #[test]
    fn layer_errors_reported_and_thread_survives() {
        let mut w = RenderWorker::new(None, None);
        w.request(Arc::new(doc_with("no-such-algo", 64, 64)), 1, false);
        let r = wait(&mut w);
        assert_eq!(r.errors.len(), 1);
        w.request(Arc::new(doc_with("atkinson", 64, 64)), 2, false);
        let r = wait(&mut w);
        assert_eq!(r.generation, 2);
        assert!(r.errors.is_empty());
    }
}
