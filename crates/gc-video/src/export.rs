//! Export: source frames → the document's layer stack → the encoder.
use crate::cache::{FrameCache, FxKey};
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
    /// Frames where some layer failed to apply.
    pub frames_with_errors: AtomicU64,
}

pub struct ExportJob<'a> {
    pub source: &'a Path,
    pub info: &'a VideoInfo,
    /// Frames [in, out).
    pub range: (u64, u64),
    pub layers: &'a [Layer],
    pub opts: &'a ExportOptions,
    pub out: &'a Path,
    /// Ready frames: taken from here, new ones are put here.
    pub cache: Option<(&'a FrameCache, FxKey)>,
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
        source: Image::new(1, 1).into(),
        layers: job.layers.to_vec(),
        next_id: 1,
        anim: Default::default(),
    };
    for k in a..b {
        if cancel.load(Ordering::Relaxed) {
            enc.abort();
            return Err("cancelled".into());
        }
        if let Some((c, fx)) = &job.cache
            && let Some((img, _)) = c.get(fx, k, true)
        {
            if !reader.skip_frame() {
                break;
            }
            enc.write_frame(&img)?;
            progress.done.fetch_add(1, Ordering::Relaxed);
            continue;
        }
        // Shorter than the container promised — just finish.
        let Some(frame) = reader.next_frame() else {
            break;
        };
        doc.source = frame.into();
        let Some(out) = r.render_cancellable(&doc, cancel) else {
            enc.abort();
            return Err("cancelled".into());
        };
        if !out.errors.is_empty() {
            progress.frames_with_errors.fetch_add(1, Ordering::Relaxed);
        } else if let Some((c, fx)) = &job.cache {
            c.insert(*fx, k, &out.image, true);
        }
        enc.write_frame(&out.image)?;
        // Frames do not repeat — the cache only gets in the way.
        r.clear();
        progress.done.fetch_add(1, Ordering::Relaxed);
    }
    enc.finish()
}

/// Prepare frames [in, out) into the cache (existing ones are skipped). `progress.done` — how many
/// frames are done. Returns `false` if cancelled.
pub struct PrecacheJob<'a> {
    pub source: &'a Path,
    pub info: &'a VideoInfo,
    /// Frames [in, out).
    pub range: (u64, u64),
    pub layers: &'a [Layer],
    pub cache: (&'a FrameCache, FxKey),
}

pub fn precache(
    tools: &Tools,
    job: &PrecacheJob,
    accel: Option<Arc<dyn Accel>>,
    progress: &Progress,
    cancel: &AtomicBool,
) -> bool {
    let PrecacheJob {
        source,
        info,
        range,
        layers,
        cache,
    } = *job;
    let (a, b) = range;
    let b = b.min(info.frames).max(a + 1);
    progress.total.store(b - a, Ordering::Relaxed);
    progress.done.store(0, Ordering::Relaxed);
    let (c, fx) = cache;
    let Some(first) = (a..b).find(|&k| !c.contains(&fx, k, true)) else {
        progress.done.store(b - a, Ordering::Relaxed);
        return true;
    };
    progress.done.store(first - a, Ordering::Relaxed);
    let Ok(mut reader) = FrameReader::open(tools, source, info, first) else {
        return false;
    };
    let mut r = Renderer::new(256 << 20);
    r.set_accel(accel);
    let mut doc = Document {
        width: info.width,
        height: info.height,
        source: Image::new(1, 1).into(),
        layers: layers.to_vec(),
        next_id: 1,
        anim: Default::default(),
    };
    for k in first..b {
        if cancel.load(Ordering::Relaxed) {
            return false;
        }
        if c.contains(&fx, k, true) {
            if !reader.skip_frame() {
                break;
            }
        } else {
            let Some(frame) = reader.next_frame() else {
                break;
            };
            doc.source = frame.into();
            let Some(out) = r.render_cancellable(&doc, cancel) else {
                return false;
            };
            if out.errors.is_empty() {
                c.insert(fx, k, &out.image, true);
            }
            r.clear();
        }
        progress.done.fetch_add(1, Ordering::Relaxed);
    }
    true
}

/// A photo animation for export.
pub struct AnimJob<'a> {
    pub doc: &'a Document,
    /// How many times in a row to write the cycle.
    pub repeat: u32,
    pub opts: &'a ExportOptions,
    pub out: &'a Path,
}

/// Photo animation export: the document's cycle frames (`repeat` times in a row) → the encoder.
pub fn export_animation(
    tools: &Tools,
    job: &AnimJob,
    accel: Option<Arc<dyn Accel>>,
    progress: &Progress,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let (doc, repeat, out) = (job.doc, job.repeat, job.out);
    let frames = doc.anim.frames();
    let repeat = repeat.clamp(1, 100);
    let total = frames as u64 * repeat as u64;
    progress.total.store(total, Ordering::Relaxed);
    progress.done.store(0, Ordering::Relaxed);
    let mut opts = job.opts.clone();
    opts.audio = false;
    opts.speed = 1.0;
    if opts.format == crate::Format::Gif {
        opts.gif_fps = doc.anim.fps() as f32;
    }
    let mut enc = Encoder::start(
        tools,
        out,
        doc.width,
        doc.height,
        (doc.anim.fps(), 1),
        &opts,
        None,
    )?;
    let mut r = Renderer::new(512 << 20);
    r.set_accel(accel);
    let mut d = doc.clone();
    for _ in 0..repeat {
        for k in 0..frames {
            if cancel.load(Ordering::Relaxed) {
                enc.abort();
                return Err("cancelled".into());
            }
            d.layers.clone_from(&doc.layers);
            gc_algos::anim::apply_frame(&mut d.layers, doc.anim, k);
            let Some(img) = r.render_cancellable(&d, cancel) else {
                enc.abort();
                return Err("cancelled".into());
            };
            if !img.errors.is_empty() {
                progress.frames_with_errors.fetch_add(1, Ordering::Relaxed);
            }
            enc.write_frame(&img.image)?;
            progress.done.fetch_add(1, Ordering::Relaxed);
        }
    }
    enc.finish()
}
