#![windows_subsystem = "windows"]
//! Glitch Craft — запуск.
use eframe::egui;

/// Швидший розподільник пам'яті (~12 % на рендері); звільнене повертає системі за ~0,1 с.
#[global_allocator]
static ALLOC: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// Без консолі паніка тихо закривала б вікно: пишемо журнал і показуємо повідомлення.
fn install_crash_handler() {
    std::panic::set_hook(Box::new(|info| {
        let bt = std::backtrace::Backtrace::force_capture();
        let text = format!(
            "{info}

{bt}"
        );
        let dir = std::env::var_os("LOCALAPPDATA")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join("GlitchCraft");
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

fn main() -> eframe::Result {
    install_crash_handler();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Glitch Craft")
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
