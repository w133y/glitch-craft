//! Background rendering: a separate thread with its own `Renderer`s for preview and full resolution.
//! A new request cancels the previous one (between layers), the queue collapses to the last request.
//! `PreviewThenFull` first quickly shows a reduced result, then the full resolution.
use crate::preview::{preview_scale, scale_document, scale_image};
use gc_algos::{Accel, Renderer};
use gc_core::{Document, Image, LayerId};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// The preview pixel budget (as it comes; the settings change [`RenderWorker::preview_px`]).
pub const PREVIEW_PX: u64 = 2_000_000;

pub const MIP_MIN_SIDE: u32 = 64;

/// Halving by 2×2 averaging (an odd edge — by repeating the last pixel).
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

/// Levels ½, ¼, … until the longer side is ≤ `min_side`.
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

/// What to compute.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Preview,
    Full,
    /// A preview first (sent right away), then the full resolution.
    PreviewThenFull,
}

pub struct RenderResult {
    /// The request ticket.
    pub ticket: u64,
    /// The last result of a request (for `PreviewThenFull` — the full one).
    pub last: bool,
    pub image: Arc<Image>,
    /// Reduced copies (½, ¼, …) for display at zoom < 100 % without moiré.
    pub mips: Vec<Image>,
    pub errors: Vec<(LayerId, String)>,
    pub elapsed: Duration,
    pub preview: bool,
}

struct Job {
    doc: Arc<Document>,
    ticket: u64,
    mode: Mode,
    /// A video playback frame: intermediate results of previous frames are forgotten.
    transient: bool,
    cancel: Arc<AtomicBool>,
    preview_px: u64,
}

pub struct RenderWorker {
    tx: Option<Sender<Job>>,
    rx: Receiver<RenderResult>,
    cancel: Arc<AtomicBool>,
    /// The ticket of the request whose final result we are still waiting for.
    latest: Option<u64>,
    thread: Option<JoinHandle<()>>,
    /// How many pixels the quick preview has.
    pub preview_px: u64,
}

struct Thread {
    full: Renderer,
    preview: Renderer,
    /// The current layer cache limit (bytes).
    limit: usize,
    accel: Option<Arc<dyn Accel>>,
    /// The reduced source: (hash of the original, image).
    scaled_source: Option<(blake3::Hash, Image)>,
}

impl Thread {
    fn new(accel: Option<Arc<dyn Accel>>) -> Self {
        let mk = |limit| {
            let mut r = Renderer::new(limit);
            r.set_accel(accel.clone());
            r
        };
        let full = crate::memory::layer_cache_bytes();
        Self {
            limit: full,
            full: mk(full),
            preview: mk(full / 4),
            accel,
            scaled_source: None,
        }
    }

    fn preview_doc(&mut self, doc: &Document, px: u64) -> Document {
        let s = preview_scale(doc.width, doc.height, px);
        if s >= 1.0 {
            return doc.clone();
        }
        let h = blake3::Hasher::new()
            .update(&doc.width.to_le_bytes())
            .update(&doc.height.to_le_bytes())
            .update(&px.to_le_bytes())
            .update_rayon(doc.source.as_raw())
            .finalize();
        if self.scaled_source.as_ref().is_none_or(|(k, _)| *k != h) {
            self.scaled_source = Some((h, scale_image(&doc.source, s)));
        }
        scale_document(doc, px, self.scaled_source.as_ref().map(|(_, i)| i))
    }

    fn run(&mut self, job: &Job, preview: bool, last: bool) -> Option<RenderResult> {
        let t0 = Instant::now();
        let since = (self.full.tick(), self.preview.tick());
        let out = catch_unwind(AssertUnwindSafe(|| {
            if preview {
                let d = self.preview_doc(&job.doc, job.preview_px);
                self.preview.render_cancellable(&d, &job.cancel)
            } else {
                self.full.render_cancellable(&job.doc, &job.cancel)
            }
        }));
        if job.transient {
            self.full.forget_before(since.0);
            self.preview.forget_before(since.1);
        }
        // The limit may have changed in the settings.
        let limit = crate::memory::layer_cache_bytes();
        if limit != self.limit {
            self.limit = limit;
            self.full.set_limit(limit);
            self.preview.set_limit(limit / 4);
        }
        crate::memory::report_layer_used(self.full.cached_bytes() + self.preview.cached_bytes());
        let rendered = match out {
            Ok(r) => r?,
            Err(p) => {
                // The cache state after a panic is unreliable — start from a clean one.
                *self = Self::new(self.accel.clone());
                let msg = p
                    .downcast_ref::<&str>()
                    .map(|s| s.to_string())
                    .or_else(|| p.downcast_ref::<String>().cloned())
                    .unwrap_or_else(|| "panic".into());
                gc_algos::Rendered {
                    image: job.doc.source.arc(),
                    errors: vec![(0, format!("render: {msg}"))],
                }
            }
        };
        let mips = mip_chain(&rendered.image, MIP_MIN_SIDE);
        Some(RenderResult {
            ticket: job.ticket,
            last,
            mips,
            image: rendered.image,
            errors: rendered.errors,
            elapsed: t0.elapsed(),
            preview,
        })
    }
}

