//! Autosave: documents with unsaved changes are written every half a minute into
//! `%APPDATA%\GlitchCraft\autosave`, and once more when their tab or the app closes, so a closed
//! or crashed project can be opened again ("File → Recover unsaved…").
//!
//! Each running app holds a locked `sessions/<id>.lock`. A lock file that nobody holds at start
//! means that session ended without closing: its documents are offered for recovery at once.
//! A document saved the usual way leaves autosave (it is safe in its own file).
use crate::state::DocTab;
use gc_core::Image;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How often a changed document is written.
pub const INTERVAL: Duration = Duration::from_secs(30);
/// How many autosaved documents are kept, and for how long.
const KEEP: usize = 30;
const KEEP_DAYS: u64 = 14;
const THUMB: u32 = 160;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Meta {
    pub title: String,
    /// The document's own project file, if it had one.
    pub path: Option<PathBuf>,
    /// Seconds since 1970.
    pub saved: u64,
    pub session: String,
    pub width: u32,
    pub height: u32,
    pub layers: usize,
    /// A video document: the file and the place in it (the saved source is just the frame).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video: Option<VideoMeta>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VideoMeta {
    pub path: PathBuf,
    pub frame: u64,
    pub in_point: u64,
    pub out_point: u64,
}

/// An autosaved document: `<stem>.gcraft`, `<stem>.json` and `<stem>.png` (thumbnail).
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub stem: String,
    pub meta: Meta,
}

struct Saved {
    edits: u64,
    at: Instant,
    /// The thumbnail is written (the first autosave may come before the first render).
    thumb: bool,
}

pub struct Autosave {
    dir: Option<PathBuf>,
    session: String,
    /// Held exclusively while the app runs.
    lock: Option<std::fs::File>,
    saved: HashMap<u64, Saved>,
    writing: Vec<JoinHandle<()>>,
    pub interval: Duration,
    /// Turned off in the settings: nothing is written (what was found at start stays).
    pub paused: bool,
    /// Documents left by a session that did not close (found at start).
    pub crashed: Vec<Entry>,
}

impl Default for Autosave {
    fn default() -> Self {
        Self::disabled()
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl Autosave {
    /// No folder: nothing is written (tests, no settings folder).
    pub fn disabled() -> Self {
        Self {
            dir: None,
            session: String::new(),
            lock: None,
            saved: HashMap::new(),
            writing: Vec::new(),
            interval: INTERVAL,
            paused: false,
            crashed: Vec::new(),
        }
    }

    pub fn default_dir() -> Option<PathBuf> {
        crate::palettes::config_dir().map(|d| d.join("autosave"))
    }

    /// Start a session in `dir`: old entries are trimmed, those of crashed sessions found.
    pub fn open(dir: Option<PathBuf>) -> Self {
        let Some(dir) = dir else {
            return Self::disabled();
        };
        let sessions = dir.join("sessions");
        if std::fs::create_dir_all(&sessions).is_err() {
            return Self::disabled();
        }
        // Sessions whose lock nobody holds have ended; one that ended cleanly removed its lock.
        let mut dead = Vec::new();
        for e in std::fs::read_dir(&sessions).into_iter().flatten().flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "lock")
                && let Ok(f) = std::fs::OpenOptions::new().write(true).open(&p)
                && f.try_lock().is_ok()
            {
                drop(f);
                let _ = std::fs::remove_file(&p);
                if let Some(s) = p.file_stem() {
                    dead.push(s.to_string_lossy().to_string());
                }
            }
        }
        let session = format!("{}-{}", now(), std::process::id());
        let lock = std::fs::File::create(sessions.join(format!("{session}.lock")))
            .ok()
            .filter(|f| f.try_lock().is_ok());
        let mut a = Self {
            dir: Some(dir),
            session,
            lock,
            ..Self::disabled()
        };
        a.prune();
        a.crashed = a
            .entries()
            .into_iter()
            .filter(|e| dead.contains(&e.meta.session))
            .collect();
        a
    }

    pub fn enabled(&self) -> bool {
        self.dir.is_some()
    }

    /// It writes: there is a folder and the settings did not turn it off.
    pub fn active(&self) -> bool {
        self.enabled() && !self.paused
    }

    fn stem(&self, uid: u64) -> String {
        format!("{}-{uid}", self.session)
    }

