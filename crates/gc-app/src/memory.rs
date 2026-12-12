//! Cache limits: automatic by the amount of RAM or from the user's settings
//! (`memory.json` in the settings folder), and how much is used now.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

const MB: u64 = 1 << 20;

/// Memory settings; 0 MB — "auto".
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MemoryPrefs {
    pub layer_mb: u32,
    pub frame_mb: u32,
    /// Video frames on disk (they survive a restart).
    pub disk: bool,
    pub disk_mb: u32,
}

impl Default for MemoryPrefs {
    fn default() -> Self {
        Self {
            layer_mb: 0,
            frame_mb: 0,
            disk: true,
            disk_mb: 4096,
        }
    }
}

impl MemoryPrefs {
    /// The settings file in the app folder.
    pub fn default_file() -> Option<PathBuf> {
        crate::palettes::config_dir().map(|d| d.join("memory.json"))
    }

    pub fn load(file: Option<&std::path::Path>) -> Self {
        file.and_then(|f| std::fs::read_to_string(f).ok())
            .and_then(|j| serde_json::from_str(&j).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, file: Option<&std::path::Path>) {
        if let Some(f) = file {
            if let Some(d) = f.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            let _ = std::fs::write(f, serde_json::to_string_pretty(self).unwrap_or_default());
        }
    }

    /// The layer cache limit in bytes.
    pub fn layer_bytes(&self) -> usize {
        if self.layer_mb == 0 {
            auto_layer_cache_bytes()
        } else {
            (self.layer_mb as u64 * MB) as usize
        }
    }

    /// The in-memory frame cache limit in bytes.
    pub fn frame_bytes(&self) -> usize {
        if self.frame_mb == 0 {
            auto_frame_cache_bytes()
        } else {
            (self.frame_mb as u64 * MB) as usize
        }
    }

    /// The disk frame cache limit in bytes (0 — off).
    pub fn disk_bytes(&self) -> u64 {
        if self.disk {
            self.disk_mb as u64 * MB
        } else {
            0
        }
    }
}

/// The disk frame cache folder (`frame-cache` in the cache folder, see [`crate::dirs`]; in
/// tests — next to the settings from `GLITCH_CRAFT_CONFIG`).
pub fn disk_cache_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("GLITCH_CRAFT_CONFIG") {
        return Some(PathBuf::from(d).join("frame-cache"));
    }
    crate::dirs::cache().map(|d| d.join("frame-cache"))
}

/// The layer cache limit seen by the render threads (0 — auto).
static LAYER_LIMIT: AtomicUsize = AtomicUsize::new(0);
/// How much the layer cache uses now (both renderers).
static LAYER_USED: AtomicU64 = AtomicU64::new(0);

pub fn set_layer_limit(bytes: usize) {
    LAYER_LIMIT.store(bytes, Ordering::Relaxed);
}

/// The current layer cache limit in bytes.
pub fn layer_cache_bytes() -> usize {
    match LAYER_LIMIT.load(Ordering::Relaxed) {
        0 => auto_layer_cache_bytes(),
        n => n,
    }
}

pub(crate) fn report_layer_used(bytes: usize) {
    LAYER_USED.store(bytes as u64, Ordering::Relaxed);
}

pub fn layer_cache_used() -> u64 {
    LAYER_USED.load(Ordering::Relaxed)
}

/// The process working set (bytes), if known.
pub fn process_ram() -> Option<u64> {
    #[cfg(windows)]
    {
        #[repr(C)]
        struct Counters {
            cb: u32,
            page_faults: u32,
            peak_working_set: usize,
            working_set: usize,
            quota_peak_paged: usize,
            quota_paged: usize,
            quota_peak_nonpaged: usize,
            quota_nonpaged: usize,
            pagefile: usize,
            peak_pagefile: usize,
        }
        unsafe extern "system" {
            fn GetCurrentProcess() -> isize;
            fn K32GetProcessMemoryInfo(p: isize, c: *mut Counters, cb: u32) -> i32;
        }
        let mut c = Counters {
            cb: size_of::<Counters>() as u32,
            page_faults: 0,
            peak_working_set: 0,
            working_set: 0,
            quota_peak_paged: 0,
            quota_paged: 0,
            quota_peak_nonpaged: 0,
            quota_nonpaged: 0,
            pagefile: 0,
            peak_pagefile: 0,
        };
        // SAFETY: the PROCESS_MEMORY_COUNTERS layout, `cb` is filled in; the process pseudo-handle.
        if unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) } != 0 {
            return Some(c.working_set as u64);
        }
    }
    #[cfg(target_os = "linux")]
    if let Ok(s) = std::fs::read_to_string("/proc/self/status") {
        return proc_kb(&s, "VmRSS:");
    }
    None
}

