//! The disk cache of ready frames: compressed full-resolution frames in files
//! `<folder>/<effect key>/<frame>.gcf`. It survives an app restart; the limit is bytes on disk,
//! the oldest are evicted. Writing happens on a background thread.
use crate::cache::{FxKey, Packed};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};

const EXT: &str = "gcf";

/// A frame queued for writing.
type Job = (FxKey, u64, Arc<Packed>);

#[derive(Default)]
struct State {
    index: HashMap<(FxKey, u64), (u64, u64)>,
    pending: HashSet<(FxKey, u64)>,
    used: u64,
    limit: u64,
    tick: u64,
}

struct Shared {
    dir: PathBuf,
    state: Mutex<State>,
    queued: AtomicUsize,
}

impl Shared {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn file(&self, fx: &FxKey, frame: u64) -> PathBuf {
        self.dir.join(hex(fx)).join(format!("{frame}.{EXT}"))
    }

    /// Remove the oldest until we fit the limit.
    fn evict(&self, g: &mut State) {
        while g.used > g.limit {
            let Some((k, (bytes, _))) = g
                .index
                .iter()
                .min_by_key(|(_, (_, t))| *t)
                .map(|(k, v)| (*k, *v))
            else {
                break;
            };
            g.index.remove(&k);
            g.used -= bytes;
            let _ = std::fs::remove_file(self.file(&k.0, k.1));
        }
    }

    fn write(&self, fx: FxKey, frame: u64, packed: &Packed) {
        let path = self.file(&fx, frame);
        let bytes = packed.encode();
        let len = bytes.len() as u64;
        let ok = path
            .parent()
            .is_some_and(|d| std::fs::create_dir_all(d).is_ok())
            && {
                let tmp = path.with_extension("tmp");
                std::fs::write(&tmp, &bytes).is_ok() && std::fs::rename(&tmp, &path).is_ok()
            };
        let mut g = self.lock();
        g.pending.remove(&(fx, frame));
        if ok && len <= g.limit {
            g.tick += 1;
            let tick = g.tick;
            if let Some((old, _)) = g.index.insert((fx, frame), (len, tick)) {
                g.used -= old;
            }
            g.used += len;
            self.evict(&mut g);
        } else if ok {
            let _ = std::fs::remove_file(&path);
        }
    }
}

