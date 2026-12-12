//! Finding `ffmpeg` / `ffprobe` and describing a video file.
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

#[derive(Debug)]
pub struct Tools {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
    encoders: OnceLock<HashSet<String>>,
    major: OnceLock<Option<u32>>,
}

/// The major version from the first line of `ffmpeg -version` ("ffmpeg version n7.1 …",
/// "ffmpeg version 4.4.2-0ubuntu0.22.04.1 …"); `None` for git builds and the unknown.
fn major_version(text: &str) -> Option<u32> {
    let v = text.lines().next()?.split_whitespace().nth(2)?;
    let v = v.strip_prefix('n').unwrap_or(v);
    let digits: String = v.chars().take_while(char::is_ascii_digit).collect();
    if digits.is_empty() || !v[digits.len()..].starts_with('.') {
        return None;
    }
    digits.parse().ok()
}

fn exe_name(base: &str) -> String {
    if cfg!(windows) {
        format!("{base}.exe")
    } else {
        base.to_string()
    }
}

/// A command without a console window (a GUI app would otherwise flash black windows).
pub fn quiet(program: &Path) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c.stdin(Stdio::null());
    c
}

impl Tools {
    fn in_dir(dir: &Path) -> Option<Self> {
        let ffmpeg = dir.join(exe_name("ffmpeg"));
        let ffprobe = dir.join(exe_name("ffprobe"));
        (ffmpeg.is_file() && ffprobe.is_file()).then(|| Self {
            ffmpeg,
            ffprobe,
            encoders: OnceLock::new(),
            major: OnceLock::new(),
        })
    }

