//! Video in a tab: a background frame reader thread (seek / playback) and the timeline state.
use gc_core::Image;
use gc_video::{FrameReader, Tools, VideoInfo, reader::read_frame};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, SyncSender, TryRecvError, channel, sync_channel};
use std::time::{Duration, Instant};

enum Cmd {
    Seek(u64),
    /// Frames [from, end); after `end` — again from `loop_from`, or the end.
    Play {
        from: u64,
        end: u64,
        loop_from: Option<u64>,
        /// The proxy frame size (FFmpeg downscales) or `None` — full resolution.
        proxy: Option<(u32, u32)>,
    },
    Stop,
}

enum Msg {
    Frame {
        epoch: u64,
        /// The sequence number from the start of playback (counting repeats).
        seq: u64,
        index: u64,
        image: Arc<Image>,
    },
    End {
        epoch: u64,
        seq: u64,
    },
}

/// A thread that decodes frames via FFmpeg. Each command has an "epoch": stale frames are dropped.
struct Player {
    tx: Sender<(u64, Cmd)>,
    rx: Receiver<Msg>,
    epoch: u64,
}

impl Player {
    fn new(
        tools: Arc<Tools>,
        path: PathBuf,
        info: VideoInfo,
        repaint: Option<eframe::egui::Context>,
    ) -> Self {
        let (tx, cmds) = channel::<(u64, Cmd)>();
        // A small queue: the decoder runs a few frames ahead of the display.
        let (out, rx) = sync_channel::<Msg>(4);
        std::thread::Builder::new()
            .name("gc-video".into())
            .spawn(move || run(&tools, &path, &info, &cmds, &out, repaint))
            .expect("spawn video thread");
        Self { tx, rx, epoch: 0 }
    }

    fn send(&mut self, cmd: Cmd) {
        self.epoch += 1;
        let _ = self.tx.send((self.epoch, cmd));
        // Free the queue so the thread does not wait on a full channel.
        while self.rx.try_recv().is_ok() {}
    }
}

/// How many bytes of the last decoded frames to keep for stepping back.
const RECENT_BYTES: usize = 96 << 20;

/// The last decoded frames (newer at the end), at most [`RECENT_BYTES`] (but at least one).
#[derive(Default)]
struct Recent(std::collections::VecDeque<(u64, Arc<Image>)>);

impl Recent {
    fn get(&self, k: u64) -> Option<Arc<Image>> {
        self.0
            .iter()
            .find(|(i, _)| *i == k)
            .map(|(_, im)| im.clone())
    }

    fn push(&mut self, k: u64, im: &Arc<Image>) {
        self.0.retain(|(i, _)| *i != k);
        self.0.push_back((k, im.clone()));
        let bytes = |q: &std::collections::VecDeque<(u64, Arc<Image>)>| -> usize {
            q.iter().map(|(_, im)| im.as_raw().len()).sum()
        };
        while self.0.len() > 1 && bytes(&self.0) > RECENT_BYTES {
            self.0.pop_front();
        }
    }
}

/// Frame `k` for a seek: from the recent ones, by reading ahead with the open reader (up to ~2 s) or with a new
/// reader. After the call `parked` stands right after frame `k`.
fn seek_frame(
    tools: &Tools,
    path: &std::path::Path,
    info: &VideoInfo,
    parked: &mut Option<FrameReader>,
    recent: &mut Recent,
    k: u64,
) -> Option<Arc<Image>> {
    if let Some(im) = recent.get(k) {
        return Some(im);
    }
    let ahead = (info.fps() * 2.0).ceil() as u64;
    let full = (info.width, info.height);
    let reusable = parked
        .as_ref()
        .is_some_and(|r| r.dimensions() == full && r.next_index <= k && k - r.next_index <= ahead);
    // The open reader may have reached the end of the file — then one more try with a new one.
    for reuse in [true, false] {
        if reuse && !reusable {
            continue;
        }
        if !reuse {
            *parked = FrameReader::open(tools, path, info, k).ok();
        }
        let r = parked.as_mut()?;
        let mut ok = true;
        while ok && r.next_index < k {
            ok = r.skip_frame();
        }
        if ok && let Some(f) = r.next_frame() {
            let im = Arc::new(f);
            recent.push(k, &im);
            return Some(im);
        }
        *parked = None;
    }
    None
}

