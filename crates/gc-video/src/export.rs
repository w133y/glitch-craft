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
    /// Frames per second of the file (`None` — the document's); the cycle keeps its length.
    pub fps: Option<u32>,
    /// Each cycle forwards, then back.
    pub pingpong: bool,
}

impl AnimJob<'_> {
    /// The timing the frames are rendered at.
    pub fn anim(&self) -> gc_core::Animation {
        let mut a = self.doc.anim;
        if let Some(f) = self.fps {
            a.fps = f.clamp(1, 60);
        }
        a
    }

    /// The cycle frames in the order they are written (once).
    pub fn order(&self) -> Vec<u32> {
        frame_order(self.anim().frames(), self.pingpong)
    }

    /// How many frames the file holds.
    pub fn total(&self) -> u64 {
        self.order().len() as u64 * self.repeat.clamp(1, 100) as u64
    }
}

/// Frames `0..n`; ping-pong adds the way back without repeating the ends.
pub fn frame_order(n: u32, pingpong: bool) -> Vec<u32> {
    let mut v: Vec<u32> = (0..n.max(1)).collect();
    if pingpong && n > 2 {
        v.extend((1..n - 1).rev());
    }
    v
}

/// Render the frames of `job` one by one into `sink`.
fn render_frames(
    job: &AnimJob,
    accel: Option<Arc<dyn Accel>>,
    progress: &Progress,
    cancel: &AtomicBool,
    mut sink: impl FnMut(u64, &gc_core::Image) -> Result<(), String>,
) -> Result<(), String> {
    let (doc, anim) = (job.doc, job.anim());
    let order = job.order();
    progress.total.store(job.total(), Ordering::Relaxed);
    progress.done.store(0, Ordering::Relaxed);
    let mut r = Renderer::new(512 << 20);
    r.set_accel(accel);
    let mut d = doc.clone();
    let mut n = 0u64;
    for _ in 0..job.repeat.clamp(1, 100) {
        for &k in &order {
            if cancel.load(Ordering::Relaxed) {
                return Err("cancelled".into());
            }
            d.layers.clone_from(&doc.layers);
            gc_algos::anim::apply_frame(&mut d.layers, anim, k);
            let Some(img) = r.render_cancellable(&d, cancel) else {
                return Err("cancelled".into());
            };
            if !img.errors.is_empty() {
                progress.frames_with_errors.fetch_add(1, Ordering::Relaxed);
            }
            sink(n, &img.image)?;
            n += 1;
            progress.done.fetch_add(1, Ordering::Relaxed);
        }
    }
    Ok(())
}

/// The animation as numbered PNG frames in the folder `job.out` (no FFmpeg needed).
pub fn export_frames(
    job: &AnimJob,
    accel: Option<Arc<dyn Accel>>,
    progress: &Progress,
    cancel: &AtomicBool,
) -> Result<(), String> {
    std::fs::create_dir_all(job.out).map_err(|e| e.to_string())?;
    let digits = job.total().max(1).to_string().len().max(4);
    let s = job.opts.scale.clamp(0.05, 1.0);
    render_frames(job, accel, progress, cancel, |n, img| {
        let img = if s < 0.999 {
            let (w, h) = (
                ((img.width() as f32 * s) as u32).max(1),
                ((img.height() as f32 * s) as u32).max(1),
            );
            image::imageops::resize(img, w, h, image::imageops::FilterType::Nearest)
        } else {
            img.clone()
        };
        img.save(job.out.join(format!("frame_{:0digits$}.png", n + 1)))
            .map_err(|e| e.to_string())
    })
}

/// Photo animation export: the document's cycle frames (`repeat` times in a row) → the encoder.
pub fn export_animation(
    tools: &Tools,
    job: &AnimJob,
    accel: Option<Arc<dyn Accel>>,
    progress: &Progress,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let (doc, out, anim) = (job.doc, job.out, job.anim());
    let mut opts = job.opts.clone();
    opts.audio = false;
    opts.speed = 1.0;
    if opts.format == crate::Format::Gif {
        opts.gif_fps = anim.fps() as f32;
    }
    let mut enc = Encoder::start(
        tools,
        out,
        doc.width,
        doc.height,
        (anim.fps(), 1),
        &opts,
        None,
    )?;
    match render_frames(job, accel, progress, cancel, |_, img| enc.write_frame(img)) {
        Ok(()) => enc.finish(),
        Err(e) => {
            enc.abort();
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ping_pong_goes_back_without_repeating_the_ends() {
        assert_eq!(frame_order(4, false), [0, 1, 2, 3]);
        assert_eq!(frame_order(4, true), [0, 1, 2, 3, 2, 1]);
        assert_eq!(frame_order(2, true), [0, 1]);
        assert_eq!(frame_order(0, true), [0]);
    }

    #[test]
    fn png_frames_need_no_ffmpeg() {
        let dir = std::env::temp_dir().join(format!("gc-frames-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut doc = Document::new(gc_core::Image::from_pixel(
            8,
            6,
            image::Rgba([9, 9, 9, 255]),
        ));
        (doc.anim.duration, doc.anim.fps) = (1.0, 4);
        let opts = ExportOptions {
            scale: 0.5,
            ..Default::default()
        };
        let job = AnimJob {
            doc: &doc,
            repeat: 2,
            opts: &opts,
            out: &dir,
            fps: Some(8),
            pingpong: true,
        };
        // 8 frames a second for a second, there and back (14), twice.
        assert_eq!(job.total(), 28);
        export_frames(&job, None, &Progress::default(), &AtomicBool::new(false)).unwrap();
        let n = std::fs::read_dir(&dir).unwrap().count();
        assert_eq!(n, 28);
        let first = image::open(dir.join("frame_0001.png")).unwrap();
        assert_eq!((first.width(), first.height()), (4, 3));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
