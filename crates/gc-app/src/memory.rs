//! Межі кешів за обсягом оперативної пам'яті комп'ютера.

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

/// Кеш шарів повної роздільності: 1/24 пам'яті, від 256 МБ до 768 МБ.
pub fn layer_cache_bytes() -> usize {
    (physical_ram() / 24).clamp(256 << 20, 768 << 20) as usize
}

/// Кеш готових кадрів відео (стиснутих): 1/16 пам'яті, від 256 МБ до 1,5 ГБ.
pub fn frame_cache_bytes() -> usize {
    (physical_ram() / 16).clamp(256 << 20, 1536 << 20) as usize
}

#[cfg(test)]
mod tests {
    #[test]
    fn budgets_are_sane() {
        assert!(super::physical_ram() >= 1 << 30);
        assert!((256 << 20..=768 << 20).contains(&super::layer_cache_bytes()));
        assert!((256 << 20..=1536 << 20).contains(&super::frame_cache_bytes()));
    }
}
