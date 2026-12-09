//! Відео через зовнішній FFmpeg: пошук програм, опис файлу, читання кадрів RGBA,
//! кодування (MP4 / WebM / GIF) і експорт зі стеком шарів Glitch Craft.
pub mod cache;
pub mod disk;
pub mod encode;
pub mod export;
pub mod ffmpeg;
pub mod reader;

pub use cache::{FrameCache, FxKey, fx_key};
pub use disk::DiskCache;
pub use encode::{Encoder, ExportOptions, Format};
pub use export::{PrecacheJob, Progress, export_animation, export_video, precache};
pub use ffmpeg::{Tools, VideoInfo, probe};
pub use reader::FrameReader;

/// Розширення файлів, які відкриваються як відео.
pub const VIDEO_EXTENSIONS: &[&str] = &["mp4", "mov", "m4v", "webm", "mkv", "avi", "gif"];

pub fn is_video_path(p: &std::path::Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| VIDEO_EXTENSIONS.iter().any(|v| v.eq_ignore_ascii_case(e)))
}
