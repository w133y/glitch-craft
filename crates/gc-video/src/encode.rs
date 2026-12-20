//! Encoding RGBA frames to MP4 / WebM / GIF; the audio is taken from the source with the same trim.
use crate::ffmpeg::{Tools, quiet};
use gc_core::Image;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Stdio};
use std::thread::JoinHandle;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Mp4,
    WebM,
    Gif,
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Format::Mp4 => "mp4",
            Format::WebM => "webm",
            Format::Gif => "gif",
        }
    }
}

/// How a GIF's few colours stand in for the rest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GifDither {
    /// Nearest colours only: pixel art and dithered pictures stay exact.
    #[default]
    None,
    /// An ordered pattern: steady from frame to frame.
    Bayer,
    /// Error diffusion: smoother gradients, livelier noise.
    Diffusion,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExportOptions {
    pub format: Format,
    /// 1–100: higher is better (and a larger file).
    pub quality: u8,
    /// Frame scale 0.1–1 (nearest — dithering pixels stay crisp).
    pub scale: f32,
    /// Speed 0.25–4 (video and audio).
    pub speed: f32,
    pub audio: bool,
    /// The fps cap for GIF.
    pub gif_fps: f32,
    /// GIF palette size, 2–256.
    pub gif_colors: u32,
    pub gif_dither: GifDither,
    /// GIF: play forever (`false` — once).
    pub gif_loop: bool,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            format: Format::Mp4,
            quality: 80,
            scale: 1.0,
            speed: 1.0,
            audio: true,
            gif_fps: 15.0,
            gif_colors: 256,
            gif_dither: GifDither::None,
            gif_loop: true,
        }
    }
}

/// Audio for the result: the source file and the segment (seconds).
pub struct AudioSource {
    pub path: PathBuf,
    pub start: f64,
    pub duration: f64,
}

pub struct Encoder {
    child: Child,
    stdin: Option<ChildStdin>,
    stderr: Option<JoinHandle<String>>,
    frame_bytes: usize,
    pub out: PathBuf,
}

/// atempo supports 0.5–2: longer factors are chained.
fn atempo(mut speed: f32) -> String {
    let mut parts = Vec::new();
    while speed > 2.0 {
        parts.push("atempo=2.0".to_string());
        speed /= 2.0;
    }
    while speed < 0.5 {
        parts.push("atempo=0.5".to_string());
        speed /= 0.5;
    }
    parts.push(format!("atempo={speed:.4}"));
    parts.join(",")
}