    /// Order: `GC_FFMPEG` (a folder or a path to ffmpeg), the app folder (and `ffmpeg/bin` in it),
    /// PATH, then the usual install folders that an app started from the macOS Finder or a
    /// Linux desktop menu may not have on its PATH (Homebrew, MacPorts, /usr/local).
    pub fn locate() -> Option<Self> {
        let mut dirs: Vec<PathBuf> = Vec::new();
        if let Some(v) = std::env::var_os("GC_FFMPEG") {
            let p = PathBuf::from(v);
            dirs.push(if p.is_file() {
                p.parent().map(Path::to_path_buf).unwrap_or_default()
            } else {
                p
            });
        }
        if let Some(d) = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(Path::to_path_buf))
        {
            dirs.push(d.join("ffmpeg").join("bin"));
            dirs.push(d.join("ffmpeg"));
            dirs.push(d);
        }
        if let Some(path) = std::env::var_os("PATH") {
            dirs.extend(std::env::split_paths(&path));
        }
        if cfg!(unix) {
            for d in [
                "/opt/homebrew/bin",
                "/usr/local/bin",
                "/opt/local/bin",
                "/usr/bin",
            ] {
                dirs.push(PathBuf::from(d));
            }
        }
        dirs.iter().find_map(|d| Self::in_dir(d))
    }

    /// The names of available encoders (`ffmpeg -encoders`), cached.
    pub fn encoders(&self) -> &HashSet<String> {
        self.encoders.get_or_init(|| {
            let out = quiet(&self.ffmpeg)
                .args(["-hide_banner", "-encoders"])
                .output();
            let Ok(out) = out else {
                return HashSet::new();
            };
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .filter_map(|l| {
                    let mut it = l.split_whitespace();
                    let flags = it.next()?;
                    let name = it.next()?;
                    (flags.len() == 6 && !flags.contains('=')).then(|| name.to_string())
                })
                .collect()
        })
    }

    pub fn has_encoder(&self, name: &str) -> bool {
        self.encoders().contains(name)
    }

    /// The options that pass frames through at their own timestamps: `-fps_mode` from FFmpeg 5.1
    /// on, `-vsync` before (Ubuntu 22.04 and Debian 11 still ship 4.x).
    pub fn passthrough_args(&self) -> [&'static str; 2] {
        let major = *self.major.get_or_init(|| {
            let out = quiet(&self.ffmpeg).arg("-version").output().ok()?;
            major_version(&String::from_utf8_lossy(&out.stdout))
        });
        match major {
            Some(m) if m < 5 => ["-vsync", "passthrough"],
            _ => ["-fps_mode", "passthrough"],
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct VideoInfo {
    /// The frame size after auto-rotation.
    pub width: u32,
    pub height: u32,
    pub fps_num: u32,
    pub fps_den: u32,
    /// The frame count (from the container or duration × fps).
    pub frames: u64,
    pub duration: f64,
    pub has_audio: bool,
}

impl VideoInfo {
    pub fn fps(&self) -> f64 {
        self.fps_num as f64 / self.fps_den.max(1) as f64
    }

    pub fn frame_time(&self, frame: u64) -> f64 {
        frame as f64 / self.fps()
    }
}

fn rational(s: &str) -> Option<(u32, u32)> {
    let (a, b) = s.split_once('/').unwrap_or((s, "1"));
    let (a, b) = (a.trim().parse::<u32>().ok()?, b.trim().parse::<u32>().ok()?);
    (a > 0 && b > 0).then_some((a, b))
}

fn num(v: &serde_json::Value) -> Option<f64> {
    match v {
        serde_json::Value::String(s) => s.parse().ok(),
        serde_json::Value::Number(n) => n.as_f64(),
        _ => None,
    }
}

pub fn probe(tools: &Tools, path: &Path) -> Result<VideoInfo, String> {
    let out = quiet(&tools.ffprobe)
        .args([
            "-v",
            "error",
            "-print_format",
            "json",
            "-show_streams",
            "-show_format",
        ])
        .arg(path)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    let j: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    let streams = j["streams"].as_array().cloned().unwrap_or_default();
    let v = streams
        .iter()
        .find(|s| s["codec_type"] == "video" && s["disposition"]["attached_pic"] != 1)
        .ok_or("no video stream")?;
    let (mut width, mut height) = (
        v["width"].as_u64().ok_or("no width")? as u32,
        v["height"].as_u64().ok_or("no height")? as u32,
    );
    // FFmpeg rotates frames automatically — the size too.
    let rotation = v["side_data_list"]
        .as_array()
        .and_then(|l| l.iter().find_map(|d| num(&d["rotation"])))
        .or_else(|| num(&v["tags"]["rotate"]))
        .unwrap_or(0.0);
    if (rotation.abs() as i64) % 180 == 90 {
        std::mem::swap(&mut width, &mut height);
    }
    let (fps_num, fps_den) = v["avg_frame_rate"]
        .as_str()
        .and_then(rational)
        .or_else(|| v["r_frame_rate"].as_str().and_then(rational))
        .unwrap_or((25, 1));
    let duration = num(&v["duration"])
        .or_else(|| num(&j["format"]["duration"]))
        .unwrap_or(0.0);
    let fps = fps_num as f64 / fps_den as f64;
    let frames = num(&v["nb_frames"])
        .filter(|&n| n > 0.0)
        .map(|n| n as u64)
        .unwrap_or_else(|| (duration * fps).round().max(1.0) as u64);
    Ok(VideoInfo {
        width,
        height,
        fps_num,
        fps_den,
        frames,
        duration,
        has_audio: streams.iter().any(|s| s["codec_type"] == "audio"),
    })
}

#[cfg(test)]
mod tests {
    use super::major_version;

    #[test]
    fn ffmpeg_versions_are_read_from_the_banner() {
        let v = |s| major_version(s);
        assert_eq!(
            v("ffmpeg version 4.4.2-0ubuntu0.22.04.1 Copyright (c)"),
            Some(4)
        );
        assert_eq!(v("ffmpeg version n7.1 Copyright (c) 2000-2024"), Some(7));
        assert_eq!(
            v("ffmpeg version 8.0.1-full_build-www.gyan.dev Copyright"),
            Some(8)
        );
        assert_eq!(v("ffmpeg version N-118000-gabc Copyright"), None);
        assert_eq!(v("ffmpeg version 2024-05-01-git-abc Copyright"), None);
        assert_eq!(v(""), None);
    }
}