    /// All autosaved documents, newest first.
    pub fn entries(&self) -> Vec<Entry> {
        let Some(dir) = &self.dir else {
            return Vec::new();
        };
        let mut v: Vec<Entry> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let p = e.path();
                if p.extension()? != "json" {
                    return None;
                }
                let stem = p.file_stem()?.to_string_lossy().to_string();
                let meta: Meta = serde_json::from_str(&std::fs::read_to_string(&p).ok()?).ok()?;
                dir.join(format!("{stem}.gcraft"))
                    .exists()
                    .then_some(Entry { stem, meta })
            })
            .collect();
        v.sort_by_key(|a| std::cmp::Reverse(a.meta.saved));
        v
    }

    /// Entries other than the documents open in this session right now.
    pub fn recoverable(&self, tabs: &[DocTab]) -> Vec<Entry> {
        let open: Vec<String> = tabs.iter().map(|t| self.stem(t.uid)).collect();
        self.entries()
            .into_iter()
            .filter(|e| !open.contains(&e.stem))
            .collect()
    }

    pub fn project_file(&self, e: &Entry) -> Option<PathBuf> {
        self.dir
            .as_ref()
            .map(|d| d.join(format!("{}.gcraft", e.stem)))
    }

    pub fn thumb_file(&self, e: &Entry) -> Option<PathBuf> {
        self.dir.as_ref().map(|d| d.join(format!("{}.png", e.stem)))
    }

    fn remove_stem(&mut self, stem: &str) {
        let Some(dir) = &self.dir else { return };
        for ext in ["gcraft", "json", "png"] {
            let _ = std::fs::remove_file(dir.join(format!("{stem}.{ext}")));
        }
        self.crashed.retain(|e| e.stem != stem);
    }

    pub fn remove(&mut self, e: &Entry) {
        self.wait();
        self.remove_stem(&e.stem);
    }

    /// Remove every entry except the documents open now.
    pub fn clear(&mut self, tabs: &[DocTab]) {
        for e in self.recoverable(tabs) {
            self.remove(&e);
        }
    }

    /// Keep the newest `KEEP` entries not older than `KEEP_DAYS`.
    fn prune(&mut self) {
        let old = now().saturating_sub(KEEP_DAYS * 24 * 3600);
        for (i, e) in self.entries().into_iter().enumerate() {
            if i >= KEEP || e.meta.saved < old {
                self.remove_stem(&e.stem);
            }
        }
    }

    /// Write the documents changed since their last autosave (at most once per `interval`); drop
    /// the entries of documents that were saved the usual way.
    pub fn tick(&mut self, tabs: &[DocTab], thumbs: &dyn Fn(u64) -> Option<std::sync::Arc<Image>>) {
        if !self.enabled() {
            return;
        }
        self.writing.retain(|h| !h.is_finished());
        for t in tabs {
            let entry = self.saved.get(&t.uid);
            if !t.dirty {
                if entry.is_some() {
                    self.saved.remove(&t.uid);
                    let stem = self.stem(t.uid);
                    self.wait();
                    self.remove_stem(&stem);
                }
                continue;
            }
            // Off in the settings: no copies while working (closing a tab still keeps one).
            if self.paused {
                continue;
            }
            let due = entry.is_none_or(|s| s.edits != t.edits() && s.at.elapsed() >= self.interval);
            if due {
                self.write(t, thumbs(t.uid), false);
            } else if entry.is_some_and(|s| !s.thumb) {
                self.add_thumb(t.uid, thumbs(t.uid));
            }
        }
    }

    /// Write a document now and wait (its tab or the app is closing).
    pub fn flush(&mut self, t: &DocTab, thumb: Option<std::sync::Arc<Image>>) {
        if !self.enabled() || !t.dirty {
            return;
        }
        if self.saved.get(&t.uid).is_some_and(|s| s.edits == t.edits()) {
            self.add_thumb(t.uid, thumb);
            return;
        }
        self.write(t, thumb, true);
        self.wait();
    }

    /// A thumbnail for an entry written without one.
    fn add_thumb(&mut self, uid: u64, thumb: Option<std::sync::Arc<Image>>) {
        let (Some(dir), Some(img)) = (self.dir.clone(), thumb) else {
            return;
        };
        let stem = self.stem(uid);
        if let Some(s) = self.saved.get_mut(&uid).filter(|s| !s.thumb) {
            s.thumb = true;
            write_thumb(&dir, &stem, &img);
        }
    }

    fn write(&mut self, t: &DocTab, thumb: Option<std::sync::Arc<Image>>, now_: bool) {
        let Some(dir) = self.dir.clone() else { return };
        let stem = self.stem(t.uid);
        let meta = Meta {
            title: t.title.clone(),
            path: t
                .path
                .clone()
                .filter(|p| p.extension().is_some_and(|e| e == "gcraft")),
            saved: now(),
            session: self.session.clone(),
            width: t.doc.width,
            height: t.doc.height,
            layers: t.doc.layers.len(),
            video: t.video.as_ref().map(|v| VideoMeta {
                path: v.path.clone(),
                frame: v.frame,
                in_point: v.in_point,
                out_point: v.out_point,
            }),
        };
        let doc = t.doc.clone();
        self.saved.insert(
            t.uid,
            Saved {
                edits: t.edits(),
                at: Instant::now(),
                thumb: thumb.is_some(),
            },
        );
        let job = move || {
            let _ = write_entry(&dir, &stem, &doc, &meta, thumb.as_deref());
        };
        if now_ {
            job();
        } else {
            self.writing.push(std::thread::spawn(job));
        }
    }

    /// Wait for the writes in progress.
    pub fn wait(&mut self) {
        for h in self.writing.drain(..) {
            let _ = h.join();
        }
    }

    /// A clean exit: the session lock goes, so its entries are not taken for a crash.
    pub fn shutdown(&mut self) {
        self.wait();
        if let (Some(dir), Some(_)) = (&self.dir, self.lock.take()) {
            let _ =
                std::fs::remove_file(dir.join("sessions").join(format!("{}.lock", self.session)));
        }
    }
}

