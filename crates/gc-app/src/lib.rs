//! Застосунок Glitch Craft: Photoshop-подібна оболонка над gc-core / gc-algos / gc-gpu.
pub mod canvas;
pub mod i18n;
pub mod preview;
pub mod state;
pub mod theme;
pub mod worker;

use eframe::egui;
use std::sync::Arc;

/// Налаштування wgpu: найпотужніший адаптер з його максимальними лімітами (великі буфери для 4K+).
pub fn wgpu_options() -> eframe::egui_wgpu::WgpuConfiguration {
    let mut setup = eframe::egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    setup.power_preference = wgpu::PowerPreference::HighPerformance;
    setup.device_descriptor = Arc::new(|adapter: &wgpu::Adapter| wgpu::DeviceDescriptor {
        label: Some("glitch-craft"),
        required_limits: adapter.limits(),
        ..Default::default()
    });
    eframe::egui_wgpu::WgpuConfiguration {
        wgpu_setup: eframe::egui_wgpu::WgpuSetup::CreateNew(setup),
        ..Default::default()
    }
}

pub struct GlitchApp {
    i18n: i18n::I18n,
    gpu: Option<Arc<gc_gpu::Gpu>>,
}

impl GlitchApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::apply(&cc.egui_ctx);
        let gpu = cc.wgpu_render_state.as_ref().map(|rs| {
            let info = rs.adapter.get_info();
            Arc::new(gc_gpu::Gpu::from_device(
                rs.device.clone(),
                rs.queue.clone(),
                &format!("{} ({:?})", info.name, info.backend),
            ))
        });
        Self {
            i18n: i18n::I18n::new(i18n::Lang::Uk),
            gpu,
        }
    }
}

impl eframe::App for GlitchApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ui, |ui| {
            ui.heading(self.i18n.tr("start-title"));
            if let Some(g) = &self.gpu {
                ui.label(g.adapter_name());
            }
        });
    }
}
