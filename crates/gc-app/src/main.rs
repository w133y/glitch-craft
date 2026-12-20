#![windows_subsystem = "windows"]
//! Glitch Craft — startup.
use eframe::egui;

/// A faster memory allocator (~12 % on rendering); freed memory goes back to the system in ~0.1 s.
#[global_allocator]
static ALLOC: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// Without a console a panic would silently close the window: we write a log and show a message.
fn install_crash_handler() {
    std::panic::set_hook(Box::new(|info| {
        let bt = std::backtrace::Backtrace::force_capture();
        let text = format!(
            "{info}

{bt}"
        );
        let dir = gc_app::dirs::cache().unwrap_or_else(|| std::env::temp_dir().join("GlitchCraft"));
        let _ = std::fs::create_dir_all(&dir);
        let log = dir.join("crash.log");
        let _ = std::fs::write(&log, &text);
        let _ = rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("Glitch Craft")
            .set_description(format!(
                "{info}

{}",
                log.display()
            ))
            .show();
    }));
}

/// A build for x86-64-v3 (AVX2) on an older CPU would crash on the first such instruction:
/// we explain and exit.
#[cfg(all(target_arch = "x86_64", target_feature = "avx2"))]
fn check_cpu() {
    // Not is_x86_feature_detected!: in such a build it becomes the constant `true`.
    #[allow(unused_unsafe)]
    let (b, c) = unsafe {
        let l7 = std::arch::x86_64::__cpuid_count(7, 0);
        (l7.ebx, std::arch::x86_64::__cpuid(1).ecx)
    };
    if b & (1 << 5) == 0 || c & (1 << 12) == 0 {
        let _ = rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("Glitch Craft")
            .set_description("This build needs a CPU with AVX2 (2013+). Use the regular build.")
            .show();
        std::process::exit(1);
    }
}

/// The window and taskbar icon (the same picture as the packages use).
fn window_icon() -> egui::IconData {
    let png = include_bytes!("../../../packaging/icon/glitch-craft-256.png");
    let img = image::load_from_memory(png)
        .expect("the bundled icon is a valid PNG")
        .into_rgba8();
    egui::IconData {
        width: img.width(),
        height: img.height(),
        rgba: img.into_raw(),
    }
}

fn main() -> eframe::Result {
    #[cfg(all(target_arch = "x86_64", target_feature = "avx2"))]
    check_cpu();
    install_crash_handler();
    // Render threads from the settings (0 — as many as the processor has); only at startup.
    let prefs =
        gc_app::settings::Settings::load(gc_app::settings::Settings::default_file().as_deref());
    if prefs.threads > 0 {
        let _ = rayon::ThreadPoolBuilder::new()
            .num_threads(prefs.threads)
            .build_global();
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Glitch Craft")
            // Linux desktops match the window to `io.github.w133y.GlitchCraft.desktop`.
            .with_app_id(gc_app::APP_ID)
            .with_icon(window_icon())
            .with_inner_size([1600.0, 1000.0])
            .with_min_inner_size([960.0, 600.0])
            .with_drag_and_drop(true),
        renderer: eframe::Renderer::Wgpu,
        wgpu_options: gc_app::wgpu_options(),
        ..Default::default()
    };
    eframe::run_native(
        "Glitch Craft",
        options,
        Box::new(|cc| Ok(Box::new(gc_app::GlitchApp::new(cc)))),
    )
}
