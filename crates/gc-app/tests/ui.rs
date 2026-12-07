//! Скриншот-сценарії інтерфейсу (egui_kittest + wgpu) → `target/ui-snapshots/*.png` для огляду.
use eframe::egui;
use egui_kittest::Harness;
use gc_app::GlitchApp;
use gc_app::i18n::Lang;
use gc_app::state::DocTab;
use gc_core::{Document, Image};
use std::sync::Arc;
use std::time::Duration;

fn out_dir() -> std::path::PathBuf {
    let d = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/ui-snapshots");
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn harness() -> Harness<'static, GlitchApp> {
    harness_with(None)
}

fn harness_with(gpu: Option<Arc<gc_gpu::Gpu>>) -> Harness<'static, GlitchApp> {
    Harness::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .wgpu()
        // Роздільники egui_dock не мають доступних назв (сторонній віджет).
        .with_accessibility_check(false)
        .with_context_setup(gc_app::theme::apply)
        .build_ui_state(
            |ui, app: &mut GlitchApp| app.frame(ui),
            GlitchApp::with_gpu(gpu, None),
        )
}

fn sample_tab() -> DocTab {
    sample_tab_sized(960, 640)
}

fn sample_tab_sized(w: u32, h: u32) -> DocTab {
    let img = Image::from_fn(w, h, |x, y| {
        let fx = x as f32 / w as f32;
        let fy = y as f32 / h as f32;
        let d = ((fx - 0.5).powi(2) + (fy - 0.5).powi(2)).sqrt();
        image::Rgba([
            (255.0 * fx) as u8,
            (255.0 * (1.0 - d * 1.6).clamp(0.0, 1.0)) as u8,
            (255.0 * fy) as u8,
            255,
        ])
    });
    let mut t = DocTab::new(Document::new(img), "sample.png");
    t.add_adjustment("Корекція");
    let fx = t.add_effect("atkinson");
    if let gc_core::LayerKind::Effect(e) = &mut t.doc.find_mut(fx).unwrap().kind {
        e.palette = gc_palette::find_builtin("Pea LCD")
            .or_else(|| gc_palette::builtin().get(5))
            .unwrap()
            .clone();
        e.post.chromatic.enabled = true;
        e.post.chromatic.max_displace = 4.0;
    }
    let b = t.add_effect("bayer-matrix");
    t.doc.find_mut(b).unwrap().opacity = 0.35;
    t.doc.find_mut(b).unwrap().blend = gc_core::BlendMode::Overlay;
    t.selected = Some(fx);
    t
}

fn snap(h: &mut Harness<'static, GlitchApp>, name: &str) {
    let img = h.render().expect("render");
    img.save(out_dir().join(format!("{name}.png"))).unwrap();
}

fn settle(h: &mut Harness<'static, GlitchApp>) {
    h.run_steps(2);
    let ctx = h.ctx.clone();
    h.state_mut()
        .shell
        .wait_render(&ctx, Duration::from_secs(120));
    h.run_steps(3);
}

#[test]
fn empty_start() {
    let mut h = harness();
    h.run_steps(3);
    snap(&mut h, "01-empty");
}

#[test]
fn document_with_layers() {
    let mut h = harness();
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    let s = &h.state().shell;
    let tab = s.tab().unwrap();
    assert_eq!(tab.doc.layers.len(), 3);
    let r = s.renders.get(&tab.uid).expect("rendered");
    assert!(!r.textures.is_empty());
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.shown_generation, tab.generation);
    snap(&mut h, "02-document-uk");
}

#[test]
fn english_ui() {
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    snap(&mut h, "03-document-en");
}

#[test]
fn gpu_4k_stack() {
    let Some(gpu) = gc_gpu::Gpu::new() else {
        eprintln!("no GPU adapter, skipped");
        return;
    };
    let mut h = harness_with(Some(Arc::new(gpu)));
    h.state_mut().shell.add_tab(sample_tab_sized(3840, 2160));
    settle(&mut h);
    let s = &h.state().shell;
    let tab = s.tab().unwrap();
    let r = s.renders.get(&tab.uid).expect("rendered");
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.shown_generation, tab.generation);
    assert!(!r.preview);
    // Ліміт текстури в тестовому середовищі — 2048: показ із рівня ½.
    let max = h.ctx.input(|i| i.max_texture_side);
    assert!(r.textures[0].resolution()[0] <= max);
    eprintln!("4K stack on GPU: {:?}", r.elapsed);
    snap(&mut h, "04-gpu-4k");
}

#[test]
fn closing_last_document_keeps_app_running() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness();
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    h.get_by_label("×").click();
    h.run_steps(3);
    assert!(h.state().shell.tabs.is_empty());
    snap(&mut h, "05-after-close");
}