fn write_thumb(dir: &Path, stem: &str, img: &Image) {
    let s = (THUMB as f32 / img.width().max(img.height()).max(1) as f32).min(1.0);
    let (w, h) = (
        ((img.width() as f32 * s) as u32).max(1),
        ((img.height() as f32 * s) as u32).max(1),
    );
    let small = image::imageops::thumbnail(img, w, h);
    let _ = small.save(dir.join(format!("{stem}.png")));
}

/// The project goes through a temporary file, so a write cut short never spoils the last good
/// copy; the description is written last.
fn write_entry(
    dir: &Path,
    stem: &str,
    doc: &gc_core::Document,
    meta: &Meta,
    thumb: Option<&Image>,
) -> Result<(), String> {
    let tmp = dir.join(format!("{stem}.gcraft.tmp"));
    let f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
    gc_core::project::save(doc, std::io::BufWriter::new(f)).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, dir.join(format!("{stem}.gcraft"))).map_err(|e| e.to_string())?;
    if let Some(img) = thumb {
        write_thumb(dir, stem, img);
    }
    let json = serde_json::to_string_pretty(meta).map_err(|e| e.to_string())?;
    std::fs::write(dir.join(format!("{stem}.json")), json).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gc_core::Document;

    #[test]
    fn video_documents_keep_their_file_and_old_entries_still_load() {
        let meta = Meta {
            title: "clip.mp4".into(),
            path: None,
            saved: 1,
            session: "s".into(),
            width: 4,
            height: 4,
            layers: 1,
            video: Some(VideoMeta {
                path: PathBuf::from("C:/v/clip.mp4"),
                frame: 12,
                in_point: 3,
                out_point: 40,
            }),
        };
        let j = serde_json::to_string(&meta).unwrap();
        assert_eq!(serde_json::from_str::<Meta>(&j).unwrap(), meta);
        let old =
            r#"{"title":"a","path":null,"saved":1,"session":"s","width":4,"height":4,"layers":0}"#;
        assert_eq!(serde_json::from_str::<Meta>(old).unwrap().video, None);
    }

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("gc-autosave-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn tab() -> DocTab {
        let mut t = DocTab::new(Document::new(Image::new(12, 8)), "pic.png");
        t.add_effect("atkinson");
        t
    }

    #[test]
    fn writes_changed_documents_and_forgets_saved_ones() {
        let dir = temp("tick");
        let mut a = Autosave::open(Some(dir.clone()));
        let none = |_| None;
        let mut t = tab();
        assert!(t.dirty);
        a.tick(std::slice::from_ref(&t), &none);
        a.wait();
        let e = a.entries();
        assert_eq!(e.len(), 1);
        assert_eq!((e[0].meta.title.as_str(), e[0].meta.layers), ("pic.png", 1));
        // Open in this session: not offered for recovery.
        assert!(a.recoverable(std::slice::from_ref(&t)).is_empty());
        assert_eq!(a.recoverable(&[]).len(), 1);
        // The project opens back.
        let f = std::fs::File::open(a.project_file(&e[0]).unwrap()).unwrap();
        let (doc, _) = gc_core::project::load(std::io::BufReader::new(f)).unwrap();
        assert_eq!(doc.layers.len(), 1);
        // A new edit waits for the interval; a flush writes at once.
        t.add_effect("atkinson");
        a.tick(std::slice::from_ref(&t), &none);
        a.wait();
        assert_eq!(a.entries()[0].meta.layers, 1);
        a.flush(&t, Some(std::sync::Arc::new(Image::new(400, 200))));
        assert_eq!(a.entries()[0].meta.layers, 2);
        assert!(a.thumb_file(&a.entries()[0]).unwrap().exists());
        // Saved the usual way — the entry goes.
        t.dirty = false;
        a.tick(std::slice::from_ref(&t), &none);
        assert!(a.entries().is_empty());
        a.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_session_that_did_not_close_is_offered_for_recovery() {
        let dir = temp("crash");
        let t = tab();
        // A session "crashes": its lock is released without a clean exit.
        let mut first = Autosave::open(Some(dir.clone()));
        first.flush(&t, None);
        drop(first.lock.take());
        // A session that closed cleanly is not a crash.
        let mut clean = Autosave::open(Some(dir.clone()));
        assert_eq!(clean.crashed.len(), 1);
        let mut t2 = tab();
        t2.title = "other".into();
        clean.flush(&t2, None);
        clean.shutdown();
        let again = Autosave::open(Some(dir.clone()));
        assert!(again.crashed.is_empty(), "already offered once");
        assert_eq!(
            again.entries().len(),
            2,
            "both stay recoverable from the menu"
        );
        // A running session's lock is held: its documents are not taken for a crash.
        let live = Autosave::open(Some(dir.clone()));
        let other = Autosave::open(Some(dir.clone()));
        assert!(other.crashed.is_empty());
        drop((live, other));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