fn hex(fx: &FxKey) -> String {
    fx.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Option<FxKey> {
    if s.len() != 64 {
        return None;
    }
    let mut k = [0u8; 32];
    for (i, b) in k.iter_mut().enumerate() {
        *b = u8::from_str_radix(s.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(k)
}

/// The frame cache on disk.
pub struct DiskCache {
    shared: Arc<Shared>,
    tx: Mutex<Option<Sender<Job>>>,
}

impl DiskCache {
    /// A cache in folder `dir` (created on the first write) with a `limit` byte limit. Existing files
    /// are picked up; the ones with the oldest modification time are evicted first.
    pub fn open(dir: impl Into<PathBuf>, limit: u64) -> Self {
        let dir = dir.into();
        let mut files = Vec::new();
        for d in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let Some(fx) = d.file_name().to_str().and_then(unhex) else {
                continue;
            };
            for f in std::fs::read_dir(d.path()).into_iter().flatten().flatten() {
                let p = f.path();
                let frame = p
                    .extension()
                    .filter(|e| *e == EXT)
                    .and_then(|_| p.file_stem()?.to_str()?.parse::<u64>().ok());
                let meta = f.metadata().ok();
                match (frame, meta) {
                    (Some(frame), Some(m)) => {
                        files.push((m.modified().ok(), fx, frame, m.len()));
                    }
                    // Unfinished temporary files of the previous run.
                    _ if p.extension().is_some_and(|e| e == "tmp") => {
                        let _ = std::fs::remove_file(&p);
                    }
                    _ => {}
                }
            }
        }
        files.sort_by_key(|f| f.0);
        let mut st = State {
            limit,
            ..Default::default()
        };
        for (_, fx, frame, len) in files {
            st.tick += 1;
            st.index.insert((fx, frame), (len, st.tick));
            st.used += len;
        }
        let shared = Arc::new(Shared {
            dir,
            state: Mutex::new(st),
            queued: AtomicUsize::new(0),
        });
        {
            let mut g = shared.lock();
            shared.evict(&mut g);
        }
        Self {
            shared,
            tx: Mutex::new(None),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.shared.dir
    }

    pub fn contains(&self, fx: &FxKey, frame: u64) -> bool {
        self.shared.lock().index.contains_key(&(*fx, frame))
    }

    /// The frames of stack `fx` that are on disk.
    pub fn frames(&self, fx: &FxKey) -> Vec<u64> {
        let mut v: Vec<u64> = self
            .shared
            .lock()
            .index
            .keys()
            .filter(|(f, _)| f == fx)
            .map(|(_, k)| *k)
            .collect();
        v.sort_unstable();
        v
    }

    /// Read a frame (a corrupt file is removed from the cache).
    pub fn get(&self, fx: &FxKey, frame: u64) -> Option<Packed> {
        {
            let mut g = self.shared.lock();
            g.tick += 1;
            let tick = g.tick;
            g.index.get_mut(&(*fx, frame))?.1 = tick;
        }
        let path = self.shared.file(fx, frame);
        let p = std::fs::read(&path).ok().and_then(|b| Packed::decode(&b));
        if p.is_none() {
            let mut g = self.shared.lock();
            if let Some((len, _)) = g.index.remove(&(*fx, frame)) {
                g.used -= len;
            }
            let _ = std::fs::remove_file(&path);
        }
        p
    }

    /// Write a frame in the background (if it is not there yet).
    pub fn put(&self, fx: FxKey, frame: u64, packed: Arc<Packed>) {
        {
            let mut g = self.shared.lock();
            if g.limit == 0 || g.index.contains_key(&(fx, frame)) || !g.pending.insert((fx, frame))
            {
                return;
            }
        }
        let mut tx = self.tx.lock().unwrap_or_else(|e| e.into_inner());
        if tx.is_none() {
            let (s, r) = channel::<Job>();
            let shared = self.shared.clone();
            let spawned = std::thread::Builder::new()
                .name("gc-disk-cache".into())
                .spawn(move || {
                    for (fx, frame, p) in r {
                        shared.write(fx, frame, &p);
                        shared.queued.fetch_sub(1, Ordering::AcqRel);
                    }
                });
            if spawned.is_err() {
                self.shared.lock().pending.remove(&(fx, frame));
                return;
            }
            *tx = Some(s);
        }
        self.shared.queued.fetch_add(1, Ordering::AcqRel);
        if tx
            .as_ref()
            .is_some_and(|s| s.send((fx, frame, packed)).is_err())
        {
            self.shared.queued.fetch_sub(1, Ordering::AcqRel);
            self.shared.lock().pending.remove(&(fx, frame));
        }
    }

    /// Wait until all queued frames are written.
    pub fn flush(&self) {
        while self.shared.queued.load(Ordering::Acquire) > 0 {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    pub fn used(&self) -> u64 {
        self.shared.lock().used
    }

    pub fn limit(&self) -> u64 {
        self.shared.lock().limit
    }

    pub fn set_limit(&self, limit: u64) {
        let mut g = self.shared.lock();
        g.limit = limit;
        self.shared.evict(&mut g);
    }

    /// Delete all frames from the disk.
    pub fn clear(&self) {
        self.flush();
        let mut g = self.shared.lock();
        let dirs: HashSet<FxKey> = g.index.keys().map(|k| k.0).collect();
        for ((fx, frame), _) in g.index.drain() {
            let _ = std::fs::remove_file(self.shared.file(&fx, frame));
        }
        for fx in dirs {
            let _ = std::fs::remove_dir(self.shared.dir.join(hex(&fx)));
        }
        g.used = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache::pack;
    use gc_core::Image;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("gc-disk-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn img(seed: u8) -> Image {
        Image::from_fn(64, 48, |x, y| {
            image::Rgba([x as u8 ^ seed, y as u8, seed.wrapping_mul(7), 255])
        })
    }

    #[test]
    fn frames_survive_reopen_and_limit_evicts_oldest() {
        let dir = tmp("reopen");
        let fx = [7u8; 32];
        let c = DiskCache::open(&dir, 1 << 30);
        for k in 0..3u64 {
            c.put(fx, k, Arc::new(pack(&img(k as u8))));
        }
        c.flush();
        assert_eq!(c.frames(&fx), vec![0, 1, 2]);
        let got = crate::cache::unpack(&c.get(&fx, 1).expect("on disk"));
        assert_eq!(got, img(1));
        drop(c);

        let c = DiskCache::open(&dir, 1 << 30);
        assert_eq!(c.frames(&fx), vec![0, 1, 2]);
        let one = c.used() / 3;
        c.set_limit(one * 2 + one / 2);
        assert_eq!(c.frames(&fx).len(), 2);
        c.clear();
        assert!(c.frames(&fx).is_empty() && c.used() == 0);
        // A corrupt file does not break the cache.
        c.set_limit(1 << 30);
        c.put(fx, 5, Arc::new(pack(&img(5))));
        c.flush();
        std::fs::write(c.shared.file(&fx, 5), b"junk").unwrap();
        assert!(c.get(&fx, 5).is_none());
        assert!(!c.contains(&fx, 5));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
