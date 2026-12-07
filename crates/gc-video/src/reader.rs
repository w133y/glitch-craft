//! Послідовне читання кадрів RGBA з певного кадру (`ffmpeg … -f rawvideo -`).
use crate::ffmpeg::{Tools, VideoInfo, quiet};
use gc_core::Image;
use std::io::Read;
use std::path::Path;
use std::process::{Child, ChildStdout, Stdio};

pub struct FrameReader {
    child: Child,
    stdout: ChildStdout,
    width: u32,
    height: u32,
    /// Індекс кадру, який поверне наступний `next_frame`.
    pub next_index: u64,
}

impl FrameReader {
    /// Почати з кадру `start`. Точний пошук: FFmpeg декодує від ключового кадру й відкидає
    /// кадри з часом < (start − ½) / fps.
    pub fn open(tools: &Tools, path: &Path, info: &VideoInfo, start: u64) -> Result<Self, String> {
        let mut cmd = quiet(&tools.ffmpeg);
        cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin"]);
        if start > 0 {
            let t = (start as f64 - 0.5) / info.fps();
            cmd.args(["-ss", &format!("{t:.6}")]);
        }
        cmd.arg("-i")
            .arg(path)
            .args([
                "-an", "-sn", "-dn", "-f", "rawvideo", "-pix_fmt", "rgba", "-",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = cmd.spawn().map_err(|e| e.to_string())?;
        let stdout = child.stdout.take().ok_or("no stdout")?;
        Ok(Self {
            child,
            stdout,
            width: info.width,
            height: info.height,
            next_index: start,
        })
    }

    pub fn next_frame(&mut self) -> Option<Image> {
        let mut buf = vec![0u8; (self.width * self.height * 4) as usize];
        self.stdout.read_exact(&mut buf).ok()?;
        self.next_index += 1;
        Image::from_raw(self.width, self.height, buf)
    }
}

impl Drop for FrameReader {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Один кадр (для перегляду на паузі).
pub fn read_frame(tools: &Tools, path: &Path, info: &VideoInfo, frame: u64) -> Option<Image> {
    FrameReader::open(tools, path, info, frame)
        .ok()?
        .next_frame()
}
