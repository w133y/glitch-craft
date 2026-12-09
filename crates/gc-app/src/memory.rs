//! Межі кешів: автоматично за обсягом оперативної пам'яті або з налаштувань користувача
//! (`memory.json` у теці налаштувань), і скільки зараз зайнято.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

const MB: u64 = 1 << 20;

/// Налаштування пам'яті; 0 МБ — «авто».
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MemoryPrefs {
    pub layer_mb: u32,
    pub frame_mb: u32,
    /// Кадри відео на диску (переживають перезапуск).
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
    /// Файл налаштувань у теці програми.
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

    /// Межа кешу шарів у байтах.
    pub fn layer_bytes(&self) -> usize {
        if self.layer_mb == 0 {
            auto_layer_cache_bytes()
        } else {
            (self.layer_mb as u64 * MB) as usize
        }
    }

    /// Межа кешу кадрів у пам'яті в байтах.
    pub fn frame_bytes(&self) -> usize {
        if self.frame_mb == 0 {
            auto_frame_cache_bytes()
        } else {
            (self.frame_mb as u64 * MB) as usize
        }
    }

    /// Межа дискового кешу кадрів у байтах (0 — вимкнено).
    pub fn disk_bytes(&self) -> u64 {
        if self.disk {
            self.disk_mb as u64 * MB
        } else {
            0
        }
    }
}

/// Тека дискового кешу кадрів (`%LOCALAPPDATA%\GlitchCraft\frame-cache`; у тестах — поруч
/// із налаштуваннями з `GLITCH_CRAFT_CONFIG`).
pub fn disk_cache_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("GLITCH_CRAFT_CONFIG") {
        return Some(PathBuf::from(d).join("frame-cache"));
    }
    std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("XDG_CACHE_HOME"))
        .map(|d| PathBuf::from(d).join("GlitchCraft").join("frame-cache"))
}

/// Межа кешу шарів, яку бачать потоки рендера (0 — авто).
static LAYER_LIMIT: AtomicUsize = AtomicUsize::new(0);
/// Скільки зараз займає кеш шарів (обидва рендери).
static LAYER_USED: AtomicU64 = AtomicU64::new(0);

pub fn set_layer_limit(bytes: usize) {
    LAYER_LIMIT.store(bytes, Ordering::Relaxed);
}

/// Поточна межа кешу шарів у байтах.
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

/// Робоча пам'ять процесу (байти), якщо відома.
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
        // SAFETY: розкладка PROCESS_MEMORY_COUNTERS, `cb` заповнено; псевдодескриптор процесу.
        if unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) } != 0 {
            return Some(c.working_set as u64);
        }
    }
    None
}

/// Фізична пам'ять у байтах (якщо невідомо — 8 ГБ).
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
        // SAFETY: структура має розкладку MEMORYSTATUSEX, `length` заповнено.
        if unsafe { GlobalMemoryStatusEx(&mut s) } != 0 && s.total_phys > 0 {
            return s.total_phys;
        }
    }
    8 << 30
}

/// Кеш шарів повної роздільності «авто»: 1/24 пам'яті, від 256 МБ до 768 МБ.
pub fn auto_layer_cache_bytes() -> usize {
    (physical_ram() / 24).clamp(256 << 20, 768 << 20) as usize
}

/// Кеш готових кадрів відео (стиснутих) «авто»: 1/16 пам'яті, від 256 МБ до 1,5 ГБ.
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