fn run(
    tools: &Tools,
    path: &std::path::Path,
    info: &VideoInfo,
    cmds: &Receiver<(u64, Cmd)>,
    out: &SyncSender<Msg>,
    repaint: Option<eframe::egui::Context>,
) {
    let wake = || {
        if let Some(c) = &repaint {
            c.request_repaint();
        }
    };
    // (epoch, reader, end, where the repeat starts, counter)
    let mut playing: Option<(u64, FrameReader, u64, Option<u64>, u64)> = None;
    let mut proxy_size = None;
    // The reader after a seek / pause: the next forward seek or "keep playing" continues it.
    let mut parked: Option<FrameReader> = None;
    let mut recent = Recent::default();
    loop {
        let next = if playing.is_some() {
            match cmds.try_recv() {
                Ok(c) => Some(c),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => return,
            }
        } else {
            match cmds.recv() {
                Ok(c) => Some(c),
                Err(_) => return,
            }
        };
        if let Some((mut epoch, mut cmd)) = next {
            // Collapse a series of seeks (dragging the playhead) to the last one.
            while let Ok((e, c)) = cmds.try_recv() {
                (epoch, cmd) = (e, c);
            }
            if let Some((_, r, ..)) = playing.take() {
                parked = Some(r);
            }
            match cmd {
                Cmd::Seek(k) => {
                    if let Some(image) = seek_frame(tools, path, info, &mut parked, &mut recent, k)
                    {
                        let _ = out.send(Msg::Frame {
                            epoch,
                            seq: 0,
                            index: k,
                            image,
                        });
                        wake();
                    }
                }
                Cmd::Play {
                    from,
                    end,
                    loop_from,
                    proxy,
                } => {
                    proxy_size = proxy;
                    let size = proxy.unwrap_or((info.width, info.height));
                    let r = match parked.take() {
                        Some(r) if r.next_index == from && r.dimensions() == size => Ok(r),
                        other => {
                            // The full-size reader stays for seeking.
                            parked = other.filter(|r| r.dimensions() == (info.width, info.height));
                            FrameReader::open_scaled(tools, path, info, from, proxy)
                        }
                    };
                    if let Ok(r) = r {
                        playing = Some((epoch, r, end, loop_from, 0));
                    }
                }
                Cmd::Stop => {}
            }
            continue;
        }
        let Some((epoch, reader, end, loop_from, seq)) = &mut playing else {
            continue;
        };
        let frame = if reader.next_index < *end {
            let index = reader.next_index;
            reader.next_frame().map(|f| (index, Arc::new(f)))
        } else {
            None
        };
        match frame {
            Some((index, image)) => {
                if image.dimensions() == (info.width, info.height) {
                    recent.push(index, &image);
                }
                let m = Msg::Frame {
                    epoch: *epoch,
                    seq: *seq,
                    index,
                    image,
                };
                *seq += 1;
                if out.send(m).is_err() {
                    return;
                }
                wake();
            }
            None => match loop_from
                .and_then(|l| FrameReader::open_scaled(tools, path, info, l, proxy_size).ok())
            {
                Some(r) => *reader = r,
                None => {
                    let _ = out.send(Msg::End {
                        epoch: *epoch,
                        seq: *seq,
                    });
                    wake();
                    playing = None;
                }
            },
        }
    }
}

/// A tab's video: source, trim, current frame, playback.
pub struct VideoTab {
    pub path: PathBuf,
    pub info: VideoInfo,
    pub tools: Arc<Tools>,
    /// The frame currently in `doc.source`.
    pub frame: u64,
    /// Trim: the first and last frames (inclusive).
    pub in_point: u64,
    pub out_point: u64,
    pub looping: bool,
    pub speed: f32,
    /// The playback reference point: (instant, speed).
    clock: Option<(Instant, f32)>,
    /// A message that arrived before its time.
    early: Option<Msg>,
    /// The last requested seek frame (so requests are not duplicated).
    wanted: Option<u64>,
    player: Player,
    /// The proxy frame size for playback (for large videos), otherwise `None`.
    pub proxy: Option<(u32, u32)>,
    /// The last shown frame is a proxy (a full one is needed after stopping).
    proxy_shown: bool,
    /// The effect stack key for the frame cache: (edit counter, GPU, key).
    fx: Option<(u64, bool, gc_video::FxKey)>,
    /// Background preparation of frames into the cache.
    pub precache: Option<Precache>,
}

/// Background preparation of frames [in, out] into the cache (cancelled when dropped).
pub struct Precache {
    pub fx: gc_video::FxKey,
    pub progress: Arc<gc_video::Progress>,
    cancel: Arc<std::sync::atomic::AtomicBool>,
    done: Arc<std::sync::atomic::AtomicBool>,
}