impl Encoder {
    /// `fps` — the source frame rate (num, den).
    pub fn start(
        tools: &Tools,
        out: &Path,
        width: u32,
        height: u32,
        fps: (u32, u32),
        opts: &ExportOptions,
        audio: Option<AudioSource>,
    ) -> Result<Self, String> {
        let speed = opts.speed.clamp(0.25, 4.0) as f64;
        let rate = fps.0 as f64 / fps.1.max(1) as f64 * speed;
        let q = opts.quality.clamp(1, 100) as f64;
        let mut cmd = quiet(&tools.ffmpeg);
        cmd.args(["-y", "-hide_banner", "-loglevel", "error", "-nostdin"])
            .args(["-f", "rawvideo", "-pix_fmt", "rgba"])
            .args(["-s", &format!("{width}x{height}")])
            .args(["-framerate", &format!("{rate:.6}")])
            .args(["-i", "-"]);
        let audio = audio.filter(|_| opts.audio && opts.format != Format::Gif);
        if let Some(a) = &audio {
            cmd.args(["-ss", &format!("{:.6}", a.start)])
                .args(["-t", &format!("{:.6}", a.duration)])
                .arg("-i")
                .arg(&a.path)
                .args(["-map", "0:v", "-map", "1:a?"]);
            if (speed - 1.0).abs() > 1e-3 {
                cmd.args(["-filter:a", &atempo(speed as f32)]);
            }
        }
        let mut vf = Vec::new();
        if opts.scale < 0.999 {
            let s = opts.scale.clamp(0.05, 1.0);
            vf.push(format!(
                "scale=max(2\\,trunc(iw*{s:.4})):max(2\\,trunc(ih*{s:.4})):flags=neighbor"
            ));
        }
        match opts.format {
            Format::Mp4 | Format::WebM => {
                // yuv420p requires even sides: we pad rather than scale.
                vf.push("pad=ceil(iw/2)*2:ceil(ih/2)*2".into());
                cmd.args(["-vf", &vf.join(",")]);
            }
            Format::Gif => {
                let fps = opts.gif_fps.clamp(1.0, 50.0);
                vf.push(format!("fps={fps:.3}"));
                let colors = opts.gif_colors.clamp(2, 256);
                let dither = match opts.gif_dither {
                    GifDither::None => "none",
                    GifDither::Bayer => "bayer:bayer_scale=3",
                    GifDither::Diffusion => "sierra2_4a",
                };
                let chain = format!(
                    "{},split[a][b];[a]palettegen=max_colors={colors}:stats_mode=full[p];[b][p]paletteuse=dither={dither}",
                    vf.join(",")
                );
                let repeat = if opts.gif_loop { "0" } else { "-1" };
                cmd.args(["-filter_complex", &chain, "-loop", repeat]);
            }
        }
        match opts.format {
            Format::Mp4 => {
                // An H.264 encoder if available (LGPL builds of FFmpeg lack libx264).
                if tools.has_encoder("libx264") {
                    let crf = (40.0 - q * 0.3).round();
                    cmd.args(["-c:v", "libx264", "-preset", "medium"])
                        .args(["-crf", &format!("{crf}")]);
                } else if tools.has_encoder("h264_mf") {
                    let kbps = 2000.0 + q * 200.0;
                    cmd.args(["-c:v", "h264_mf", "-b:v", &format!("{kbps:.0}k")]);
                } else if tools.has_encoder("libopenh264") {
                    let kbps = 2000.0 + q * 200.0;
                    cmd.args(["-c:v", "libopenh264", "-b:v", &format!("{kbps:.0}k")]);
                } else {
                    let qv = (31.0 - q * 0.29).round().max(1.0);
                    cmd.args(["-c:v", "mpeg4", "-q:v", &format!("{qv}")]);
                }
                cmd.args(["-pix_fmt", "yuv420p", "-movflags", "+faststart"]);
                if audio.is_some() {
                    cmd.args(["-c:a", "aac", "-b:a", "192k"]);
                }
            }
            Format::WebM => {
                let crf = (50.0 - q * 0.35).round();
                cmd.args(["-c:v", "libvpx-vp9", "-b:v", "0"])
                    .args(["-crf", &format!("{crf}")])
                    .args(["-row-mt", "1", "-deadline", "good", "-cpu-used", "4"])
                    .args(["-pix_fmt", "yuv420p"]);
                if audio.is_some() {
                    cmd.args(["-c:a", "libopus", "-b:a", "160k"]);
                }
            }
            Format::Gif => {}
        }
        if audio.is_some() {
            cmd.arg("-shortest");
        }
        cmd.arg(out)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        let mut child = cmd.spawn().map_err(|e| e.to_string())?;
        let stdin = child.stdin.take();
        let mut err = child.stderr.take().ok_or("no stderr")?;
        let stderr = std::thread::spawn(move || {
            let mut s = String::new();
            let _ = err.read_to_string(&mut s);
            s
        });
        Ok(Self {
            child,
            stdin,
            stderr: Some(stderr),
            frame_bytes: (width * height * 4) as usize,
            out: out.to_path_buf(),
        })
    }

    pub fn write_frame(&mut self, img: &Image) -> Result<(), String> {
        if img.as_raw().len() != self.frame_bytes {
            return Err("frame size mismatch".into());
        }
        let stdin = self.stdin.as_mut().ok_or("encoder closed")?;
        stdin.write_all(img.as_raw()).map_err(|_| self.error_text())
    }

    fn error_text(&mut self) -> String {
        self.stdin = None;
        let _ = self.child.wait();
        let s = self
            .stderr
            .take()
            .and_then(|h| h.join().ok())
            .unwrap_or_default();
        if s.trim().is_empty() {
            "ffmpeg failed".into()
        } else {
            s.trim().to_string()
        }
    }

    pub fn finish(mut self) -> Result<(), String> {
        self.stdin = None;
        let status = self.child.wait().map_err(|e| e.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err(self.error_text())
        }
    }

    /// Abort and remove the unfinished file.
    pub fn abort(mut self) {
        self.stdin = None;
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(&self.out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atempo_chains_out_of_range_speeds() {
        assert_eq!(atempo(1.5), "atempo=1.5000");
        assert_eq!(atempo(4.0), "atempo=2.0,atempo=2.0000");
        assert_eq!(atempo(0.25), "atempo=0.5,atempo=0.5000");
    }
}
