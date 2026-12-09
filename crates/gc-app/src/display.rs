//! Sharp downscaling for display: at zoom < 100 % a separate thread recomputes the render
//! result to exactly the on-screen size (physical pixels) with a smoothing filter. The canvas
//! draws this copy pixel for pixel — without stretching a copy halved in size, which
//! blurred the image. While the copy is being computed (wheel zooming), pyramid levels
//! are shown.
use gc_core::Image;
use image::imageops::{FilterType, resize};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Condvar, Mutex};

/// (tab, generation of the shown render, width, height in physical pixels).
pub type Key = (u64, u64, u32, u32);

#[derive(Default)]
struct Slot {
    job: Option<(Key, Arc<Image>)>,
    closed: bool,
}

pub struct DisplayWorker {
    slot: Arc<(Mutex<Slot>, Condvar)>,
    rx: Receiver<(Key, Image)>,
    /// The last requested key (a repeat is not queued).
    requested: Option<Key>,
}

/// High-quality downscaling to `w`×`h`: Catmull-Rom, scaled by the downscale factor
/// (smooths fine dithering patterns without moiré and keeps edges sharp).
pub fn downscale(img: &Image, w: u32, h: u32) -> Image {
    resize(img, w.max(1), h.max(1), FilterType::CatmullRom)
}

impl DisplayWorker {
    pub fn new(repaint: Option<eframe::egui::Context>) -> Self {
        let slot: Arc<(Mutex<Slot>, Condvar)> = Arc::default();
        let (tx, rx) = channel();
        let s = slot.clone();
        std::thread::Builder::new()
            .name("gc-display".into())
            .spawn(move || {
                loop {
                    let (key, img) = {
                        let (m, cv) = &*s;
                        let mut g = m.lock().expect("slot");
                        loop {
                            if g.closed {
                                return;
                            }
                            if let Some(j) = g.job.take() {
                                break j;
                            }
                            g = cv.wait(g).expect("slot");
                        }
                    };
                    let out = downscale(&img, key.2, key.3);
                    if tx.send((key, out)).is_err() {
                        return;
                    }
                    if let Some(c) = &repaint {
                        c.request_repaint();
                    }
                }
            })
            .ok();
        Self {
            slot,
            rx,
            requested: None,
        }
    }

    /// Request a copy; a new request replaces a previous one not yet taken.
    pub fn request(&mut self, key: Key, img: Arc<Image>) {
        if self.requested == Some(key) {
            return;
        }
        self.requested = Some(key);
        let (m, cv) = &*self.slot;
        m.lock().expect("slot").job = Some((key, img));
        cv.notify_one();
    }

    /// Ready copies (older than the current request too — the key check discards them).
    pub fn poll(&mut self) -> Option<(Key, Image)> {
        let mut last = None;
        while let Ok(r) = self.rx.try_recv() {
            last = Some(r);
        }
        last
    }
}

impl Drop for DisplayWorker {
    fn drop(&mut self) {
        let (m, cv) = &*self.slot;
        if let Ok(mut g) = m.lock() {
            g.closed = true;
        }
        cv.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fine_checkerboard_becomes_even_grey() {
        // A 1 px checkerboard (the worst case for moiré) at 37 % — flat grey.
        let img = Image::from_fn(400, 300, |x, y| {
            let v = if (x + y) % 2 == 0 { 255 } else { 0 };
            image::Rgba([v, v, v, 255])
        });
        let out = downscale(&img, 148, 111);
        assert_eq!(out.dimensions(), (148, 111));
        for p in out.pixels().skip(500).take(2000) {
            assert!((p.0[0] as i32 - 128).abs() < 12, "{:?}", p.0);
        }
    }

    #[test]
    fn worker_returns_requested_size() {
        let mut w = DisplayWorker::new(None);
        let img = Arc::new(Image::from_pixel(100, 80, image::Rgba([9, 9, 9, 255])));
        w.request((1, 1, 50, 40), img);
        let t0 = std::time::Instant::now();
        loop {
            if let Some((k, im)) = w.poll() {
                assert_eq!(k, (1, 1, 50, 40));
                assert_eq!(im.dimensions(), (50, 40));
                break;
            }
            assert!(t0.elapsed().as_secs() < 10);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
}
