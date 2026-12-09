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
        Self::open_scaled(tools, path, info, start, None)
    }

    /// Як [`FrameReader::open`], але кадри зменшує сам FFmpeg до `size` (проксі для
    /// відтворення великих відео: менше даних через канал і без зменшення в програмі).
    pub fn open_scaled(
        tools: &Tools,
        path: &Path,
        info: &VideoInfo,
        start: u64,
        size: Option<(u32, u32)>,
    ) -> Result<Self, String> {
        let (width, height) = size.unwrap_or((info.width, info.height));
        let mut cmd = quiet(&tools.ffmpeg);
        cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin"]);
        if start > 0 {
            let t = (start as f64 - 0.5) / info.fps();
            cmd.args(["-ss", &format!("{t:.6}")]);
        }
        cmd.arg("-i")
            .arg(path)
            // Кадри як є: інакше після пошуку вихід «вирівнюється» під сталу частоту й перший
            // кадр дублюється — далі все зсунуто на кадр.
            .args(["-an", "-sn", "-dn"])
            .args(
                size.map(|(w, h)| ["-vf".to_string(), format!("scale={w}:{h}:flags=area")])
                    .into_iter()
                    .flatten(),
            )
            .args([
                "-fps_mode",
                "passthrough",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgba",
                "-",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = cmd.spawn().map_err(|e| e.to_string())?;
        let stdout = child.stdout.take().ok_or("no stdout")?;
        Ok(Self {
            child,
            stdout,
            width,
            height,
            next_index: start,
        })
    }

    /// Розмір кадрів, які повертає читач.
    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Пропустити кадр без виділення пам'яті під зображення.
    pub fn skip_frame(&mut self) -> bool {
        let n = self.width as u64 * self.height as u64 * 4;
        let got = std::io::copy(&mut (&mut self.stdout).take(n), &mut std::io::sink()).unwrap_or(0);
        if got == n {
            self.next_index += 1;
        }
        got == n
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
