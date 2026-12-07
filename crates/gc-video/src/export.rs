//! Експорт: кадри джерела → стек шарів документа → кодер.
use crate::encode::{AudioSource, Encoder, ExportOptions};
use crate::ffmpeg::{Tools, VideoInfo};
use crate::reader::FrameReader;
use gc_algos::{Accel, Renderer};
use gc_core::{Document, Image, Layer};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

#[derive(Default)]
pub struct Progress {
    pub done: AtomicU64,
    pub total: AtomicU64,
    /// Кадри, де якийсь шар не застосувався.
    pub frames_with_errors: AtomicU64,
}

pub struct ExportJob<'a> {
    pub source: &'a Path,
    pub info: &'a VideoInfo,
    /// Кадри [in, out).
    pub range: (u64, u64),
    pub layers: &'a [Layer],
    pub opts: &'a ExportOptions,
    pub out: &'a Path,
}

pub fn export_video(
    tools: &Tools,
    job: &ExportJob,
    accel: Option<Arc<dyn Accel>>,
    progress: &Progress,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let (a, b) = job.range;
    let b = b.min(job.info.frames).max(a + 1);
    progress.total.store(b - a, Ordering::Relaxed);
    progress.done.store(0, Ordering::Relaxed);
    let mut reader = FrameReader::open(tools, job.source, job.info, a)?;
    let audio = job.info.has_audio.then(|| AudioSource {
        path: job.source.to_path_buf(),
        start: job.info.frame_time(a),
        duration: job.info.frame_time(b) - job.info.frame_time(a),
    });
    let mut enc = Encoder::start(
        tools,
        job.out,
        job.info.width,
        job.info.height,
        (job.info.fps_num, job.info.fps_den),
        job.opts,
        audio,
    )?;
    let mut r = Renderer::new(256 << 20);
    r.set_accel(accel);
    let mut doc = Document {
        width: job.info.width,
        height: job.info.height,
        source: Image::new(1, 1),
        layers: job.layers.to_vec(),
        next_id: 1,
    };
    for _ in a..b {
        if cancel.load(Ordering::Relaxed) {
            enc.abort();
            return Err("cancelled".into());
        }
        // Коротше, ніж обіцяв контейнер — просто завершуємо.
        let Some(frame) = reader.next_frame() else {
            break;
        };
        doc.source = frame;
        let Some(out) = r.render_cancellable(&doc, cancel) else {
            enc.abort();
            return Err("cancelled".into());
        };
        if !out.errors.is_empty() {
            progress.frames_with_errors.fetch_add(1, Ordering::Relaxed);
        }
        enc.write_frame(&out.image)?;
        // Кадри не повторюються — кеш лише заважає.
        r.clear();
        progress.done.fetch_add(1, Ordering::Relaxed);
    }
    enc.finish()
}
