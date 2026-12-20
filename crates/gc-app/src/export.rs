//! Video export on a background thread: progress, cancel, the final message.
use gc_algos::Accel;
use gc_core::Layer;
use gc_video::export::ExportJob;
use gc_video::{ExportOptions, Progress, Tools, VideoInfo};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};

pub struct Running {
    pub progress: Arc<Progress>,
    cancel: Arc<AtomicBool>,
    done: Receiver<Result<(), String>>,
    pub out: PathBuf,
}

/// How the export ended.
pub enum Outcome {
    Saved {
        file: String,
        frames_with_errors: u64,
    },
    Cancelled,
    Failed(String),
}

pub struct ExportState {
    /// The export window is open (for a photo — image export, for a video — video).
    pub open: bool,
    pub opts: ExportOptions,
    pub running: Option<Running>,
    /// Image export parameters.
    pub image: crate::image_export::ImageOptions,
    /// The last export folder (within the session).
    pub last_dir: Option<PathBuf>,
    /// For an animated photo: export the animation (not a picture).
    pub anim: bool,
    /// For a video: export one frame as a picture (not a video).
    pub still: bool,
    /// The frame for image export (photo animation or video), from 0.
    pub frame: u64,
    /// The shown frame `frame` last synced to: a different shown frame
    /// (the timeline was scrubbed) sets `frame` to it again.
    pub frame_shown: u64,
    /// Animation cycle repeats in the file.
    pub repeat: u32,
    /// The animation's frames per second in the file (`None` — the document's).
    pub anim_fps: Option<u32>,
    /// Each cycle forwards, then back.
    pub pingpong: bool,
    /// Numbered PNG frames into a folder instead of a video.
    pub png_frames: bool,
    /// The live preview in the image export window.
    pub preview: crate::export_preview::Preview,
}

/// A photo animation for export (the document is already at the needed scale).
pub struct AnimRequest {
    /// FFmpeg (not needed for PNG frames).
    pub tools: Option<Arc<Tools>>,
    pub doc: gc_core::Document,
    pub accel: Option<Arc<dyn Accel>>,
    pub out: PathBuf,
}

pub struct Request {
    pub tools: Arc<Tools>,
    pub source: PathBuf,
    pub info: VideoInfo,
    /// Frames [in, out).
    pub range: (u64, u64),
    pub layers: Vec<Layer>,
    pub accel: Option<Arc<dyn Accel>>,
    pub out: PathBuf,
    /// The cache of ready frames and the stack key.
    pub cache: Option<(Arc<gc_video::FrameCache>, gc_video::FxKey)>,
}

impl ExportState {
    pub fn start(&mut self, req: Request, repaint: Option<eframe::egui::Context>) {
        let progress = Arc::new(Progress::default());
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, done) = channel();
        let (p, c, opts, out) = (
            progress.clone(),
            cancel.clone(),
            self.opts.clone(),
            req.out.clone(),
        );
        std::thread::Builder::new()
            .name("gc-export".into())
            .spawn(move || {
                let job = ExportJob {
                    source: &req.source,
                    info: &req.info,
                    range: req.range,
                    layers: &req.layers,
                    opts: &opts,
                    out: &req.out,
                    cache: req.cache.as_ref().map(|(c, k)| (c.as_ref(), *k)),
                };
                let r = gc_video::export_video(&req.tools, &job, req.accel, &p, &c);
                let _ = tx.send(r);
                if let Some(ctx) = repaint {
                    ctx.request_repaint();
                }
            })
            .expect("spawn export thread");
        self.running = Some(Running {
            progress,
            cancel,
            done,
            out,
        });
    }

    /// Photo animation export on a background thread.
    pub fn start_anim(&mut self, req: AnimRequest, repaint: Option<eframe::egui::Context>) {
        let progress = Arc::new(Progress::default());
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, done) = channel();
        let (p, c, opts, out) = (
            progress.clone(),
            cancel.clone(),
            self.opts.clone(),
            req.out.clone(),
        );
        let (repeat, fps, pingpong, png) =
            (self.repeat, self.anim_fps, self.pingpong, self.png_frames);
        std::thread::Builder::new()
            .name("gc-export-anim".into())
            .spawn(move || {
                let job = gc_video::export::AnimJob {
                    doc: &req.doc,
                    repeat,
                    opts: &opts,
                    out: &req.out,
                    fps,
                    pingpong,
                };
                let r = match (&req.tools, png) {
                    (_, true) => gc_video::export_frames(&job, req.accel, &p, &c),
                    (Some(t), false) => gc_video::export_animation(t, &job, req.accel, &p, &c),
                    (None, false) => Err("FFmpeg".into()),
                };
                let _ = tx.send(r);
                if let Some(ctx) = repaint {
                    ctx.request_repaint();
                }
            })
            .expect("spawn export thread");
        self.running = Some(Running {
            progress,
            cancel,
            done,
            out,
        });
    }

    pub fn cancel(&self) {
        if let Some(r) = &self.running {
            r.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// (done, total) frames.
    pub fn progress(&self) -> Option<(u64, u64)> {
        self.running.as_ref().map(|r| {
            (
                r.progress.done.load(Ordering::Relaxed),
                r.progress.total.load(Ordering::Relaxed),
            )
        })
    }

    pub fn poll(&mut self) -> Option<Outcome> {
        let r = self.running.as_ref()?;
        let res = r.done.try_recv().ok()?;
        let r = self.running.take()?;
        Some(match res {
            Ok(()) => Outcome::Saved {
                file: r
                    .out
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().to_string()),
                frames_with_errors: r.progress.frames_with_errors.load(Ordering::Relaxed),
            },
            Err(_) if r.cancel.load(Ordering::Relaxed) => Outcome::Cancelled,
            Err(e) => Outcome::Failed(e),
        })
    }
}

impl Default for ExportState {
    fn default() -> Self {
        Self {
            open: false,
            opts: Default::default(),
            running: None,
            image: Default::default(),
            last_dir: None,
            anim: true,
            still: false,
            frame: 0,
            frame_shown: 0,
            repeat: 3,
            anim_fps: None,
            pingpong: false,
            png_frames: false,
            preview: Default::default(),
        }
    }
}