/// A `Name:   1234 kB` line of a `/proc` file, in bytes.
#[allow(dead_code)]
fn proc_kb(text: &str, name: &str) -> Option<u64> {
    let line = text.lines().find(|l| l.starts_with(name))?;
    let kb: u64 = line[name.len()..].split_whitespace().next()?.parse().ok()?;
    Some(kb * 1024)
}

/// Physical memory in bytes (8 GB if unknown).
pub fn physical_ram() -> u64 {
    #[cfg(windows)]
    {
        #[repr(C)]
        struct MemoryStatusEx {
            length: u32,
            load: u32,
            total_phys: u64,
            avail_phys: u64,
            total_page: u64,
            avail_page: u64,
            total_virtual: u64,
            avail_virtual: u64,
            avail_ext_virtual: u64,
        }
        unsafe extern "system" {
            fn GlobalMemoryStatusEx(s: *mut MemoryStatusEx) -> i32;
        }
        let mut s = MemoryStatusEx {
            length: size_of::<MemoryStatusEx>() as u32,
            load: 0,
            total_phys: 0,
            avail_phys: 0,
            total_page: 0,
            avail_page: 0,
            total_virtual: 0,
            avail_virtual: 0,
            avail_ext_virtual: 0,
        };
        // SAFETY: the struct has the MEMORYSTATUSEX layout, `length` is filled in.
        if unsafe { GlobalMemoryStatusEx(&mut s) } != 0 && s.total_phys > 0 {
            return s.total_phys;
        }
    }
    #[cfg(target_os = "linux")]
    if let Some(b) = std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|s| proc_kb(&s, "MemTotal:"))
        .filter(|b| *b > 0)
    {
        return b;
    }
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn sysctlbyname(
                name: *const std::ffi::c_char,
                old: *mut std::ffi::c_void,
                oldlen: *mut usize,
                new: *const std::ffi::c_void,
                newlen: usize,
            ) -> i32;
        }
        let mut v: u64 = 0;
        let mut len = size_of::<u64>();
        // SAFETY: `hw.memsize` is a 64-bit integer; the buffer and its length match.
        let ok = unsafe {
            sysctlbyname(
                c"hw.memsize".as_ptr(),
                (&raw mut v).cast(),
                &mut len,
                std::ptr::null(),
                0,
            )
        } == 0;
        if ok && v > 0 {
            return v;
        }
    }
    8 << 30
}

/// The full-resolution layer cache "auto": 1/24 of memory, from 256 MB to 768 MB.
pub fn auto_layer_cache_bytes() -> usize {
    (physical_ram() / 24).clamp(256 << 20, 768 << 20) as usize
}

/// The ready video frame cache (compressed) "auto": 1/16 of memory, from 256 MB to 1.5 GB.
pub fn auto_frame_cache_bytes() -> usize {
    (physical_ram() / 16).clamp(256 << 20, 1536 << 20) as usize
}

#[cfg(test)]
mod tests {
    #[test]
    fn budgets_are_sane() {
        assert!(super::physical_ram() >= 1 << 30);
        assert!((256 << 20..=768 << 20).contains(&super::auto_layer_cache_bytes()));
        assert!((256 << 20..=1536 << 20).contains(&super::auto_frame_cache_bytes()));
        #[cfg(windows)]
        assert!(super::process_ram().is_some_and(|b| b > 1 << 20));
    }

    #[test]
    fn proc_lines_are_read_in_bytes() {
        let s = "Name:\tglitch\nVmRSS:\t  20480 kB\nMemTotal:       16303424 kB\n";
        assert_eq!(super::proc_kb(s, "VmRSS:"), Some(20480 * 1024));
        assert_eq!(super::proc_kb(s, "MemTotal:"), Some(16303424 * 1024));
        assert_eq!(super::proc_kb(s, "Swap:"), None);
    }

    #[test]
    fn prefs_pick_auto_or_fixed_limits() {
        let mut p = super::MemoryPrefs::default();
        assert_eq!(p.layer_bytes(), super::auto_layer_cache_bytes());
        p.layer_mb = 100;
        p.frame_mb = 50;
        assert_eq!((p.layer_bytes(), p.frame_bytes()), (100 << 20, 50 << 20));
        p.disk = false;
        assert_eq!(p.disk_bytes(), 0);
        let j = serde_json::to_string(&p).unwrap();
        assert_eq!(serde_json::from_str::<super::MemoryPrefs>(&j).unwrap(), p);
        assert_eq!(
            serde_json::from_str::<super::MemoryPrefs>("{}").unwrap(),
            super::MemoryPrefs::default()
        );
    }
}
