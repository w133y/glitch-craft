//! Sequential reading of RGBA frames from a given frame (`ffmpeg … -f rawvideo -`).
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
    /// The index of the frame the next `next_frame` will return.
    pub next_index: u64,
}

impl FrameReader {
    /// Start at frame `start`. An exact seek: FFmpeg decodes from the keyframe and drops
    /// frames with time < (start − ½) / fps.
    pub fn open(tools: &Tools, path: &Path, info: &VideoInfo, start: u64) -> Result<Self, String> {
        Self::open_scaled(tools, path, info, start, None)
    }

    /// Like [`FrameReader::open`], but FFmpeg itself downscales the frames to `size` (a proxy for
    /// playing large videos: less data through the pipe and no downscaling in the app).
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
            // Frames as they are: otherwise after a seek the output is "aligned" to a constant rate and the first
            // frame is duplicated — everything after is shifted by a frame.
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

    /// The size of the frames the reader returns.
    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Skip a frame without allocating memory for the image.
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

/// One frame (for viewing while paused).
pub fn read_frame(tools: &Tools, path: &Path, info: &VideoInfo, frame: u64) -> Option<Image> {
    FrameReader::open(tools, path, info, frame)
        .ok()?
        .next_frame()
}