impl Precache {
    pub fn finished(&self) -> bool {
        self.done.load(std::sync::atomic::Ordering::Relaxed)
    }
}

impl Drop for Precache {
    fn drop(&mut self) {
        self.cancel
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

impl VideoTab {
    pub fn new(
        tools: Arc<Tools>,
        path: PathBuf,
        info: VideoInfo,
        repaint: Option<eframe::egui::Context>,
    ) -> Self {
        let player = Player::new(tools.clone(), path.clone(), info.clone(), repaint);
        let big = info.width as u64 * info.height as u64 > crate::worker::PREVIEW_PX * 3 / 2;
        let proxy = big.then(|| {
            crate::preview::scaled_dims(info.width, info.height, crate::worker::PREVIEW_PX)
        });
        Self {
            proxy,
            proxy_shown: false,
            out_point: info.frames.saturating_sub(1),
            path,
            tools,
            frame: 0,
            in_point: 0,
            looping: true,
            speed: 1.0,
            clock: None,
            early: None,
            wanted: None,
            player,
            info,
            fx: None,
            precache: None,
        }
    }

    /// The document's effect stack key for the frame cache; `edits` — the tab's edit counter
    /// (recomputed only when it changed).
    pub fn fx_key(&mut self, doc: &gc_core::Document, edits: u64, gpu: bool) -> gc_video::FxKey {
        if let Some((e, g, k)) = self.fx
            && e == edits
            && g == gpu
        {
            return k;
        }
        // The key is the effect stack and the video itself (path, size, file modification time): otherwise two videos
        // with the same layers would share frames, and the disk cache would mix up files between runs.
        let meta = std::fs::metadata(&self.path).ok();
        let mut h = blake3::Hasher::new();
        h.update(&gc_video::fx_key(doc));
        h.update(self.path.to_string_lossy().as_bytes());
        h.update(&meta.as_ref().map_or(0, |m| m.len()).to_le_bytes());
        let mtime = meta
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos());
        h.update(&mtime.to_le_bytes());
        let mut k = *h.finalize().as_bytes();
        // GPU and CPU may differ by ±1 — different cache entries.
        k[0] ^= gpu as u8;
        self.fx = Some((edits, gpu, k));
        k
    }

    /// Start preparing the trim frames into the cache (the previous preparation is cancelled).
    pub fn start_precache(
        &mut self,
        layers: Vec<gc_core::Layer>,
        fx: gc_video::FxKey,
        cache: Arc<gc_video::FrameCache>,
        accel: Option<Arc<dyn gc_algos::Accel>>,
        repaint: Option<eframe::egui::Context>,
    ) {
        let progress = Arc::new(gc_video::Progress::default());
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (tools, path, info) = (self.tools.clone(), self.path.clone(), self.info.clone());
        let range = (self.in_point, self.out_point + 1);
        let (p, c, d) = (progress.clone(), cancel.clone(), done.clone());
        let spawned = std::thread::Builder::new()
            .name("gc-precache".into())
            .spawn(move || {
                gc_video::precache(
                    &tools,
                    &gc_video::PrecacheJob {
                        source: &path,
                        info: &info,
                        range,
                        layers: &layers,
                        cache: (&cache, fx),
                    },
                    accel,
                    &p,
                    &c,
                );
                d.store(true, std::sync::atomic::Ordering::Relaxed);
                if let Some(ctx) = repaint {
                    ctx.request_repaint();
                }
            });
        self.precache = spawned.is_ok().then_some(Precache {
            fx,
            progress,
            cancel,
            done,
        });
    }

    pub fn playing(&self) -> bool {
        self.clock.is_some()
    }

    pub fn last_frame(&self) -> u64 {
        self.info.frames.saturating_sub(1)
    }

    /// Show frame `k` (the frame arrives asynchronously; see [`VideoTab::poll`]).
    pub fn seek(&mut self, k: u64) {
        let k = k.min(self.last_frame());
        self.clock = None;
        self.early = None;
        if self.wanted != Some(k) {
            self.wanted = Some(k);
            self.player.send(Cmd::Seek(k));
        }
    }

    pub fn step(&mut self, d: i64) {
        let base = self.wanted.unwrap_or(self.frame);
        self.seek(base.saturating_add_signed(d));
    }

    pub fn play(&mut self) {
        if self.playing() {
            return;
        }
        // From the trim end — again from the start.
        let from = if self.frame >= self.out_point || self.frame < self.in_point {
            self.in_point
        } else {
            self.frame + 1
        };
        self.wanted = None;
        self.early = None;
        self.player.send(Cmd::Play {
            from,
            end: self.out_point + 1,
            loop_from: self.looping.then_some(self.in_point),
            proxy: self.proxy,
        });
        self.clock = Some((Instant::now(), self.speed));
    }

    pub fn pause(&mut self) {
        if self.playing() {
            self.clock = None;
            self.early = None;
            self.player.send(Cmd::Stop);
            self.full_after_proxy();
        }
    }

    /// After proxy playback — request the current frame at full resolution.
    fn full_after_proxy(&mut self) {
        if self.proxy_shown {
            self.proxy_shown = false;
            self.wanted = None;
            self.seek(self.frame);
        }
    }

    pub fn toggle(&mut self) {
        if self.playing() {
            self.pause();
        } else {
            self.play();
        }
    }

    /// Change the playback settings "on the fly".
    pub fn restart_if_playing(&mut self) {
        if self.playing() {
            self.pause();
            self.play();
        }
    }

    pub fn set_in(&mut self, k: u64) {
        self.in_point = k.min(self.out_point);
        self.restart_if_playing();
    }

    pub fn set_out(&mut self, k: u64) {
        self.out_point = k.clamp(self.in_point, self.last_frame());
        self.restart_if_playing();
    }

    /// The frame due to be shown now (or `None`), and when to check again.
    pub fn poll(&mut self) -> (Option<Arc<Image>>, Option<Duration>) {
        let epoch = self.player.epoch;
        let rate = self.info.fps() * self.clock.map_or(1.0, |c| c.1 as f64);
        let due = self
            .clock
            .map(|(t, _)| (t.elapsed().as_secs_f64() * rate) as u64);
        let mut show: Option<(u64, Arc<Image>)> = None;
        let mut next_in = None;
        let mut ended = false;
        loop {
            let m = match self.early.take() {
                Some(m) => m,
                None => match self.player.rx.try_recv() {
                    Ok(m) => m,
                    Err(_) => break,
                },
            };
            let (e, seq) = match &m {
                Msg::Frame { epoch, seq, .. } | Msg::End { epoch, seq } => (*epoch, *seq),
            };
            if e != epoch {
                continue;
            }
            if let (Some(due), Some((t, _))) = (due, self.clock)
                && seq > due
            {
                // Too early: show it on time.
                let at = Duration::from_secs_f64(seq as f64 / rate);
                next_in = Some(at.saturating_sub(t.elapsed()));
                self.early = Some(m);
                break;
            }
            match m {
                Msg::Frame { index, image, .. } => show = Some((index, image)),
                Msg::End { .. } => {
                    self.clock = None;
                    ended = true;
                }
            }
        }
        if self.playing() && next_in.is_none() {
            next_in = Some(Duration::from_secs_f64((1.0 / rate).min(0.05)));
        }
        let img = show.map(|(index, image)| {
            self.frame = index;
            if self.wanted == Some(index) {
                self.wanted = None;
            }
            self.proxy_shown = image.dimensions() != (self.info.width, self.info.height);
            image
        });
        if ended {
            self.full_after_proxy();
        }
        (img, next_in)
    }

    /// The time of frame `k` as `mm:ss.ms`.
    pub fn timecode(&self, k: u64) -> String {
        let t = self.info.frame_time(k);
        let m = (t / 60.0).floor();
        format!("{:02}:{:06.3}", m as u64, t - m * 60.0)
    }

    /// Wait for the needed frame (for tests).
    pub fn wait_frame(&mut self, timeout: Duration) -> Option<Arc<Image>> {
        let t0 = Instant::now();
        while t0.elapsed() < timeout {
            if let (Some(img), _) = self.poll()
                && self.wanted.is_none()
            {
                return Some(img);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    }
}

/// Open a video as a new tab (the first frame is the document source).
pub fn open_video(
    tools: Arc<Tools>,
    path: &std::path::Path,
    repaint: Option<eframe::egui::Context>,
) -> Result<crate::state::DocTab, String> {
    let info = gc_video::probe(&tools, path)?;
    let first = read_frame(&tools, path, &info, 0).ok_or("cannot decode the first frame")?;
    let title = path
        .file_name()
        .map_or_else(|| "video".into(), |n| n.to_string_lossy().to_string());
    let mut tab = crate::state::DocTab::new(gc_core::Document::new(first), &title);
    tab.video = Some(VideoTab::new(tools, path.to_path_buf(), info, repaint));
    Ok(tab)
}