impl RenderWorker {
    /// `repaint` — the egui context to wake after each result.
    pub fn new(accel: Option<Arc<dyn Accel>>, repaint: Option<eframe::egui::Context>) -> Self {
        let (tx, jobs) = channel::<Job>();
        let (done, rx) = channel();
        let thread = std::thread::Builder::new()
            .name("gc-render".into())
            .spawn(move || {
                let mut t = Thread::new(accel);
                while let Ok(mut job) = jobs.recv() {
                    // Only the freshest request.
                    while let Ok(next) = jobs.try_recv() {
                        job = next;
                    }
                    if job.cancel.load(Ordering::Relaxed) {
                        continue;
                    }
                    let stages: &[(bool, bool)] = match job.mode {
                        Mode::Preview => &[(true, true)],
                        Mode::Full => &[(false, true)],
                        Mode::PreviewThenFull => &[(true, false), (false, true)],
                    };
                    for &(preview, last) in stages {
                        let Some(r) = t.run(&job, preview, last) else {
                            break;
                        };
                        if done.send(r).is_err() {
                            return;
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
            preview_px: PREVIEW_PX,
        }
    }

    /// A new request with ticket `ticket` (tickets increase); the previous one is cancelled.
    pub fn request(&mut self, doc: Arc<Document>, ticket: u64, mode: Mode) {
        self.request_with(doc, ticket, mode, false);
    }

    /// Like [`RenderWorker::request`]; `transient` — a video playback frame (the layer cache does not
    /// accumulate previous frames).
    pub fn request_with(&mut self, doc: Arc<Document>, ticket: u64, mode: Mode, transient: bool) {
        self.cancel.store(true, Ordering::Relaxed);
        self.cancel = Arc::new(AtomicBool::new(false));
        self.latest = Some(ticket);
        if let Some(tx) = &self.tx {
            let _ = tx.send(Job {
                doc,
                ticket,
                mode,
                transient,
                cancel: self.cancel.clone(),
                preview_px: self.preview_px,
            });
        }
    }

    /// The freshest ready result (older ones in the queue are dropped).
    pub fn poll(&mut self) -> Option<RenderResult> {
        let mut last = None;
        while let Ok(r) = self.rx.try_recv() {
            if r.last && self.latest == Some(r.ticket) {
                self.latest = None;
            }
            last = Some(r);
        }
        last
    }

    /// Whether a result of the last request is still expected.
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
        // A 1 px checkerboard → level ½ is grey.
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
            w.request(d.clone(), g, Mode::Full);
        }
        let r = wait(&mut w);
        assert_eq!(r.ticket, 5);
        assert!(!r.preview);
        assert!(r.errors.is_empty());
        assert_eq!(r.image.dimensions(), (512, 512));
    }

    #[test]
    fn preview_is_downscaled() {
        let mut w = RenderWorker::new(None, None);
        w.request(Arc::new(doc_with("atkinson", 2400, 1800)), 1, Mode::Preview);
        let r = wait(&mut w);
        assert!(r.preview);
        let (pw, ph) = r.image.dimensions();
        assert!(pw as u64 * ph as u64 <= PREVIEW_PX && pw < 2400);
    }

    #[test]
    fn layer_errors_reported_and_thread_survives() {
        let mut w = RenderWorker::new(None, None);
        w.request(Arc::new(doc_with("no-such-algo", 64, 64)), 1, Mode::Full);
        let r = wait(&mut w);
        assert_eq!(r.errors.len(), 1);
        w.request(Arc::new(doc_with("atkinson", 64, 64)), 2, Mode::Full);
        let r = wait(&mut w);
        assert_eq!(r.ticket, 2);
        assert!(r.errors.is_empty());
    }

    #[test]
    fn preview_then_full_delivers_both_in_order() {
        let mut w = RenderWorker::new(None, None);
        w.request(
            Arc::new(doc_with("atkinson", 2400, 1800)),
            7,
            Mode::PreviewThenFull,
        );
        let mut got = Vec::new();
        let t0 = Instant::now();
        while w.busy() || got.is_empty() {
            // Read one at a time: poll returns the freshest, so here both stages come separately
            // only if read often — we check the order and the final result.
            if let Some(r) = w.poll() {
                got.push((r.ticket, r.preview, r.last, r.image.width()));
            }
            assert!(t0.elapsed() < Duration::from_secs(60), "worker timeout");
            std::thread::sleep(Duration::from_millis(1));
        }
        let last = *got.last().unwrap();
        assert_eq!(last, (7, false, true, 2400));
        if got.len() == 2 {
            assert!(got[0].1 && !got[0].2 && got[0].3 < 2400, "{got:?}");
        }
        assert!(!w.busy());
    }
}
