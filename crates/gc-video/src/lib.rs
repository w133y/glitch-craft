//! Video through an external FFmpeg: finding the programs, describing a file, reading RGBA frames,
//! encoding (MP4 / WebM / GIF) and exporting with the Glitch Craft layer stack.
pub mod cache;
pub mod disk;
pub mod encode;
pub mod export;
pub mod ffmpeg;
pub mod reader;

pub use cache::{FrameCache, FxKey, fx_key};
pub use disk::DiskCache;
pub use encode::{Encoder, ExportOptions, Format, GifDither};
pub use export::{
    PrecacheJob, Progress, export_animation, export_frames, export_video, frame_order, precache,
};
pub use ffmpeg::{Tools, VideoInfo, probe};
pub use reader::FrameReader;

/// File extensions that open as video.
pub const VIDEO_EXTENSIONS: &[&str] = &["mp4", "mov", "m4v", "webm", "mkv", "avi", "gif"];

pub fn is_video_path(p: &std::path::Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| VIDEO_EXTENSIONS.iter().any(|v| v.eq_ignore_ascii_case(e)))
}
