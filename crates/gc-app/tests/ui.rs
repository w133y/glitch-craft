//! UI screenshot scenarios (egui_kittest + wgpu) → `target/ui-snapshots/*.png` for review.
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
    harness_dt(gpu, 0.25)
}

/// `step_dt` — how many seconds "pass" per frame (a double click needs a small one).
fn harness_dt(gpu: Option<Arc<gc_gpu::Gpu>>, step_dt: f32) -> Harness<'static, GlitchApp> {
    harness_sized(gpu, step_dt, egui::vec2(1440.0, 900.0))
}

fn harness_sized(
    gpu: Option<Arc<gc_gpu::Gpu>>,
    step_dt: f32,
    size: egui::Vec2,
) -> Harness<'static, GlitchApp> {
    Harness::builder()
        .with_size(size)
        .with_step_dt(step_dt)
        .wgpu()
        // egui_dock separators have no accessible names (a third-party widget).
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
    // Thumbnails: frames request them, the thread computes, the next frames load the textures.
    let t0 = std::time::Instant::now();
    loop {
        h.run_steps(1);
        if !h.state().shell.thumbs_busy() || t0.elapsed() > Duration::from_secs(60) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    h.run_steps(3);
}

/// The export window's live preview: wait until it is rendered for the current settings.
fn settle_export(h: &mut Harness<'static, GlitchApp>) {
    let t0 = std::time::Instant::now();
    loop {
        h.run_steps(1);
        if !h.state().shell.export.preview.busy() || t0.elapsed() > Duration::from_secs(60) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    h.run_steps(2);
}

/// Scroll the panel under `at` until the node with the label is visible (bottom ≤ `max_y`).
fn scroll_to(h: &mut Harness<'static, GlitchApp>, label: &str, at: egui::Pos2, max_y: f32) {
    use egui_kittest::kittest::Queryable;
    for _ in 0..30 {
        if h.get_by_label(label).rect().bottom() <= max_y {
            // Scrolling is smooth: until it has stopped, a click would miss.
            for _ in 0..20 {
                let was = h.get_by_label(label).rect();
                h.run_steps(1);
                if h.get_by_label(label).rect() == was {
                    break;
                }
            }
            return;
        }
        h.event(egui::Event::PointerMoved(at));
        h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -120.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: egui::Modifiers::NONE,
        });
        h.run_steps(2);
    }
    panic!("could not scroll to {label}");
}

fn show_panel(h: &mut Harness<'static, GlitchApp>, p: gc_app::ui::Panel) {
    let dock = &mut h.state_mut().dock;
    let path = dock.find_tab(&p).expect("panel");
    dock.set_active_tab(path).unwrap();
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
    // The texture limit in the test environment is 2048: display from level ½.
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

#[test]
fn effects_gallery_and_area_effect() {
    use gc_app::selection::{Selection, Shape};
    let mut h = harness();
    let mut tab = sample_tab();
    // An effect only in an oval area + an active rectangular selection ("marching ants").
    tab.selection = Some(Selection::new(
        Shape::Ellipse {
            a: [80.0, 60.0],
            b: [520.0, 460.0],
        },
        24.0,
    ));
    tab.apply_effect("halftone");
    let masked = tab.selected.unwrap();
    assert!(tab.doc.find(masked).unwrap().mask.is_some());
    tab.selection = Some(Selection::new(
        Shape::Rect {
            a: [600.0, 120.0],
            b: [900.0, 400.0],
        },
        0.0,
    ));
    h.state_mut().shell.add_tab(tab);
    h.state_mut()
        .shell
        .open_library(gc_app::ui::library::LibTab::Effects);
    settle(&mut h);
    snap(&mut h, "06-gallery-area");
    // Esc closes the drawer. Brush: red where the effect is hidden by the mask.
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    assert!(!h.state().shell.library_open);
    h.state_mut().shell.tool = gc_app::Tool::Brush;
    h.run_steps(3);
    snap(&mut h, "07-mask-overlay");
}

#[test]
fn ctrl_z_takes_back_the_effect() {
    use gc_app::state::Addition;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    let mut tab = sample_tab();
    tab.add_effect("atkinson");
    let before = tab.doc.layers.len();
    h.state_mut().shell.add_tab(tab);
    h.run_steps(2);
    let undo = |h: &mut Harness<'static, GlitchApp>| {
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
        h.run_steps(2);
    };
    // An effect being tried on goes, and only it: the older change stays.
    h.state_mut().shell.set_try_on(
        "fx/halftone",
        "Halftone".into(),
        Addition::Effect("halftone".into()),
    );
    h.run_steps(2);
    undo(&mut h);
    assert!(h.state().shell.try_on.is_none());
    assert_eq!(h.state().shell.tab().unwrap().doc.layers.len(), before);
    // An applied one is undone like any change.
    h.state_mut().shell.set_try_on(
        "fx/halftone",
        "Halftone".into(),
        Addition::Effect("halftone".into()),
    );
    h.state_mut().shell.apply_try_on();
    h.run_steps(2);
    assert_eq!(h.state().shell.tab().unwrap().doc.layers.len(), before + 1);
    undo(&mut h);
    assert_eq!(h.state().shell.tab().unwrap().doc.layers.len(), before);
    // And the first one too.
    undo(&mut h);
    assert_eq!(h.state().shell.tab().unwrap().doc.layers.len(), before - 1);
}

#[test]
fn presets_panel() {
    let mut h = harness();
    h.state_mut().shell.add_tab(sample_tab());
    h.state_mut()
        .shell
        .open_library(gc_app::ui::library::LibTab::Presets);
    settle(&mut h);
    snap(&mut h, "08-presets");
}

#[test]
fn the_library_fits_a_narrow_panel() {
    use egui_kittest::kittest::Queryable;
    use gc_app::ui::library::LibTab;
    let dir = std::env::temp_dir().join(format!("gc-ui-narrow-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let dir = gc_app::resources::create(Some(dir), None).unwrap();
    // The library alone, as in a panel docked beside the Inspector.
    let mut h = Harness::builder()
        .with_size(egui::vec2(380.0, 640.0))
        .with_step_dt(0.25)
        .wgpu()
        .with_context_setup(gc_app::theme::apply)
        .build_ui_state(
            |ui, app: &mut GlitchApp| {
                egui::Frame::central_panel(ui.style()).show(ui, |ui| {
                    gc_app::ui::library::show(ui, &mut app.shell);
                });
            },
            GlitchApp::with_gpu(None, None),
        );
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    h.state_mut().shell.resources = gc_app::resources::Resources::load(Some(dir.clone()));
    h.state_mut().shell.library_tab = LibTab::Effects;
    // Only the layout matters here (thumbnails are loaded by the app's own frame).
    h.run_steps(3);
    // Narrow: the search and buttons under the tabs, the categories in a drop-down list.
    let below = |h: &Harness<'static, GlitchApp>| {
        let tab = h.get_by_label_contains("Effects (").rect();
        h.get_by_label_contains("Import…").rect().top() >= tab.bottom()
    };
    snap(&mut h, "62-library-narrow");
    assert!(below(&h), "the tools go under the tabs");
    let list = h.get_by(|n| n.value().is_some_and(|v| v.starts_with("All (")));
    assert!(list.rect().right() > 300.0, "a full-width list");
    // Very narrow: "Import" is just its icon.
    h.set_size(egui::vec2(250.0, 640.0));
    h.run_steps(3);
    assert!(h.query_by_label_contains("Import…").is_none());
    // Wide: one row again.
    h.set_size(egui::vec2(900.0, 640.0));
    h.run_steps(3);
    assert!(!below(&h), "one row");
    snap(&mut h, "63-library-wide");
    gc_algos::motion::shapes::set_user_dir(None);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn own_effects_from_the_resources_folder() {
    use egui_kittest::kittest::Queryable;
    use gc_app::ui::library::LibTab;
    let dir = std::env::temp_dir().join(format!("gc-ui-res-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let dir = gc_app::resources::create(Some(dir), None).unwrap();
    std::fs::write(
        dir.join("effects").join("soft.gceffect"),
        r#"{"name": "Soft news", "effect": "halftone", "params": {"cellSize": 12}}"#,
    )
    .unwrap();
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    h.state_mut().shell.resources = gc_app::resources::Resources::load(Some(dir.clone()));
    h.state_mut().shell.open_library(LibTab::Effects);
    settle(&mut h);
    h.get_by_label_contains("Import…");
    h.get_by_label_contains("Mine (1)").click();
    settle(&mut h);
    assert!(h.state().shell.effects_mine);
    h.get_by_label("Soft news").click();
    h.run_steps(2);
    assert_eq!(
        h.state().shell.try_on.as_ref().map(|t| t.key.as_str()),
        Some("own/fx/0")
    );
    h.state_mut().shell.apply_try_on();
    let t = h.state().shell.tab().unwrap();
    let added = t.doc.find(t.selected.unwrap()).unwrap();
    let gc_core::LayerKind::Effect(e) = &added.kind else {
        panic!("an effect layer, not a group")
    };
    assert_eq!(
        (e.algo_id.as_str(), e.params.num("cellSize")),
        ("halftone", 12.0)
    );
    snap(&mut h, "61-own-effects");
    gc_algos::motion::shapes::set_user_dir(None);
    std::fs::remove_dir_all(dir).ok();
}

fn drag(h: &mut Harness<'static, GlitchApp>, from: egui::Pos2, to: egui::Pos2) {
    use egui::{Event, Modifiers, PointerButton};
    h.event(Event::PointerMoved(from));
    h.run_steps(1);
    h.event(Event::PointerButton {
        pos: from,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    h.run_steps(1);
    for i in 1..=10 {
        let t = i as f32 / 10.0;
        h.event(Event::PointerMoved(from + (to - from) * t));
        h.run_steps(1);
    }
    h.event(Event::PointerButton {
        pos: to,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    h.run_steps(2);
}

#[test]
fn mouse_selection_then_brush() {
    let mut h = harness();
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    let rect = h
        .ctx
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::unique("canvas-rect")))
        .expect("canvas");
    let c = rect.center();
    // A rectangular selection with the mouse → a click on an effect creates a layer with a mask.
    h.state_mut().shell.tool = gc_app::Tool::RectSelect;
    drag(
        &mut h,
        c - egui::vec2(100.0, 80.0),
        c + egui::vec2(100.0, 80.0),
    );
    let tab = h.state().shell.tab().unwrap();
    let Some(gc_app::selection::Selection {
        shape: gc_app::selection::Shape::Rect { a, b },
        ..
    }) = tab.selection.clone()
    else {
        panic!("no rect selection: {:?}", tab.selection)
    };
    let z = tab.view.zoom;
    assert!(((b[0] - a[0]) - 200.0 / z).abs() < 3.0, "{a:?} {b:?}");
    h.state_mut().shell.with_tab(|t| {
        t.apply_effect("bayer-matrix");
    });
    let id = h.state().shell.tab().unwrap().selected.unwrap();
    let steps = h.state().shell.tab().unwrap().history.position();
    // Brush: a stroke outside the selection reveals the effect there too — one history step.
    h.state_mut().shell.tool = gc_app::Tool::Brush;
    drag(
        &mut h,
        rect.min + egui::vec2(40.0, 40.0),
        rect.min + egui::vec2(160.0, 40.0),
    );
    let tab = h.state().shell.tab().unwrap();
    assert_eq!(tab.history.position(), steps + 1);
    let m = tab.doc.find(id).unwrap().mask.as_ref().unwrap();
    let p = tab.view.to_image(
        rect.min + egui::vec2(100.0, 40.0),
        rect,
        egui::vec2(m.width as f32, m.height as f32),
    );
    assert_eq!(m.get(p.x as u32, p.y as u32), 255);
}

#[test]
fn the_pencil_paints_the_big_pixels_of_a_dithered_photo() {
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    h.state_mut().shell.with_tab(|t| {
        t.apply_effect("atkinson");
        let id = t.selected.unwrap();
        if let Some(gc_core::LayerKind::Effect(e)) = t.doc.find_mut(id).map(|l| &mut l.kind) {
            e.dpi_scale = 8;
        }
        t.changed();
    });
    settle(&mut h);
    let rect = h
        .ctx
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::unique("canvas-rect")))
        .expect("canvas");
    let c = rect.center();
    let layers = h.state().shell.tab().unwrap().doc.layers.len();
    // The pencil, 2 big pixels wide, in red.
    h.state_mut().shell.color = gc_palette::Rgb(230, 40, 60);
    h.state_mut().shell.pencil.size = 2.0;
    h.key_press(egui::Key::N);
    h.run_steps(1);
    assert_eq!(h.state().shell.tool, gc_app::Tool::Pencil);
    drag(
        &mut h,
        c - egui::vec2(220.0, 60.0),
        c + egui::vec2(120.0, 40.0),
    );
    let t = h.state().shell.tab().unwrap();
    assert_eq!(
        t.doc.layers.len(),
        layers + 1,
        "a paint layer above the effect"
    );
    let paint = t.doc.find(t.selected.unwrap()).unwrap();
    assert_eq!(paint.name, "Paint");
    let at = t.doc.layers.iter().position(|l| l.id == paint.id).unwrap();
    assert_eq!(
        t.doc.layers[at - 1].name,
        "Atkinson",
        "right above the selected effect"
    );
    let gc_core::LayerKind::Image(im) = &paint.kind else {
        panic!("a picture layer")
    };
    let img = &im.image;
    let painted = img.pixels().filter(|p| p[3] > 0).count();
    assert!(painted > 0);
    assert_eq!(painted % 64, 0, "whole 8×8 cells");
    // Every painted pixel's cell is painted whole, in the colour.
    for (x, y, p) in img.enumerate_pixels() {
        if p[3] > 0 {
            assert_eq!(p.0, [230, 40, 60, 255]);
            let (cx, cy) = (x / 8 * 8, y / 8 * 8);
            assert!((0..8).all(|i| img.get_pixel(cx + i, cy + i)[3] == 255));
        }
    }
    // The brush (B), round and soft, in another colour, on the same layer; one step each.
    let steps = h.state().shell.tab().unwrap().history.position();
    h.state_mut().shell.color = gc_palette::Rgb(40, 200, 230);
    h.state_mut().shell.paint_brush.size = 30.0;
    h.key_press(egui::Key::B);
    h.run_steps(1);
    assert_eq!(h.state().shell.tool, gc_app::Tool::Paint);
    drag(
        &mut h,
        c + egui::vec2(-200.0, 80.0),
        c + egui::vec2(160.0, 100.0),
    );
    let t = h.state().shell.tab().unwrap();
    assert_eq!(t.doc.layers.len(), layers + 1);
    assert_eq!(t.history.position(), steps + 1);
    settle(&mut h);
    snap(&mut h, "64-pencil-and-brush");
    // B again: the mask brush.
    h.key_press(egui::Key::B);
    h.run_steps(1);
    assert_eq!(h.state().shell.tool, gc_app::Tool::Brush);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(2);
    assert_eq!(h.state().shell.tab().unwrap().doc.layers.len(), layers);
}

#[test]
fn an_empty_layer_to_paint_on() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    let layers = |h: &Harness<'static, GlitchApp>| h.state().shell.tab().unwrap().doc.layers.len();
    let n = layers(&h);
    let selected_name = |h: &Harness<'static, GlitchApp>| {
        let t = h.state().shell.tab().unwrap();
        t.doc.find(t.selected.unwrap()).unwrap().name.clone()
    };
    // Ctrl+Shift+N: an empty layer, not a new document; the brush is taken.
    h.key_press_modifiers(
        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        egui::Key::N,
    );
    h.run_steps(2);
    assert_eq!(h.state().shell.tabs.len(), 1);
    assert!(
        h.state().shell.new_dialog.is_none(),
        "not the new document dialog"
    );
    assert_eq!(layers(&h), n + 1);
    assert_eq!(selected_name(&h), "Layer 1");
    assert_eq!(h.state().shell.tool, gc_app::Tool::Paint);
    let t = h.state().shell.tab().unwrap();
    let gc_core::LayerKind::Image(im) = &t.doc.find(t.selected.unwrap()).unwrap().kind else {
        panic!("a picture layer")
    };
    assert_eq!(im.image.dimensions(), (t.doc.width, t.doc.height));
    assert!(im.image.pixels().all(|p| p[3] == 0), "empty");
    // The button in the Layers panel: the next number.
    h.get_by_label(gc_app::ui::icons::NEW_LAYER).click();
    h.run_steps(2);
    assert_eq!(selected_name(&h), "Layer 2");
    // A stroke paints it, and makes no other layer.
    let rect = h
        .ctx
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::unique("canvas-rect")))
        .expect("canvas");
    drag(
        &mut h,
        rect.center(),
        rect.center() + egui::vec2(80.0, 20.0),
    );
    assert_eq!(layers(&h), n + 2);
    let t = h.state().shell.tab().unwrap();
    let gc_core::LayerKind::Image(im) = &t.doc.find(t.selected.unwrap()).unwrap().kind else {
        panic!("a picture layer")
    };
    assert!(im.image.pixels().any(|p| p[3] > 0));
    for _ in 0..3 {
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
        h.run_steps(1);
    }
    assert_eq!(layers(&h), n, "each a step of its own");
}

fn canvas_rect(h: &Harness<'static, GlitchApp>) -> egui::Rect {
    h.ctx
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::unique("canvas-rect")))
        .expect("canvas")
}

fn click(h: &mut Harness<'static, GlitchApp>, at: egui::Pos2) {
    use egui::{Event, Modifiers, PointerButton};
    h.event(Event::PointerMoved(at));
    h.run_steps(1);
    for pressed in [true, false] {
        h.event(Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        h.run_steps(1);
    }
    h.run_steps(1);
}

/// The nodes of the path being drawn.
fn pen_nodes(h: &Harness<'static, GlitchApp>) -> Vec<gc_core::PenNode> {
    let t = h.state().shell.tab().unwrap();
    t.pen.as_ref().map_or(Vec::new(), |d| d.nodes.clone())
}

fn undo_key(h: &mut Harness<'static, GlitchApp>) {
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(2);
}

fn redo_key(h: &mut Harness<'static, GlitchApp>) {
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Y);
    h.run_steps(2);
}

#[test]
fn undo_takes_pen_points_and_selections_back() {
    use gc_app::selection::Shape;
    let mut h = harness();
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    let c = canvas_rect(&h).center();
    h.state_mut().shell.tool = gc_app::Tool::Pen;
    let generation = h.state().shell.tab().unwrap().generation;
    let at = [
        egui::vec2(-150.0, 90.0),
        egui::vec2(120.0, 90.0),
        egui::vec2(60.0, -110.0),
    ];
    for p in at {
        click(&mut h, c + p);
    }
    assert_eq!(pen_nodes(&h).len(), 3);
    // Point by point back and forth.
    undo_key(&mut h);
    assert_eq!(pen_nodes(&h).len(), 2);
    undo_key(&mut h);
    assert_eq!(pen_nodes(&h).len(), 1);
    redo_key(&mut h);
    redo_key(&mut h);
    assert_eq!(pen_nodes(&h).len(), 3);
    redo_key(&mut h);
    assert_eq!(pen_nodes(&h).len(), 3, "nothing more to redo");
    // A closed path is opened again by undo.
    click(&mut h, c + at[0]);
    let sel = |h: &Harness<'static, GlitchApp>| h.state().shell.tab().unwrap().selection.clone();
    assert!(matches!(sel(&h).unwrap().shape, Shape::Pen { .. }));
    undo_key(&mut h);
    assert!(sel(&h).is_none());
    assert_eq!(pen_nodes(&h).len(), 3);
    redo_key(&mut h);
    assert!(sel(&h).is_some() && pen_nodes(&h).is_empty());
    // Esc drops a draft, undo brings it back (and the pen with it).
    click(&mut h, c + egui::vec2(-300.0, -200.0));
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    assert!(pen_nodes(&h).is_empty());
    h.state_mut().shell.tool = gc_app::Tool::Move;
    undo_key(&mut h);
    assert_eq!(pen_nodes(&h).len(), 1);
    assert_eq!(h.state().shell.tool, gc_app::Tool::Pen);
    undo_key(&mut h);
    // All of it left the document alone.
    let t = h.state().shell.tab().unwrap();
    assert_eq!(t.generation, generation);
    assert!(!t.history.labels().is_empty());

    // An effect takes the selection as its mask: one step, undo returns both.
    let steps = t.history.position();
    h.state_mut().shell.with_tab(|t| {
        t.apply_effect("bayer-matrix");
    });
    h.run_steps(2);
    let t = h.state().shell.tab().unwrap();
    assert_eq!(t.history.position(), steps + 1);
    assert!(t.selection.is_none());
    let layers = t.doc.layers.len();
    undo_key(&mut h);
    let t = h.state().shell.tab().unwrap();
    assert_eq!(t.doc.layers.len(), layers - 1);
    assert!(matches!(
        t.selection.as_ref().unwrap().shape,
        Shape::Pen { .. }
    ));

    // A marquee and deselecting are steps too (begun beside the selection: inside it a drag
    // moves the outline).
    h.state_mut().shell.tool = gc_app::Tool::RectSelect;
    let beside = c + egui::vec2(170.0, -60.0);
    drag(&mut h, beside, beside + egui::vec2(90.0, 70.0));
    assert!(matches!(sel(&h).unwrap().shape, Shape::Rect { .. }));
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::D);
    h.run_steps(2);
    assert!(sel(&h).is_none());
    undo_key(&mut h);
    assert!(matches!(sel(&h).unwrap().shape, Shape::Rect { .. }));
    undo_key(&mut h);
    assert!(matches!(sel(&h).unwrap().shape, Shape::Pen { .. }));
    let labels = h.state().shell.tab().unwrap().history.labels();
    for l in &labels {
        let key = gc_app::state::history_key(l);
        assert_ne!(h.state().shell.tr(&key), key, "{l} is translated");
    }
}

/// Drag with a key held: it goes down after the press.
fn drag_with_key(
    h: &mut Harness<'static, GlitchApp>,
    m: egui::Modifiers,
    from: egui::Pos2,
    to: egui::Pos2,
) {
    use egui::{Event, Modifiers, PointerButton};
    h.event(Event::PointerMoved(from));
    h.run_steps(1);
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    h.event(button(from, true));
    h.run_steps(1);
    h.event(Event::ModifiersChanged(m));
    for i in 1..=5 {
        h.event(Event::PointerMoved(from + (to - from) * (i as f32 / 5.0)));
        h.run_steps(1);
    }
    h.event(button(to, false));
    h.event(Event::ModifiersChanged(Modifiers::NONE));
    h.run_steps(2);
}

#[test]
fn pen_moves_adds_removes_and_converts_nodes() {
    let mut h = harness();
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    let c = canvas_rect(&h).center();
    let z = h.state().shell.tab().unwrap().view.zoom;
    h.state_mut().shell.tool = gc_app::Tool::Pen;
    let (a, b) = (c + egui::vec2(-160.0, 60.0), c + egui::vec2(140.0, 60.0));
    let d = c + egui::vec2(140.0, -120.0);
    for p in [a, b, d] {
        click(&mut h, p);
    }
    // Ctrl moves a node while the path is still being drawn.
    let to = b + egui::vec2(40.0, 20.0);
    drag_mod(&mut h, egui::Modifiers::COMMAND, b, to);
    let n = pen_nodes(&h);
    assert_eq!(n.len(), 3);
    let on_screen = |h: &Harness<'static, GlitchApp>, p: [f32; 2]| doc_to_screen(h, p);
    assert!((on_screen(&h, n[1].p) - to).length() < 1.5, "{:?}", n[1]);
    undo_key(&mut h);
    assert!((on_screen(&h, pen_nodes(&h)[1].p) - b).length() < 1.5);
    // A click on a line adds a node there, a drag from a line pulls its handles too.
    let mid = a + (b - a) * 0.4;
    click(&mut h, mid);
    let n = pen_nodes(&h);
    assert_eq!(n.len(), 4);
    assert!((on_screen(&h, n[1].p) - mid).length() < 1.5 && n[1].is_corner());
    // A click on a node in the middle removes it.
    click(&mut h, mid);
    assert_eq!(pen_nodes(&h).len(), 3);
    // Alt + click: a corner becomes smooth and back.
    let alt_click = |h: &mut Harness<'static, GlitchApp>, p| {
        h.event(egui::Event::ModifiersChanged(egui::Modifiers::ALT));
        click(h, p);
        h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
        h.run_steps(1);
    };
    alt_click(&mut h, b);
    assert!(pen_nodes(&h)[1].is_smooth());
    snap(&mut h, "35b-pen-draft");
    alt_click(&mut h, b);
    assert!(pen_nodes(&h)[1].is_corner());
    // Shift: the new node goes every 45° from the last one.
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::SHIFT));
    click(&mut h, d + egui::vec2(-100.0, 9.0));
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    h.run_steps(1);
    let n = pen_nodes(&h);
    assert_eq!(n.len(), 4);
    assert!((n[3].p[1] - n[2].p[1]).abs() < 0.01, "{n:?}");
    // Alt during the drag of a new node: only the outgoing handle goes on.
    let e = c + egui::vec2(-60.0, -170.0);
    drag_with_key(&mut h, egui::Modifiers::ALT, e, e + egui::vec2(0.0, -50.0));
    let n = *pen_nodes(&h).last().unwrap();
    assert!(
        (n.h_out[1] * z + 50.0).abs() < 2.0 && n.h_in == [0.0; 2],
        "{n:?}"
    );
    // Ctrl + drag bends a line.
    let before = pen_nodes(&h);
    let mid = a + (b - a) * 0.5;
    drag_mod(
        &mut h,
        egui::Modifiers::COMMAND,
        mid,
        mid + egui::vec2(0.0, 40.0),
    );
    let after = pen_nodes(&h);
    assert_eq!(before.len(), after.len());
    assert!(after[0].h_out[1] > 0.0 && after[1].h_in[1] > 0.0);
    undo_key(&mut h);
    assert_eq!(pen_nodes(&h), before);

    // An open path layer is drawn further from its end and closed.
    assert!(gc_app::ui::pen::to_layer(&mut h.state_mut().shell));
    h.run_steps(2);
    let path = |h: &Harness<'static, GlitchApp>| {
        let t = h.state().shell.tab().unwrap();
        match &t.doc.find(t.selected.unwrap()).unwrap().kind {
            gc_core::LayerKind::Path(p) => p.clone(),
            _ => panic!("a path layer"),
        }
    };
    let open = path(&h);
    assert!(!open.closed);
    let end = on_screen(&h, open.nodes.last().unwrap().p);
    click(&mut h, end);
    assert_eq!(pen_nodes(&h).len(), open.nodes.len());
    click(&mut h, c + egui::vec2(-220.0, -60.0));
    assert_eq!(
        path(&h).nodes.len(),
        open.nodes.len(),
        "not yet in the layer"
    );
    click(&mut h, a);
    let done = path(&h);
    assert!(done.closed && done.nodes.len() == open.nodes.len() + 1);
    assert!(pen_nodes(&h).is_empty());
    undo_key(&mut h);
    assert!(!path(&h).closed);
    assert_eq!(pen_nodes(&h).len(), open.nodes.len() + 1);
    // The right-click menu names what is under the pointer.
    use egui_kittest::kittest::Queryable;
    right_click_at(&mut h, b);
    let remove = h.state().shell.tr("pen-node-remove");
    snap(&mut h, "35c-pen-menu");
    h.get_by_label_contains(&remove).click();
    h.run_steps(2);
    assert_eq!(pen_nodes(&h).len(), open.nodes.len());
}

#[test]
fn pen_path_masks_new_effect() {
    use gc_app::selection::Shape;
    let mut h = harness();
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    let rect = h
        .ctx
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::unique("canvas-rect")))
        .expect("canvas");
    let c = rect.center();
    h.key_press(egui::Key::P);
    h.run_steps(1);
    assert_eq!(h.state().shell.tool, gc_app::Tool::Pen);
    // Corners by clicks, one smooth node by dragging, Backspace removes the extra point.
    click(&mut h, c + egui::vec2(-120.0, 90.0));
    click(&mut h, c + egui::vec2(120.0, 90.0));
    drag(
        &mut h,
        c + egui::vec2(0.0, -110.0),
        c + egui::vec2(-60.0, -110.0),
    );
    click(&mut h, c + egui::vec2(200.0, -150.0));
    click(&mut h, c + egui::vec2(220.0, -100.0));
    h.key_press(egui::Key::Backspace);
    h.run_steps(1);
    assert_eq!(pen_nodes(&h).len(), 4);
    // Delete with a draft removes a point, not the layer.
    let layers = h.state().shell.tab().unwrap().doc.layers.len();
    h.key_press(egui::Key::Delete);
    h.run_steps(1);
    assert_eq!(pen_nodes(&h).len(), 3);
    // A click on the first node closes the path into a selection.
    click(&mut h, c + egui::vec2(-120.0, 90.0));
    assert!(pen_nodes(&h).is_empty());
    let tab = h.state().shell.tab().unwrap();
    assert_eq!(tab.doc.layers.len(), layers);
    let Some(sel) = tab.selection.clone() else {
        panic!("no pen selection")
    };
    let Shape::Pen { nodes, .. } = &sel.shape else {
        panic!("not a pen shape: {:?}", sel.shape)
    };
    assert_eq!(nodes.len(), 3);
    assert!(nodes[0].is_corner() && !nodes[2].is_corner());
    snap(&mut h, "35-pen-path");
    // The effect goes only inside the path.
    h.state_mut().shell.with_tab(|t| {
        t.apply_effect("bayer-matrix");
    });
    let tab = h.state().shell.tab().unwrap();
    let m = tab
        .doc
        .find(tab.selected.unwrap())
        .unwrap()
        .mask
        .as_ref()
        .expect("mask from pen");
    let at = |p: egui::Pos2| {
        let q = tab
            .view
            .to_image(p, rect, egui::vec2(m.width as f32, m.height as f32));
        m.get(q.x as u32, q.y as u32)
    };
    assert_eq!(at(c + egui::vec2(0.0, 40.0)), 255);
    assert_eq!(at(c + egui::vec2(-200.0, -120.0)), 0);
}

/// A test video 320×240, 10 fps, 3 s, with sound (or `None` without FFmpeg).
fn test_video(name: &str) -> Option<(Arc<gc_video::Tools>, std::path::PathBuf)> {
    let Some(t) = gc_video::Tools::locate() else {
        eprintln!("ffmpeg not found — skipping");
        return None;
    };
    let out = out_dir().join(name);
    let st = gc_video::ffmpeg::quiet(&t.ffmpeg)
        .args(["-y", "-v", "error", "-f", "lavfi"])
        .args(["-i", "testsrc2=size=320x240:rate=10:duration=3"])
        .args(["-f", "lavfi", "-i", "sine=frequency=440:duration=3"])
        .args(["-pix_fmt", "yuv420p", "-shortest"])
        .arg(&out)
        .status()
        .unwrap();
    assert!(st.success());
    Some((Arc::new(t), out))
}

/// Spin frames until the condition holds.
fn run_until(
    h: &mut Harness<'static, GlitchApp>,
    secs: u64,
    mut f: impl FnMut(&GlitchApp) -> bool,
) -> bool {
    let t0 = std::time::Instant::now();
    while t0.elapsed() < Duration::from_secs(secs) {
        h.run_steps(1);
        if f(h.state()) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

fn video(app: &GlitchApp) -> &gc_app::video::VideoTab {
    app.shell.tab().unwrap().video.as_ref().unwrap()
}

#[test]
fn video_seek_play_and_trim() {
    let Some((tools, path)) = test_video("test-video.mp4") else {
        return;
    };
    let mut h = harness();
    h.state_mut().shell.open(path.clone());
    h.run_steps(2);
    let info = video(h.state()).info.clone();
    assert_eq!((info.width, info.height, info.frames), (320, 240, 30));
    assert!(info.has_audio);
    h.state_mut().shell.with_tab(|t| {
        t.add_effect("atkinson");
    });

    // Frame 10: the document source = the file's 10th frame, without a "modified" mark from the frame.
    h.state_mut()
        .shell
        .with_tab(|t| t.video.as_mut().unwrap().seek(10));
    assert!(run_until(&mut h, 20, |a| video(a).frame == 10));
    let want = gc_video::reader::read_frame(&tools, &path, &info, 10).unwrap();
    assert!(h.state().shell.tab().unwrap().doc.source == want.into());

    // Keys: → +1, Shift+→ +10, I / O — trim.
    h.key_press(egui::Key::ArrowRight);
    assert!(run_until(&mut h, 20, |a| video(a).frame == 11));
    h.key_press(egui::Key::I);
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::ArrowRight);
    assert!(run_until(&mut h, 20, |a| video(a).frame == 21));
    h.key_press(egui::Key::O);
    h.run_steps(1);
    assert_eq!(
        (video(h.state()).in_point, video(h.state()).out_point),
        (11, 21)
    );

    // Space — playback; frames run within the trim (with repeat).
    h.key_press(egui::Key::Space);
    h.run_steps(1);
    assert!(video(h.state()).playing());
    let mut seen = std::collections::BTreeSet::new();
    run_until(&mut h, 4, |a| {
        seen.insert(video(a).frame);
        false
    });
    assert!(seen.len() >= 5, "{seen:?}");
    assert!(seen.iter().all(|k| (11..=21).contains(k)), "{seen:?}");
    // An effect try-on during video playback does not drop off with new frames.
    h.state_mut().shell.set_try_on(
        "fx/bayer",
        "Bayer".into(),
        gc_app::state::Addition::Effect("bayer".into()),
    );
    let f0 = video(h.state()).frame;
    assert!(run_until(&mut h, 10, |a| video(a).frame != f0));
    h.run_steps(3);
    assert!(
        h.state().shell.try_on.is_some(),
        "try-on dropped by video playback"
    );
    h.state_mut().shell.cancel_try_on();
    h.key_press(egui::Key::Space);
    h.run_steps(1);
    assert!(!video(h.state()).playing());

    h.state_mut()
        .shell
        .with_tab(|t| t.video.as_mut().unwrap().seek(15));
    assert!(run_until(&mut h, 20, |a| video(a).frame == 15));
    settle(&mut h);
    let t = h.state().shell.tab().unwrap();
    let r = &h.state().shell.renders[&t.uid];
    assert!(r.errors.is_empty());
    assert_eq!(r.shown_generation, t.generation);
    snap(&mut h, "09-video-timeline");
}

#[test]
fn video_frame_cache_precache_and_reuse() {
    let Some((_, path)) = test_video("test-video-cache.mp4") else {
        return;
    };
    let mut h = harness();
    h.state_mut().shell.open(path);
    h.run_steps(2);
    h.state_mut().shell.with_tab(|t| {
        t.add_effect("atkinson");
    });
    settle(&mut h);
    let active = h.state().shell.active;
    let fx = h.state_mut().shell.video_fx(active).unwrap();

    // "Cache": all 30 trim frames get into the cache.
    h.state_mut().shell.toggle_precache();
    assert!(run_until(&mut h, 120, |a| {
        a.shell
            .frame_cache
            .frames(&fx)
            .iter()
            .filter(|f| f.1)
            .count()
            == 30
            && video(a).precache.as_ref().is_some_and(|p| p.finished())
    }));
    h.run_steps(2);
    snap(&mut h, "36-video-cache");

    // A seek to a ready frame shows it right away, and it is the same result as a render.
    h.state_mut()
        .shell
        .with_tab(|t| t.video.as_mut().unwrap().seek(20));
    assert!(run_until(&mut h, 20, |a| video(a).frame == 20));
    assert!(run_until(&mut h, 5, |a| {
        let t = a.shell.tab().unwrap();
        a.shell.renders[&t.uid].shown_generation == t.generation
    }));
    let t = h.state().shell.tab().unwrap();
    let shown = h.state().shell.renders[&t.uid].image.clone().unwrap();
    let cpu = gc_algos::Renderer::new(0).render(&t.doc).image;
    assert_eq!(
        h.state().shell.frame_cache.get(&fx, 20, true).unwrap().0,
        *cpu
    );
    assert_eq!(*shown, *cpu);

    // Changing effects — a different key: old frames are not shown.
    h.state_mut().shell.with_tab(|t| {
        t.add_effect("bayer-matrix");
    });
    h.run_steps(2);
    let fx2 = h.state_mut().shell.video_fx(active).unwrap();
    assert_ne!(fx, fx2);
    assert!(h.state().shell.frame_cache.frames(&fx2).len() <= 1);
}

#[test]
fn video_export_window_and_file() {
    let Some((tools, path)) = test_video("test-video-export.mp4") else {
        return;
    };
    let mut h = harness();
    h.state_mut().shell.open(path.clone());
    h.run_steps(2);
    h.state_mut().shell.with_tab(|t| {
        t.add_effect("bayer-matrix");
        let v = t.video.as_mut().unwrap();
        v.set_in(5);
        v.set_out(24);
    });
    h.key_press_modifiers(
        egui::Modifiers::COMMAND | egui::Modifiers::ALT,
        egui::Key::E,
    );
    settle(&mut h);
    assert!(h.state().shell.export.open);
    snap(&mut h, "10-video-export");

    let out = out_dir().join("test-video-export-out.mp4");
    let _ = std::fs::remove_file(&out);
    h.state_mut().shell.export.opts.scale = 0.5;
    h.state_mut().shell.start_export(out.clone());
    assert!(run_until(&mut h, 60, |a| a.shell.export.running.is_none()));
    let m = h.state().shell.message.as_ref().unwrap();
    assert!(!m.error, "{}", m.text);
    assert!(!h.state().shell.export.open);
    let i = gc_video::probe(&tools, &out).unwrap();
    assert_eq!((i.width, i.height, i.frames), (160, 120, 20));
    assert!(i.has_audio);

    // The source cannot be overwritten.
    h.state_mut().shell.start_export(path);
    assert!(h.state().shell.export.running.is_none());
    assert!(h.state().shell.message.as_ref().unwrap().error);
}

/// Dragging a slider on a large document and releasing: the shown generation does not
/// decrease, and the first result after release is the final value.
#[test]
fn slider_release_shows_final_value() {
    let mut h = harness();
    let mut t = sample_tab_sized(2600, 1800);
    let fx = t.add_effect("atkinson");
    h.state_mut().shell.add_tab(t);
    settle(&mut h);
    let status = egui::pos2(700.0, 890.0);
    h.event(egui::Event::PointerMoved(status));
    h.event(egui::Event::PointerButton {
        pos: status,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    let gen_of = |a: &GlitchApp| {
        let t = a.shell.tab().unwrap();
        (t.generation, a.shell.renders[&t.uid].shown_generation)
    };
    // A reduced preview would have a different dithering pattern — only the full resolution is shown.
    let preview_of = |a: &GlitchApp| a.shell.renders[&a.shell.tab().unwrap().uid].preview;
    let mut previews = false;
    let mut shown = Vec::new();
    for i in 0..40 {
        h.state_mut().shell.with_tab(|t| {
            t.begin_edit(fx);
            if let gc_core::LayerKind::Effect(e) = &mut t.doc.find_mut(fx).unwrap().kind {
                e.lum_threshold = i as f32 * 0.01;
            }
        });
        h.run_steps(1);
        shown.push(gen_of(h.state()).1);
        previews |= preview_of(h.state());
        std::thread::sleep(Duration::from_millis(15));
    }
    h.event(egui::Event::PointerButton {
        pos: status,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    let (final_gen, before) = gen_of(h.state());
    let mut after = vec![before];
    let t0 = std::time::Instant::now();
    while t0.elapsed() < Duration::from_secs(60) {
        h.run_steps(1);
        let (g, s) = gen_of(h.state());
        assert_eq!(g, final_gen);
        previews |= preview_of(h.state());
        if *after.last().unwrap() != s {
            after.push(s);
        }
        if s == final_gen && !h.state().shell.rendering() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    eprintln!("during drag: {shown:?}\nafter release: {after:?} final {final_gen}");
    assert!(!previews, "a reduced preview was shown");
    let all: Vec<u64> = shown.iter().chain(&after).copied().collect();
    assert!(all.windows(2).all(|w| w[0] <= w[1]), "went back: {all:?}");
    // The first change after release is the final value right away (or it was already shown).
    assert_eq!(
        after.get(1).unwrap_or(&after[0]),
        &final_gen,
        "stale result after release: {after:?}"
    );
}

#[test]
fn try_on_then_apply_or_cancel() {
    use gc_app::state::Addition;
    let mut h = harness();
    let mut t = sample_tab();
    let first = t.add_effect("atkinson");
    t.selected = Some(first);
    h.state_mut().shell.add_tab(t);
    settle(&mut h);
    let layers0 = h.state().shell.tab().unwrap().doc.layers.clone();
    let undo0 = h.state().shell.tab().unwrap().history.can_undo();

    // Try-on: the document and history are unchanged, the render has the addition.
    h.state_mut().shell.set_try_on(
        "fx/bayer-matrix",
        "Bayer Matrix".into(),
        Addition::Effect("bayer-matrix".into()),
    );
    settle(&mut h);
    {
        let s = &h.state().shell;
        let t = s.tab().unwrap();
        assert_eq!(t.doc.layers, layers0);
        assert_eq!(t.history.can_undo(), undo0);
        assert!(s.try_on.is_some());
        assert_eq!(s.renders[&t.uid].shown_generation, t.generation);
    }
    snap(&mut h, "11-try-on");

    // Esc — cancel.
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    assert!(h.state().shell.try_on.is_none());
    assert_eq!(h.state().shell.tab().unwrap().doc.layers, layers0);

    // A try-on again and Enter — a new layer above the selected one; the first effect is not replaced.
    h.state_mut().shell.set_try_on(
        "fx/bayer-matrix",
        "Bayer Matrix".into(),
        Addition::Effect("bayer-matrix".into()),
    );
    h.run_steps(1);
    h.key_press(egui::Key::Enter);
    h.run_steps(2);
    let t = h.state().shell.tab().unwrap();
    assert!(h.state().shell.try_on.is_none());
    assert_eq!(t.doc.layers.len(), layers0.len() + 1);
    assert_eq!(
        t.doc.find(first).unwrap().kind,
        layers0.iter().find(|l| l.id == first).unwrap().kind
    );
    let top = t
        .doc
        .layers
        .iter()
        .position(|l| l.id == t.selected.unwrap())
        .unwrap();
    assert_eq!(
        top,
        t.doc.layers.iter().position(|l| l.id == first).unwrap() + 1
    );
    assert!(t.dirty);

    // Any document change removes the try-on.
    h.state_mut()
        .shell
        .set_try_on("preset/x", "X".into(), Addition::Effect("halftone".into()));
    h.state_mut().shell.with_tab(|t| t.undo());
    h.run_steps(2);
    assert!(h.state().shell.try_on.is_none());
}

#[test]
fn postfx_panel() {
    use egui_kittest::kittest::Queryable;
    use gc_app::ui::Panel;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::Uk);
    let mut d = egui_dock::DockState::new(vec![Panel::Canvas]);
    d.main_surface_mut()
        .split_right(egui_dock::NodeIndex::root(), 0.66, vec![Panel::Inspector]);
    h.state_mut().dock = d;
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    // The Inspector "Post-processing (1)" section is expanded because one card is on.
    let x = h.get_by_label("Постобробка (1)").rect().center().x;
    scroll_to(&mut h, "Тонування", egui::pos2(x, 450.0), 860.0);
    // Turn toning on with its card.
    h.get_by_label("Тонування").click();
    h.run_steps(2);
    let t = h.state().shell.tab().unwrap();
    let l = t.doc.find(t.selected.unwrap()).unwrap();
    let gc_core::LayerKind::Effect(e) = &l.kind else {
        panic!()
    };
    assert!(e.post.tint.enabled && e.post.chromatic.enabled);
    settle(&mut h);
    snap(&mut h, "12-postfx");
}

/// Every character of the translations exists in the egui fonts (otherwise — a panic while drawing a tooltip).
#[test]
fn every_translation_glyph_exists() {
    let mut h = harness();
    h.run_steps(1);
    let font = egui::FontId::proportional(14.0);
    for (name, src) in [("uk", gc_app::i18n::UK_FTL), ("en", gc_app::i18n::EN_FTL)] {
        for line in src.lines().filter(|l| !l.trim_start().starts_with('#')) {
            for c in line
                .chars()
                .filter(|c| !c.is_whitespace() && !c.is_control())
            {
                let ok = h.ctx.fonts_mut(|f| f.has_glyph(&font, c));
                assert!(ok, "{name}: no glyph {c:?} in: {line}");
            }
        }
    }
    // Icons in string literals of the UI code (not in comments).
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = vec![dir.join("lib.rs"), dir.join("canvas.rs")];
    files.extend(
        std::fs::read_dir(dir.join("ui"))
            .unwrap()
            .map(|e| e.unwrap().path()),
    );
    for f in files {
        let src = std::fs::read_to_string(&f).unwrap();
        for line in src.lines() {
            let code = line.split("//").next().unwrap_or("");
            for (i, lit) in code.split('"').enumerate() {
                if i % 2 == 0 {
                    continue;
                }
                for c in lit.chars().filter(|c| *c as u32 > 0x2000) {
                    let ok = h.ctx.fonts_mut(|f| f.has_glyph(&font, c));
                    assert!(ok, "{}: no glyph {c:?} in: {line}", f.display());
                }
            }
        }
    }
}

#[test]
fn palette_editor() {
    use egui_kittest::kittest::Queryable;
    use gc_app::palettes::{Library, Sel};
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::Uk);
    h.state_mut().shell.palettes = Library::in_memory();
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    h.state_mut().shell.palette_editor.open = true;
    h.run_steps(2);
    // Colours from an image → a new custom palette, opened in the editor.
    h.state_mut().shell.palette_editor.extract_n = 6;
    h.get_by_label("Кольори з зображення").click();
    h.run_steps(2);
    let s = &h.state().shell;
    assert_eq!(s.palette_editor.sel, Sel::Custom(0));
    let p = s.palettes.custom[0].palette.clone();
    assert_eq!(p.colors.len(), 6);
    assert_eq!(p.name, "З «sample»");
    // The eyedropper adds a result colour.
    h.get_by_label_contains("Піпетка").click();
    h.run_steps(1);
    assert!(h.state().shell.palette_editor.eyedropper);
    h.state_mut().shell.eyedrop([10.0, 10.0]);
    assert_eq!(h.state().shell.palettes.custom[0].palette.colors.len(), 7);
    assert!(!h.state().shell.palette_editor.eyedropper);
    // The added colour is the one being edited; a click on a swatch picks another.
    assert_eq!(h.state().shell.palette_editor.color, 6);
    let second = h.state().shell.palettes.custom[0].palette.colors[1].to_hex();
    h.run_steps(1);
    h.get_by_label(&second).click();
    h.run_steps(2);
    assert_eq!(h.state().shell.palette_editor.color, 1);
    // The hex code in the picker below changes exactly that colour.
    let hex = h.get_by_label("HEX");
    hex.focus();
    h.run_steps(1);
    h.get_by_label("HEX").type_text("");
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.get_by_label("HEX").type_text("#12ab34");
    h.run_steps(2);
    let colors = h.state().shell.palettes.custom[0].palette.colors.clone();
    assert_eq!(colors[1], gc_palette::Rgb(0x12, 0xab, 0x34));
    assert_eq!(colors.len(), 7);
    // "+" adds a copy of the selected colour after it and selects the copy.
    h.key_press(egui::Key::Escape);
    h.run_steps(1);
    h.get_by_label("Додати копію вибраного кольору").click();
    h.run_steps(2);
    let colors = h.state().shell.palettes.custom[0].palette.colors.clone();
    assert_eq!(colors.len(), 8);
    assert_eq!(colors[2], gc_palette::Rgb(0x12, 0xab, 0x34));
    assert_eq!(h.state().shell.palette_editor.color, 2);
    // Apply to the selected effect — one history step.
    h.get_by_label("Застосувати до вибраного ефекту").click();
    h.run_steps(2);
    let t = h.state().shell.tab().unwrap();
    let gc_core::LayerKind::Effect(e) = &t.doc.find(t.selected.unwrap()).unwrap().kind else {
        panic!()
    };
    assert_eq!(e.palette.name, "З «sample»");
    assert_eq!(e.palette.colors.len(), 8);
    settle(&mut h);
    snap(&mut h, "13-palettes");
}

#[test]
fn colour_layer_takes_a_gradient() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness();
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    h.state_mut().shell.color = gc_palette::Rgb(255, 0, 0);
    h.state_mut().shell.add_color_layer();
    settle(&mut h);
    // Fill: Colour → Gradient in the inspector.
    h.get_by_label("Gradient").click();
    h.run_steps(2);
    let t = h.state().shell.tab().unwrap();
    let gc_core::LayerKind::Path(p) = &t.doc.find(t.selected.unwrap()).unwrap().kind else {
        panic!("not a path layer")
    };
    let Some(gc_core::Fill::Gradient { stops, .. }) = &p.fill_gradient else {
        panic!("no gradient: {:?}", p.fill_gradient)
    };
    assert_eq!(stops[0].1, gc_palette::Rgb(255, 0, 0));
    settle(&mut h);
    let img = h.state().shell.result_image().unwrap();
    let (l, r) = (img.get_pixel(2, 320).0, img.get_pixel(957, 320).0);
    assert!(l[0] > 230 && l[2] < 40, "left {l:?}");
    assert!(r[0] < 100 && r[2] > 200, "right {r:?}");
    // Back to one colour: the gradient's first colour stays.
    h.get_by_label("Color").click();
    h.run_steps(2);
    let t = h.state().shell.tab().unwrap();
    let gc_core::LayerKind::Path(p) = &t.doc.find(t.selected.unwrap()).unwrap().kind else {
        panic!()
    };
    assert!(p.fill_gradient.is_none());
    assert_eq!(p.fill, Some(gc_palette::Rgb(255, 0, 0)));
}

#[test]
fn edge_cells_choice_for_effects_in_cells() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    let label = "Edge cells";
    // Atkinson in single pixels: nothing to keep whole.
    assert!(h.query_by_label(label).is_none());
    let fx = h.state().shell.tab().unwrap().selected.unwrap();
    let tab = h.state_mut().shell.tab_mut().unwrap();
    if let gc_core::LayerKind::Effect(e) = &mut tab.doc.find_mut(fx).unwrap().kind {
        e.dpi_scale = 4;
    }
    settle(&mut h);
    scroll_to(&mut h, label, egui::pos2(1240.0, 300.0), 530.0);
    let row = h.get_by_label(label).rect().center().y;
    h.query_all_by_role(egui::accesskit::Role::ComboBox)
        .find(|n| (n.rect().center().y - row).abs() < 8.0)
        .expect("edge cells combo")
        .click();
    h.run_steps(2);
    h.get_by_label("Whole, solid").click();
    h.run_steps(2);
    let t = h.state().shell.tab().unwrap();
    assert_eq!(t.selected, Some(fx));
    let gc_core::LayerKind::Effect(e) = &t.doc.find(fx).unwrap().kind else {
        panic!()
    };
    assert_eq!(e.cell_edges, gc_core::CellEdges::Solid);
}

#[test]
fn print_window_and_export_of_every_document() {
    use egui::{Key, Modifiers};
    use egui_kittest::kittest::Queryable;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    // Ctrl+P — the page with the picture; Fill and A5 change the layout.
    h.key_press_modifiers(Modifiers::COMMAND, Key::P);
    h.run_steps(3);
    assert!(h.state().shell.print.is_some());
    h.get_by_label("Fill").click();
    h.run_steps(2);
    let o = &h.state().shell.print.as_ref().unwrap().opts;
    assert_eq!(o.fit, gc_app::print::Fit::Fill);
    snap(&mut h, "60-print");
    h.get_by_label("Cancel").click();
    h.run_steps(2);
    assert!(h.state().shell.print.is_none());
    // Every open document, each its own file: into a folder and into one archive.
    let dir = out_dir().join("export-all");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let to = gc_app::image_export::Batch::Folder;
    assert!(h.state_mut().shell.export_all_to(&dir, to));
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    names.sort();
    assert_eq!(names, ["sample-glitch-2.png", "sample-glitch.png"]);
    let zip = dir.join("all.zip");
    assert!(
        h.state_mut()
            .shell
            .export_all_to(&zip, gc_app::image_export::Batch::Zip)
    );
    assert!(std::fs::metadata(&zip).unwrap().len() > 1000);
    // The export window offers it when several documents are open.
    h.state_mut().shell.open_export();
    h.run_steps(3);
    assert!(h.query_by_label("To a ZIP archive…").is_some());
}

#[test]
fn workspace_layout_toggle_and_persist() {
    use gc_app::ui::{self, Panel};
    // Serialisation both ways; corrupt or without a canvas — rejected.
    let d = ui::default_dock();
    let json = ui::layout_to_json(&d);
    let back = ui::layout_from_json(&json).expect("roundtrip");
    let tabs = |d: &egui_dock::DockState<Panel>| {
        d.iter_all_tabs().map(|(p, t)| (p, *t)).collect::<Vec<_>>()
    };
    assert_eq!(tabs(&back), tabs(&d));
    assert!(ui::layout_from_json("{oops").is_none());
    let no_canvas = egui_dock::DockState::new(vec![Panel::Layers]);
    assert!(ui::layout_from_json(&ui::layout_to_json(&no_canvas)).is_none());

    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::Uk);
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    // "Window" → hide History, show Timeline; the canvas stays.
    h.state_mut().shell.toggle_panel = Some(Panel::History);
    h.run_steps(2);
    assert!(h.state().dock.find_tab(&Panel::History).is_none());
    assert!(!h.state().shell.open_panels.contains(&Panel::History));
    h.state_mut().shell.toggle_panel = Some(Panel::Timeline);
    h.run_steps(2);
    assert!(h.state().dock.find_tab(&Panel::Timeline).is_some());
    h.state_mut().shell.toggle_panel = Some(Panel::History);
    h.run_steps(2);
    assert!(h.state().dock.find_tab(&Panel::History).is_some());
    // A different layout: layers as a separate column to the left of the canvas.
    {
        let dock = &mut h.state_mut().dock;
        ui::close_panel(dock, Panel::Layers);
        let s = dock.main_surface_mut();
        let (canvas, _) = s.find_tab(&Panel::Canvas).unwrap();
        s.split_left(canvas, 0.22, vec![Panel::Layers]);
    }
    ui::close_panel(&mut h.state_mut().dock, Panel::Canvas);
    assert!(
        h.state().dock.find_tab(&Panel::Canvas).is_some(),
        "canvas stays"
    );
    settle(&mut h);
    snap(&mut h, "14-custom-layout");
    // Workspaces: "Video" — the timeline; "Minimal" — only the canvas and the Inspector.
    h.state_mut().shell.workspace = Some(ui::Workspace::Video);
    h.run_steps(2);
    assert!(h.state().dock.find_tab(&Panel::Timeline).is_some());
    h.state_mut().shell.workspace = Some(ui::Workspace::Minimal);
    h.run_steps(2);
    let all = tabs(&h.state().dock)
        .into_iter()
        .map(|(_, t)| t)
        .collect::<Vec<_>>();
    assert_eq!(all, [Panel::Canvas, Panel::Inspector]);
    // The panel tabs have no crosses (closing is via the "Window" menu).
    use egui_kittest::kittest::Queryable;
    assert!(h.query_by_label("Інспектор").is_some());
    assert_eq!(
        h.query_all_by_label("×").count(),
        1,
        "only the document tab"
    );
}

#[test]
fn layers_panel_select_drag_menu_rename() {
    use egui::{Event, Key, Modifiers, PointerButton};
    use egui_kittest::kittest::Queryable;
    use gc_app::ui::Panel;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    let mut t = sample_tab();
    // Unique names: "Atkinson" is also in the effect gallery.
    for (l, n) in t
        .doc
        .layers
        .iter_mut()
        .zip(["Layer A", "Layer B", "Layer C"])
    {
        l.name = n.into();
    }
    let [a, b, c] = [0, 1, 2].map(|i| t.doc.layers[i].id);
    h.state_mut().shell.add_tab(t);
    // More room for layers: without the Inspector.
    gc_app::ui::close_panel(&mut h.state_mut().dock, Panel::Inspector);
    settle(&mut h);
    show_panel(&mut h, Panel::Layers);
    h.run_steps(2);
    let tab = |h: &Harness<'static, GlitchApp>| h.state().shell.tab().unwrap().doc.clone();
    let targets = |h: &Harness<'static, GlitchApp>| h.state().shell.tab().unwrap().targets();
    let kids = |d: &gc_core::Document, g| {
        d.find(g)
            .unwrap()
            .children()
            .unwrap()
            .iter()
            .map(|l| l.id)
            .collect::<Vec<_>>()
    };

    // Click, Ctrl+click — two selected; Ctrl+G groups them in place of the topmost.
    h.get_by_label("Layer A").click();
    h.run_steps(1);
    h.get_by_label("Layer C")
        .click_modifiers(Modifiers::COMMAND);
    h.run_steps(1);
    assert_eq!(targets(&h), [a, c]);
    h.key_press_modifiers(Modifiers::COMMAND, Key::G);
    h.run_steps(2);
    let d = tab(&h);
    let g = d.layers[1].id;
    assert_eq!((d.layers[0].id, kids(&d, g)), (b, vec![a, c]));

    // Dragging B with the mouse to the middle of a group row — inside, at the top.
    let from = h.get_by_label("Layer B").rect().center();
    let to = h.get_by_label("Group").rect().center();
    h.event(Event::PointerMoved(from));
    h.event(Event::PointerButton {
        pos: from,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    h.run_steps(1);
    for k in 1..=6 {
        h.event(Event::PointerMoved(from.lerp(to, k as f32 / 6.0)));
        h.run_steps(1);
    }
    h.event(Event::PointerButton {
        pos: to,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    h.run_steps(2);
    let d = tab(&h);
    assert_eq!(d.layers.len(), 1);
    assert_eq!(kids(&d, g), [a, c, b]);

    // F2 — in-place renaming; Enter saves.
    h.get_by_label("Layer B").click();
    h.run_steps(1);
    h.key_press(Key::F2);
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.event(Event::Text("Glitch".into()));
    h.run_steps(1);
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert_eq!(tab(&h).find(b).unwrap().name, "Glitch");

    // Lock: Ctrl+/; deleting a locked one — an explanation in the status bar.
    h.get_by_label("Layer C").click();
    h.run_steps(1);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Slash);
    h.run_steps(1);
    assert!(tab(&h).find(c).unwrap().locked);
    h.key_press(Key::Delete);
    h.run_steps(2);
    assert!(tab(&h).find(c).is_some());
    let msg = h.state().shell.message.as_ref().map(|m| m.text.clone());
    assert!(msg.is_some_and(|m| m.contains("locked")));
    settle(&mut h);
    snap(&mut h, "15-layers-panel");

    // The group context menu → "Ungroup".
    h.get_by_label("Group").click_secondary();
    h.run_steps(2);
    h.get_by_label_contains("Ungroup").click();
    h.run_steps(2);
    assert_eq!(
        tab(&h).layers.iter().map(|l| l.id).collect::<Vec<_>>(),
        [a, c, b]
    );
    // Ctrl+E — merge with the one below (the lower one locked — no); after unlocking — yes.
    h.get_by_label("Glitch").click();
    h.run_steps(1);
    h.key_press_modifiers(Modifiers::COMMAND, Key::E);
    h.run_steps(1);
    assert_eq!(tab(&h).layers.len(), 3);
    h.get_by_label("Layer C").click();
    h.key_press_modifiers(Modifiers::COMMAND, Key::Slash);
    h.get_by_label("Glitch").click();
    h.run_steps(1);
    h.key_press_modifiers(Modifiers::COMMAND, Key::E);
    h.run_steps(2);
    let d = tab(&h);
    assert_eq!(d.layers.len(), 2);
    assert!(matches!(d.layers[1].kind, gc_core::LayerKind::Image(_)));
    // Ctrl+Shift+E — flatten everything.
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::E);
    h.run_steps(2);
    assert_eq!(tab(&h).layers.len(), 1);
    // Video export is now Ctrl+Alt+E, and for a photo it opens nothing.
    assert!(!h.state().shell.export.open);
}

#[test]
fn image_layer_place_move_and_nudge() {
    use egui::{Key, Modifiers};
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    // A 200×120 sticker image with a transparent circle.
    let png = out_dir().join("test-sticker.png");
    Image::from_fn(200, 120, |x, y| {
        let d = ((x as f32 - 100.0).powi(2) + (y as f32 - 60.0).powi(2)).sqrt();
        let a = if d < 55.0 { 255 } else { 0 };
        image::Rgba([250, (x + y) as u8, 60, a])
    })
    .save(&png)
    .unwrap();
    h.state_mut().shell.place_image_path(&png);
    h.run_steps(1);
    let pos = |h: &Harness<'static, GlitchApp>| {
        let t = h.state().shell.tab().unwrap();
        let l = t.doc.find(t.selected.unwrap()).unwrap();
        match &l.kind {
            gc_core::LayerKind::Image(im) => (l.name.clone(), im.x, im.y),
            _ => panic!("not an image layer"),
        }
    };
    assert_eq!(pos(&h), ("test-sticker".into(), 380, 260));

    // "Move": dragging with the mouse — one history step.
    h.state_mut().shell.tool = gc_app::Tool::Move;
    h.run_steps(1);
    let rect = h
        .ctx
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::unique("canvas-rect")))
        .expect("canvas");
    let zoom = h.state().shell.tab().unwrap().view.zoom;
    let steps = h.state().shell.tab().unwrap().history.position();
    let c = rect.center();
    drag(&mut h, c, c + egui::vec2(100.0, -50.0) * zoom);
    let (_, x, y) = pos(&h);
    assert!((x - 480).abs() <= 1 && (y - 210).abs() <= 1, "{x},{y}");
    assert_eq!(h.state().shell.tab().unwrap().history.position(), steps + 1);
    // Arrows: 1 px, with Shift — 10 px.
    h.key_press(Key::ArrowRight);
    h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowDown);
    h.run_steps(2);
    assert_eq!(pos(&h), ("test-sticker".into(), x + 1, y + 10));
    settle(&mut h);
    snap(&mut h, "16-image-layer");

    // Dropping a file — one more layer in the same document, without a new tab;
    // with Alt — a separate tab.
    let n = h.state().shell.tab().unwrap().doc.layers.len();
    #[derive(Debug)]
    struct Dropped(std::path::PathBuf);
    impl egui::DroppedFile for Dropped {
        fn path(&self) -> &std::path::Path {
            &self.0
        }
        fn bytes(&self) -> Result<Vec<u8>, String> {
            std::fs::read(&self.0).map_err(|e| e.to_string())
        }
    }
    h.input_mut()
        .dropped_files
        .push(Arc::new(Dropped(png.clone())));
    h.run_steps(2);
    assert_eq!(h.state().shell.tabs.len(), 1);
    assert_eq!(h.state().shell.tab().unwrap().doc.layers.len(), n + 1);
    h.event(egui::Event::ModifiersChanged(Modifiers::ALT));
    h.input_mut()
        .dropped_files
        .push(Arc::new(Dropped(png.clone())));
    h.run_steps(1);
    h.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    h.run_steps(1);
    assert_eq!(h.state().shell.tabs.len(), 2);
    std::fs::remove_file(&png).ok();
}

#[test]
fn image_export_window_and_file() {
    let mut h = harness();
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    h.key_press_modifiers(
        egui::Modifiers::COMMAND | egui::Modifiers::ALT,
        egui::Key::E,
    );
    h.run_steps(2);
    assert!(h.state().shell.export.open);
    h.state_mut().shell.export.image.format = gc_app::image_export::ImageFormat::Jpeg;
    h.state_mut().shell.export.image.scale = 0.5;
    settle_export(&mut h);
    snap(&mut h, "17-image-export");
    let out = out_dir().join("test-image-export.jpg");
    let _ = std::fs::remove_file(&out);
    assert!(h.state_mut().shell.export_image(&out));
    let img = image::open(&out).unwrap();
    assert_eq!((img.width(), img.height()), (480, 320));
    std::fs::remove_file(&out).ok();
}

#[test]
fn image_export_preview_presets_and_background() {
    use egui_kittest::kittest::Queryable;
    use gc_app::image_export::{ImageFormat, Upscale};
    let mut h = harness();
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    h.state_mut().shell.with_tab(|t| {
        t.add_effect("halftone");
    });
    h.state_mut().shell.open_export();
    settle_export(&mut h);
    // The file size of the actual PNG is shown.
    let d = h.state().shell.export.preview.done.as_ref().unwrap();
    let png = *d.bytes.as_ref().unwrap().as_ref().unwrap();
    assert_eq!(d.image.as_ref().unwrap().dimensions(), (960, 640));
    // The "×2" preset and the JPEG card: a high-quality 2× picture on black.
    h.get_by_label("×2").click();
    h.get_by_label("JPEG").click();
    h.run_steps(2);
    h.get_by_label("Black").click();
    settle_export(&mut h);
    let s = &h.state().shell;
    assert_eq!(s.export.image.scale, 2.0);
    assert_eq!(s.export.image.format, ImageFormat::Jpeg);
    assert_eq!(s.export.image.upscale, Upscale::Detailed);
    assert_eq!(s.export.image.background, [0; 3]);
    let d = s.export.preview.done.as_ref().unwrap();
    assert_eq!(d.image.as_ref().unwrap().dimensions(), (1920, 1280));
    let jpg = *d.bytes.as_ref().unwrap().as_ref().unwrap();
    assert_ne!(jpg, png);
    // A click on the thumbnail moves the 1:1 fragment there.
    let thumb = h
        .get_by_label("Click the picture to choose the part shown at 100 %")
        .rect();
    let at = egui::pos2(thumb.left() + 40.0, thumb.top() - 40.0);
    click_at(&mut h, at);
    let f = h.state().shell.export.preview.focus;
    assert!(f[0] < 0.3 && f[1] > 0.7, "{f:?}");
    snap(&mut h, "54-image-export-preview");
    // The wheel over the fragment zooms it: two notches — 300 %, a third of the pixels across.
    let label = h
        .get_by_label("100 % — one pixel of the file per screen pixel")
        .rect();
    let over = egui::pos2(label.left() + 100.0, label.top() - 100.0);
    let wheel = |h: &mut Harness<'static, GlitchApp>, notches: f32| {
        h.event(egui::Event::PointerMoved(over));
        h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, notches),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: egui::Modifiers::NONE,
        });
        h.run_steps(3);
    };
    wheel(&mut h, 1.0);
    wheel(&mut h, 1.0);
    assert_eq!(h.state().shell.export.preview.zoom(), 3.0);
    assert!(h.query_by_label_contains("300 %").is_some());
    let tex = h.state().shell.export.preview.frag_tex.as_ref().unwrap();
    assert_eq!(tex.1.resolution(), [80, 80], "240 points at 300 %");
    snap(&mut h, "54b-image-export-zoomed");
    wheel(&mut h, -2.0);
    assert_eq!(h.state().shell.export.preview.zoom(), 1.0);
    // "1080p": the shorter side becomes 1080.
    h.get_by_label("1080p").click();
    h.run_steps(2);
    assert!((h.state().shell.export.image.scale - 1080.0 / 640.0).abs() < 1e-4);
    h.key_press(egui::Key::Escape);
    h.state_mut().shell.export.open = false;
    h.run_steps(2);
    assert!(!h.state().shell.export.preview.busy());
}

#[test]
fn image_export_picks_size_and_frame() {
    use gc_app::image_export::ImageFormat;
    // An animated photo: a picture from the chosen frame differs from another frame.
    let mut h = harness();
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    h.state_mut().shell.with_tab(|t| {
        t.add_effect("confetti");
    });
    h.run_steps(2);
    // The frame in the window is the active one now; the timeline was scrubbed — the frame follows it.
    h.state_mut().shell.with_tab(|t| {
        t.anim.pause();
        t.seek_anim(5);
    });
    h.state_mut().shell.open_export();
    h.state_mut().shell.export.anim = false;
    assert_eq!(h.state().shell.export.frame, 5);
    h.state_mut().shell.with_tab(|t| t.seek_anim(12));
    h.run_steps(2);
    assert_eq!(h.state().shell.export.frame, 12);
    assert!(h.state().shell.still_frames() > 10);
    h.state_mut().shell.export.image.format = ImageFormat::Tiff;
    h.state_mut().shell.export.image.scale = 0.25;
    settle_export(&mut h);
    snap(&mut h, "49-image-export-frame");
    let dir = out_dir();
    let mut frames = Vec::new();
    for (k, name) in [(0u64, "f0"), (7, "f7"), (0, "f0b")] {
        h.state_mut().shell.export.frame = k;
        let out = dir.join(format!("test-export-{name}.tif"));
        assert!(h.state_mut().shell.export_image(&out));
        let img = image::open(&out).unwrap().to_rgba8();
        assert_eq!(img.dimensions(), (240, 160));
        frames.push(img);
        std::fs::remove_file(&out).ok();
    }
    assert_ne!(frames[0], frames[1], "frame 7 differs from frame 0");
    assert_eq!(frames[0], frames[2], "same frame, same picture");

    // Video: a frame as a picture is exactly that frame of the file, not the shown one.
    let Some((tools, path)) = test_video("test-video-still.mp4") else {
        return;
    };
    let mut h = harness();
    h.state_mut().shell.open(path.clone());
    h.run_steps(2);
    settle(&mut h);
    h.state_mut().shell.open_export();
    h.state_mut().shell.export.still = true;
    h.run_steps(2);
    assert_eq!(h.state().shell.still_frames(), 30);
    h.state_mut().shell.export.frame = 20;
    h.state_mut().shell.export.image.format = ImageFormat::Png;
    h.state_mut().shell.export.image.scale = 1.0;
    let out = dir.join("test-export-video-still.png");
    assert!(h.state_mut().shell.export_image(&out));
    let got = image::open(&out).unwrap().to_rgba8();
    let info = video(h.state()).info.clone();
    let want = gc_video::reader::read_frame(&tools, &path, &info, 20).unwrap();
    assert_eq!(got, want, "no layers: the 21st frame as is");
    std::fs::remove_file(&out).ok();
}

#[test]
fn paste_image_makes_document_or_layer() {
    let mut h = harness();
    // Without a document — a new document; with a document — a layer in it.
    h.state_mut().shell.paste_image(Image::new(30, 20), None);
    assert_eq!(h.state().shell.tabs.len(), 1);
    assert_eq!(h.state().shell.tab().unwrap().doc.width, 30);
    h.state_mut()
        .shell
        .paste_image(Image::new(10, 10), Some("logo".into()));
    let t = h.state().shell.tab().unwrap();
    assert_eq!(h.state().shell.tabs.len(), 1);
    assert_eq!(t.doc.layers.last().unwrap().name, "logo");
}

#[test]
fn compare_curtain_and_hold() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    h.get_by_label_contains("Compare").click();
    h.run_steps(2);
    assert_eq!(h.state().shell.compare, Some(0.5));
    // The curtain handle is dragged with the mouse.
    let rect = h
        .ctx
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::unique("canvas-rect")))
        .expect("canvas");
    let t = h.state().shell.tab().unwrap();
    let img = t
        .view
        .image_rect(rect, egui::vec2(t.doc.width as f32, t.doc.height as f32));
    let from = egui::pos2(img.center().x, rect.center().y);
    drag(&mut h, from, from + egui::vec2(-img.width() * 0.25, 0.0));
    let split = h.state().shell.compare.unwrap();
    assert!((split - 0.25).abs() < 0.03, "{split}");
    settle(&mut h);
    snap(&mut h, "18-compare");
    // A second click turns it off.
    h.get_by_label_contains("Compare").click();
    h.run_steps(2);
    assert_eq!(h.state().shell.compare, None);
}

#[test]
fn random_style_and_random_params() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    // "Random" on the options bar — a new history step for the selected effect.
    // Several times: random values must not create an extra "Edit" step from
    // slider rounding (1.7 → 1.7000000000000002).
    for i in 1..=6 {
        let steps = h.state().shell.tab().unwrap().history.position();
        h.get_by_label_contains("Random").click();
        h.run_steps(3);
        let tab = h.state().shell.tab().unwrap();
        assert_eq!(
            tab.history.position(),
            steps + 1,
            "click {i}: {:?}",
            tab.history.labels()
        );
    }
    // "Random style" in presets — a try-on; a second click — a different one.
    h.state_mut()
        .shell
        .open_library(gc_app::ui::library::LibTab::Presets);
    h.run_steps(2);
    h.get_by_label(&format!("{} Random style", gc_app::ui::icons::DICE))
        .click();
    h.run_steps(2);
    let first = h.state().shell.try_on.as_ref().map(|t| t.key.clone());
    assert!(first.as_deref().is_some_and(|k| k.starts_with("random/")));
    std::thread::sleep(Duration::from_millis(2));
    h.get_by_label(&format!("{} Random style", gc_app::ui::icons::DICE))
        .click();
    h.run_steps(2);
    let second = h.state().shell.try_on.as_ref().map(|t| t.key.clone());
    assert_ne!(first, second);
    settle(&mut h);
    snap(&mut h, "19-random-style");
    // Apply (Enter): the drawer closes, the group is selected; in the Inspector —
    // "Strength" and "Variation".
    h.key_press(egui::Key::Enter);
    h.run_steps(2);
    assert!(!h.state().shell.library_open);
    show_panel(&mut h, gc_app::ui::Panel::Inspector);
    h.run_steps(2);
    let tab = h.state().shell.tab().unwrap();
    let group = tab.selected.unwrap();
    assert!(matches!(
        tab.doc.find(group).unwrap().kind,
        gc_core::LayerKind::Group { .. }
    ));
    let before = tab.doc.find(group).unwrap().clone();
    let steps = tab.history.position();
    // "Strength" — in the context bar too.
    assert!(h.query_all_by_label_contains("Strength").count() >= 2);
    h.query_all_by_label_contains("Variation")
        .next()
        .unwrap()
        .click();
    h.run_steps(3);
    let tab = h.state().shell.tab().unwrap();
    assert_eq!(
        tab.history.position(),
        steps + 1,
        "{:?}",
        tab.history.labels()
    );
    assert_ne!(tab.doc.find(group).unwrap(), &before);
    // Mode: a preset group is pass-through; "Isolated" switches it in one history step.
    let isolated = |h: &Harness<'static, GlitchApp>| {
        matches!(
            h.state().shell.tab().unwrap().doc.find(group).unwrap().kind,
            gc_core::LayerKind::Group { isolated: true, .. }
        )
    };
    assert!(!isolated(&h));
    let steps = h.state().shell.tab().unwrap().history.position();
    h.get_by_label("Isolated").click();
    h.run_steps(3);
    assert!(isolated(&h));
    assert_eq!(h.state().shell.tab().unwrap().history.position(), steps + 1);
    h.get_by_label("Pass-through").click();
    h.run_steps(3);
    assert!(!isolated(&h));
    settle(&mut h);
    snap(&mut h, "22-group-properties");
}

#[test]
fn start_screen_samples_recent_and_shortcuts() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    let dir = out_dir().join("recent-test");
    std::fs::create_dir_all(&dir).unwrap();
    let real = dir.join("real.png");
    Image::from_fn(40, 30, |x, y| {
        image::Rgba([(x * 6) as u8, (y * 8) as u8, 100, 255])
    })
    .save(&real)
    .unwrap();
    let gone = dir.join("gone.png");
    let _ = std::fs::remove_file(&gone);
    h.state_mut().shell.recent.push(&gone);
    h.state_mut().shell.recent.push(&real);
    h.run_steps(2);
    snap(&mut h, "20-start");
    // A missing file is removed from the list with an error message.
    h.get_by_label_contains("gone.png").click();
    h.run_steps(2);
    assert_eq!(h.state().shell.recent.items().len(), 1);
    assert!(h.state().shell.message.as_ref().unwrap().error);
    assert!(h.state().shell.tabs.is_empty());
    h.get_by_label_contains("real.png").click();
    h.run_steps(2);
    assert_eq!(h.state().shell.tabs.len(), 1);
    h.state_mut().shell.close_tab(0);
    h.run_steps(2);
    // A sample: a new document and "Presets" open.
    h.get_by_role_and_label(egui::Role::Button, "Sunset")
        .click();
    h.run_steps(3);
    let t = h.state().shell.tab().unwrap();
    assert_eq!(t.title, "Sunset.png");
    assert_eq!((t.doc.width, t.doc.height), (1200, 800));
    assert!(h.state().shell.library_open);
    assert_eq!(
        h.state().shell.library_tab,
        gc_app::ui::library::LibTab::Presets
    );
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    // F1 — the shortcuts window; again — close.
    h.key_press(egui::Key::F1);
    h.run_steps(2);
    assert!(h.state().shell.show_shortcuts);
    settle(&mut h);
    snap(&mut h, "21-shortcuts");
    h.key_press(egui::Key::F1);
    h.run_steps(2);
    assert!(!h.state().shell.show_shortcuts);
}

#[test]
fn curves_editor_points_and_presets() {
    use egui::{Event, Modifiers, PointerButton};
    use egui_kittest::kittest::Queryable;
    use gc_app::ui::Panel;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    let mut d = egui_dock::DockState::new(vec![Panel::Canvas]);
    d.main_surface_mut()
        .split_right(egui_dock::NodeIndex::root(), 0.6, vec![Panel::Inspector]);
    h.state_mut().dock = d;
    let mut tab = sample_tab();
    let adj = tab
        .doc
        .layers
        .iter()
        .find(|l| matches!(l.kind, gc_core::LayerKind::Adjustment(_)))
        .unwrap()
        .id;
    tab.selected = Some(adj);
    h.state_mut().shell.add_tab(tab);
    settle(&mut h);
    h.get_by_label("Curves").click();
    h.run_steps(3);
    let master = |h: &Harness<'static, GlitchApp>| {
        let t = h.state().shell.tab().unwrap();
        match &t.doc.find(adj).unwrap().kind {
            gc_core::LayerKind::Adjustment(a) => a.curves.clone(),
            _ => unreachable!(),
        }
    };
    let steps = |h: &Harness<'static, GlitchApp>| h.state().shell.tab().unwrap().history.position();
    let r = h
        .get_by_role_and_label(egui::Role::Image, "Curves")
        .rect()
        .shrink(4.0);
    let at = |x: f32, y: f32| egui::pos2(r.left() + x * r.width(), r.bottom() - y * r.height());
    // The harness clock between frames runs faster than the 0.3 s double click — widen the window.
    h.ctx
        .options_mut(|o| o.input_options.max_double_click_delay = 10.0);
    let clicks = |h: &mut Harness<'static, GlitchApp>, p: egui::Pos2, n: usize| {
        h.event(Event::PointerMoved(p));
        for pressed in [true, false].repeat(n) {
            h.event(Event::PointerButton {
                pos: p,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
        h.run_steps(1);
    };
    // Click — a new point (one step).
    let click = |h: &mut Harness<'static, GlitchApp>, p: egui::Pos2| clicks(h, p, 1);
    let s0 = steps(&h);
    click(&mut h, at(0.5, 0.75));
    h.run_steps(3);
    let c = master(&h).master;
    assert_eq!(c.0.len(), 3, "{c:?}");
    assert!((c.0[1][0] - 0.5).abs() < 0.02 && (c.0[1][1] - 0.75).abs() < 0.02);
    assert_eq!(steps(&h), s0 + 1);
    // Dragging a point — one more step.
    drag(&mut h, at(0.5, 0.75), at(0.4, 0.9));
    h.run_steps(3);
    let c = master(&h).master;
    assert_eq!(c.0.len(), 3);
    assert!(
        (c.0[1][0] - 0.4).abs() < 0.02 && (c.0[1][1] - 0.9).abs() < 0.02,
        "{c:?}"
    );
    assert_eq!(steps(&h), s0 + 2);
    // A double click on a point — delete.
    clicks(&mut h, at(0.4, 0.9), 2);
    h.run_steps(3);
    assert!(master(&h).master.is_identity(), "{:?}", master(&h).master);
    assert_eq!(steps(&h), s0 + 3);
    // A preset.
    h.get_by_label("Presets").click();
    h.run_steps(2);
    h.get_by_label("Cross-process").click();
    h.run_steps(3);
    assert_eq!(
        master(&h),
        gc_core::Curves::preset(gc_core::CurvePreset::CrossProcess)
    );
    assert_eq!(steps(&h), s0 + 4);
    // Channel R: its curve is visible, a click adds a point in R.
    h.get_by_label("R").click();
    h.run_steps(2);
    let before = master(&h).r.0.len();
    click(&mut h, at(0.85, 0.6));
    h.run_steps(3);
    assert_eq!(master(&h).r.0.len(), before + 1);
    assert_eq!(master(&h).master, gc_core::Curve::default());
    settle(&mut h);
    snap(&mut h, "23-curves");
}

#[test]
fn lens_tool_and_falloff_handles() {
    use egui_kittest::kittest::Queryable;
    use gc_app::ui::Panel;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    let mut d = egui_dock::DockState::new(vec![Panel::Canvas]);
    d.main_surface_mut()
        .split_right(egui_dock::NodeIndex::root(), 0.66, vec![Panel::Inspector]);
    h.state_mut().dock = d;
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    let steps = |h: &Harness<'static, GlitchApp>| h.state().shell.tab().unwrap().history.position();
    let s0 = steps(&h);
    // Layer ⏵ Lens and light ⏵ Vignette — one step, the layer is selected, it has a blend.
    // "Layer" — both the menu and an Inspector section; the menu is the topmost.
    h.query_all_by_label("Layer")
        .min_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
        .unwrap()
        .click();
    h.run_steps(2);
    h.get_by_label("Lens and light").click();
    h.run_steps(2);
    h.get_by_label("Vignette").click();
    h.run_steps(3);
    assert_eq!(steps(&h), s0 + 1);
    let falloff = |h: &Harness<'static, GlitchApp>| {
        let t = h.state().shell.tab().unwrap();
        t.doc
            .find(t.selected.unwrap())
            .unwrap()
            .falloff
            .clone()
            .unwrap()
    };
    let f0 = falloff(&h);
    assert!(f0.invert && f0.enabled);
    settle(&mut h);
    // Screen coordinates of a document point.
    let screen = |h: &Harness<'static, GlitchApp>, p: [f32; 2]| {
        let canvas = h
            .ctx
            .data(|d| d.get_temp::<egui::Rect>(egui::Id::unique("canvas-rect")))
            .unwrap();
        let t = h.state().shell.tab().unwrap();
        let img = egui::vec2(t.doc.width as f32, t.doc.height as f32);
        let r = t.view.image_rect(canvas, img);
        egui::pos2(r.min.x + p[0] * t.view.zoom, r.min.y + p[1] * t.view.zoom)
    };
    let (w, hgt) = (960.0f32, 640.0f32);
    // Centre: we drag the handle — the centre moves, one "Falloff" step.
    let c = screen(&h, [w * 0.5, hgt * 0.5]);
    drag(&mut h, c, c + egui::vec2(-120.0, -60.0));
    h.run_steps(3);
    let f1 = falloff(&h);
    assert!(
        f1.center[0] < 0.45 && f1.center[1] < 0.45,
        "{:?}",
        f1.center
    );
    assert_eq!(steps(&h), s0 + 2);
    assert_eq!(
        h.state()
            .shell
            .tab()
            .unwrap()
            .history
            .labels()
            .last()
            .unwrap(),
        "Falloff"
    );
    // The size handle (angle 0 — right of the centre): closer — a smaller size, and the angle.
    let half_diag = (w * w + hgt * hgt).sqrt() / 2.0;
    let cx = [f1.center[0] * w, f1.center[1] * hgt];
    let rh = screen(&h, [cx[0] + f1.radius * half_diag * f1.aspect, cx[1]]);
    let cs = screen(&h, cx);
    drag(&mut h, rh, cs + (rh - cs) * 0.5 + egui::vec2(0.0, 40.0));
    h.run_steps(3);
    let f2 = falloff(&h);
    assert!(
        f2.radius < f1.radius * 0.8,
        "{} -> {}",
        f1.radius,
        f2.radius
    );
    assert!(f2.angle > 1.0 && f2.angle < 90.0, "{}", f2.angle);
    assert_eq!(f2.center, f1.center);
    assert_eq!(steps(&h), s0 + 3);
    // Undo restores the previous size.
    h.state_mut().shell.tab_mut().unwrap().undo();
    assert_eq!(falloff(&h).radius, f1.radius);
    h.state_mut().shell.tab_mut().unwrap().redo();
    settle(&mut h);
    snap(&mut h, "24-falloff-handles");
    // Colour gradient — a layer with colour by distance, the "Blend" section open.
    // "Layer" — both the menu and an Inspector section; the menu is the topmost.
    h.query_all_by_label("Layer")
        .min_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
        .unwrap()
        .click();
    h.run_steps(2);
    h.get_by_label("Lens and light").click();
    h.run_steps(2);
    h.get_by_label("Colour gradient").click();
    h.run_steps(3);
    assert!(falloff(&h).color.enabled && !falloff(&h).affects_strength);
    // Scroll Properties to the "Blend" section (it is expanded for a new layer).
    h.get_by_label("Colour by distance");
    h.event(egui::Event::PointerMoved(egui::pos2(1200.0, 500.0)));
    h.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -2000.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: egui::Modifiers::NONE,
    });
    settle(&mut h);
    snap(&mut h, "25-colour-gradient");
}

#[test]
fn ascii_layer_text_controls_and_export() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::Uk);
    let mut tab = sample_tab();
    let id = tab.add_effect("ascii");
    if let gc_core::LayerKind::Effect(e) = &mut tab.doc.find_mut(id).unwrap().kind {
        e.params.set("mode", "text");
        e.params.set("text", "ГЛІТЧ\nКРАФТ");
        e.params.set("color", "image");
        e.params.set("background", "dimmed");
    }
    tab.selected = Some(id);
    h.state_mut().shell.add_tab(tab);
    settle(&mut h);
    show_panel(&mut h, gc_app::ui::Panel::Inspector);
    h.run_steps(3);
    assert_eq!(h.state().shell.ascii_layer(), Some(id));
    // The phrase text field and the export button are in the layer properties.
    h.get_by_label("Експорт ASCII…");
    h.get_by_value("ГЛІТЧ\nКРАФТ");
    h.event(egui::Event::PointerMoved(egui::pos2(1200.0, 560.0)));
    h.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -150.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: egui::Modifiers::NONE,
    });
    h.run_steps(3);
    snap(&mut h, "26-ascii-layer");

    let dir = out_dir();
    let (txt, html) = (dir.join("test-ascii.txt"), dir.join("test-ascii.html"));
    assert!(h.state_mut().shell.write_ascii(id, &txt));
    assert!(h.state_mut().shell.write_ascii(id, &html));
    let t = std::fs::read_to_string(&txt).unwrap();
    // The phrase goes onto light cells in turn (with gaps).
    let letters: String = t.chars().filter(|c| !c.is_whitespace()).take(10).collect();
    assert_eq!(letters, "ГЛІТЧКРАФТ");
    let html_s = std::fs::read_to_string(&html).unwrap();
    assert!(html_s.starts_with("<!DOCTYPE html>") && html_s.contains("<span style=\"color:#"));
    std::fs::remove_file(&txt).ok();
    std::fs::remove_file(&html).ok();
    // A different layer selected — export is unavailable.
    h.state_mut().shell.with_tab(|t| t.selected = None);
    assert_eq!(h.state().shell.ascii_layer(), None);
}

#[test]
fn presets_gallery_filter_apply_strength() {
    use egui_kittest::kittest::Queryable;
    use gc_app::ui::Panel;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::Uk);
    let mut d = egui_dock::DockState::new(vec![Panel::Canvas]);
    d.main_surface_mut()
        .split_right(egui_dock::NodeIndex::root(), 0.55, vec![Panel::Library]);
    h.state_mut().dock = d;
    h.state_mut().shell.add_tab(sample_tab());
    h.state_mut().shell.library_tab = gc_app::ui::library::LibTab::Presets;
    settle(&mut h);
    // Categories with counters; "Print" leaves only its tiles.
    let count = |cat| {
        gc_app::presets::BUILTIN
            .iter()
            .filter(|p| p.cat == cat)
            .count()
    };
    use gc_app::presets::PresetCat;
    let print = format!("Друк ({})", count(PresetCat::Print));
    let video_tile = h.state().shell.tr("preset-crt-monitor");
    h.get_by_label(&format!("Відео ({})", count(PresetCat::Video)));
    h.get_by_label(&video_tile);
    h.get_by_label(&print).click();
    h.run_steps(2);
    assert_eq!(h.state().shell.presets_cat, Some(PresetCat::Print));
    assert!(h.query_by_label(&video_tile).is_none());
    settle(&mut h);
    snap(&mut h, "27-presets-print");
    // Search: nothing found.
    h.state_mut().shell.presets_filter = "zzzz".into();
    h.run_steps(2);
    h.get_by_label("Нічого не знайдено.");
    h.state_mut().shell.presets_filter.clear();
    h.state_mut().shell.presets_cat = None;

    // Apply "Noir" → "Strength" in the context bar; the slider — one history step.
    let noir = gc_app::presets::BUILTIN
        .iter()
        .find(|p| p.key == "noir")
        .unwrap();
    let addition = gc_app::state::Addition::Group {
        name: "Нуар".into(),
        layers: (noir.layers)(),
    };
    h.state_mut()
        .shell
        .set_try_on("preset/noir", "Нуар".into(), addition);
    h.state_mut().shell.apply_try_on();
    settle(&mut h);
    let steps = h.state().shell.tab().unwrap().history.position();
    let slider = h.get_by_role(egui::accesskit::Role::Slider).rect();
    drag(
        &mut h,
        slider.center(),
        egui::pos2(slider.left() + slider.width() * 0.2, slider.center().y),
    );
    settle(&mut h);
    let t = h.state().shell.tab().unwrap();
    let g = t.doc.find(t.selected.unwrap()).unwrap();
    assert!(g.opacity < 0.6, "{}", g.opacity);
    assert_eq!(t.history.position(), steps + 1);
    snap(&mut h, "28-preset-applied");
}

#[test]
fn context_bar_opacity_is_one_history_step() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    let tab = h.state().shell.tab().unwrap();
    let id = tab.selected.unwrap();
    let steps = tab.history.position();
    // The opacity slider in the context bar is the topmost on screen.
    let r = h
        .query_all_by_role(egui::accesskit::Role::Slider)
        .min_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
        .unwrap()
        .rect();
    assert!(r.top() < 70.0, "{r:?}");
    drag(
        &mut h,
        egui::pos2(r.right() - 4.0, r.center().y),
        egui::pos2(r.center().x, r.center().y),
    );
    settle(&mut h);
    let tab = h.state().shell.tab().unwrap();
    let l = tab.doc.find(id).unwrap();
    assert!(l.opacity < 0.9, "opacity {}", l.opacity);
    assert_eq!(
        tab.history.position(),
        steps + 1,
        "{:?}",
        tab.history.labels()
    );
    snap(&mut h, "29-context-bar");
}

#[test]
fn layers_add_menu_opens_library_and_adds_lens() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    h.get_by_label(&format!(
        "{} Add {}",
        gc_app::ui::icons::PLUS,
        gc_app::ui::icons::CARET_DOWN
    ))
    .click();
    h.run_steps(2);
    h.get_by_label("Effect…").click();
    h.run_steps(2);
    let s = &h.state().shell;
    assert!(s.library_open);
    assert_eq!(s.library_tab, gc_app::ui::library::LibTab::Effects);
    // The "Lenses" tab: a click on a tile — an adjustment layer with a blend, the drawer is closed.
    settle(&mut h);
    h.get_by_label_contains("Lenses").click();
    h.run_steps(2);
    let n = h.state().shell.tab().unwrap().doc.layers.len();
    h.get_by_label("Vignette").click();
    h.run_steps(3);
    let s = &h.state().shell;
    assert!(!s.library_open);
    let t = s.tab().unwrap();
    assert_eq!(t.doc.layers.len(), n + 1);
    assert!(t.doc.find(t.selected.unwrap()).unwrap().falloff.is_some());
    settle(&mut h);
    snap(&mut h, "30-lens-added");
}

#[test]
fn command_palette_search_and_run() {
    use egui::{Key, Modifiers};
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    // Ctrl+K, "noir", Enter — a preset try-on.
    h.key_press_modifiers(Modifiers::COMMAND, Key::K);
    h.run_steps(2);
    assert!(h.state().shell.command.is_some());
    h.event(egui::Event::Text("noir".into()));
    h.run_steps(2);
    snap(&mut h, "31-command-palette");
    h.key_press(Key::Enter);
    h.run_steps(2);
    let s = &h.state().shell;
    assert!(s.command.is_none());
    assert_eq!(
        s.try_on.as_ref().map(|t| t.key.as_str()),
        Some("preset/noir")
    );
    // Esc closes the palette and does nothing.
    h.key_press(Key::Escape);
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::K);
    h.run_steps(2);
    h.event(egui::Event::Text("dupl".into()));
    h.run_steps(2);
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert!(h.state().shell.command.is_none());
    // A menu action: "Duplicate" adds a layer.
    let n = h.state().shell.tab().unwrap().doc.layers.len();
    h.key_press_modifiers(Modifiers::COMMAND, Key::K);
    h.run_steps(2);
    h.event(egui::Event::Text("duplicate".into()));
    h.run_steps(2);
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert_eq!(h.state().shell.tab().unwrap().doc.layers.len(), n + 1);
}

/// A mapping table: everything that was in the old panels is reachable in the new skeleton.
#[test]
fn old_features_are_reachable() {
    use egui_kittest::kittest::Queryable;
    use gc_app::ui::Panel;
    use gc_app::ui::library::LibTab;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    // Properties and post-processing are Inspector sections.
    for label in ["Algorithm", "Palette", "Parameters", "Post-processing (1)"] {
        assert!(h.query_by_label(label).is_some(), "Inspector: {label}");
    }
    // Layers, History — in the dock; Timeline and Library — in the "Window" menu.
    let open = &h.state().shell.open_panels;
    assert!(open.contains(&Panel::Layers) && open.contains(&Panel::History));
    // Effects and presets are Library tabs; a try-on, and Esc cancels it.
    h.state_mut().shell.open_library(LibTab::Effects);
    settle(&mut h);
    // The tile must be visible: the click goes to the centre of its rectangle.
    scroll_to(&mut h, "Burkes", egui::pos2(640.0, 400.0), 570.0);
    h.get_by_label("Burkes").click();
    h.run_steps(2);
    assert_eq!(
        h.state().shell.try_on.as_ref().map(|t| t.key.as_str()),
        Some("fx/burkes")
    );
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    assert!(h.state().shell.try_on.is_none() && !h.state().shell.library_open);
    h.state_mut().shell.open_library(LibTab::Presets);
    settle(&mut h);
    let noir = h.state().shell.tr("preset-noir");
    h.get_by_label(&noir);
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    h.get_by_label("Window").click();
    h.run_steps(2);
    for label in ["Timeline", "Library", "Palettes…", "Workspace"] {
        assert!(
            h.query_all_by_label_contains(label).next().is_some(),
            "Window menu: {label}"
        );
    }
}

#[test]
fn double_click_label_resets_slider() {
    use egui::{Event, Modifiers, PointerButton};
    use egui_kittest::kittest::Queryable;
    let mut h = harness_dt(None, 1.0 / 60.0);
    h.state_mut().shell.set_lang(Lang::En);
    let mut t = sample_tab();
    let id = t.selected.unwrap();
    t.doc.find_mut(id).unwrap().opacity = 0.4;
    h.state_mut().shell.add_tab(t);
    settle(&mut h);
    let steps = h.state().shell.tab().unwrap().history.position();
    // The Inspector's "Opacity" is below the label in the context bar.
    let at = h
        .query_all_by_label("Opacity")
        .max_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
        .unwrap()
        .rect()
        .center();
    h.event(Event::PointerMoved(at));
    for _ in 0..2 {
        for pressed in [true, false] {
            h.event(Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
        h.run_steps(1);
    }
    h.run_steps(3);
    settle(&mut h);
    let tab = h.state().shell.tab().unwrap();
    assert_eq!(tab.doc.find(id).unwrap().opacity, 1.0);
    assert_eq!(tab.history.position(), steps + 1);
}

#[test]
fn text_layer_inspector_and_warp() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    h.get_by_label(&format!(
        "{} Add {}",
        gc_app::ui::icons::PLUS,
        gc_app::ui::icons::CARET_DOWN
    ))
    .click();
    h.run_steps(2);
    h.get_by_label("Text T").click();
    h.run_steps(3);
    let text = |h: &Harness<'static, GlitchApp>| {
        let t = h.state().shell.tab().unwrap();
        match &t.doc.find(t.selected.unwrap()).unwrap().kind {
            gc_core::LayerKind::Text(tx) => (**tx).clone(),
            k => panic!("not text: {k:?}"),
        }
    };
    assert_eq!(text(&h).text, "Text");
    settle(&mut h);
    snap(&mut h, "32-text-layer");
    // "Warp ⏵ Circle": the radius is fitted to the text width.
    scroll_to(&mut h, "Warp", egui::pos2(1240.0, 400.0), 530.0);
    h.get_by_label("Warp").click();
    h.run_steps(2);
    scroll_to(&mut h, "Type", egui::pos2(1240.0, 400.0), 530.0);
    // The type combo is the lowest list in the Inspector.
    h.query_all_by_role(egui::accesskit::Role::ComboBox)
        .filter(|n| n.rect().left() > 1100.0)
        .max_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
        .expect("warp combo")
        .click();
    h.run_steps(2);
    h.get_by_label("Circle").click();
    h.run_steps(3);
    match text(&h).warp {
        gc_core::Warp::Circle { radius, .. } => assert!(radius >= text(&h).size, "{radius}"),
        w => panic!("{w:?}"),
    }
    settle(&mut h);
    snap(&mut h, "33-text-circle");
}

fn canvas_screen(h: &Harness<'static, GlitchApp>, p: [f32; 2]) -> egui::Pos2 {
    let canvas = h
        .ctx
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::unique("canvas-rect")))
        .unwrap();
    let t = h.state().shell.tab().unwrap();
    let img = egui::vec2(t.doc.width as f32, t.doc.height as f32);
    let r = t.view.image_rect(canvas, img);
    egui::pos2(r.min.x + p[0] * t.view.zoom, r.min.y + p[1] * t.view.zoom)
}

fn click_at(h: &mut Harness<'static, GlitchApp>, p: egui::Pos2) {
    use egui::{Event, Modifiers, PointerButton};
    h.event(Event::PointerMoved(p));
    h.run_steps(1);
    for pressed in [true, false] {
        h.event(Event::PointerButton {
            pos: p,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        h.run_steps(1);
    }
    h.run_steps(2);
}

#[test]
fn text_tool_types_and_transforms() {
    use egui::Key;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    h.key_press(Key::T);
    h.run_steps(2);
    assert_eq!(h.state().shell.tool, gc_app::Tool::Text);
    let text = |h: &Harness<'static, GlitchApp>| {
        let t = h.state().shell.tab().unwrap();
        match &t.doc.find(t.selected?)?.kind {
            gc_core::LayerKind::Text(tx) => Some((**tx).clone()),
            _ => None,
        }
    };
    let steps = |h: &Harness<'static, GlitchApp>| h.state().shell.tab().unwrap().history.position();
    let n0 = h.state().shell.tab().unwrap().doc.layers.len();
    // A click on empty space — new text at the point and an input field with the text selected.
    let p = canvas_screen(&h, [200.0, 150.0]);
    click_at(&mut h, p);
    assert!(h.state().shell.text_session.is_some());
    let tx = text(&h).expect("text layer");
    assert_eq!((tx.x, tx.y), (200.0, 150.0));
    let s1 = steps(&h);
    h.event(egui::Event::Text("Glitch".into()));
    h.run_steps(2);
    h.key_press(Key::Enter);
    h.event(egui::Event::Text("Craft".into()));
    h.run_steps(2);
    assert_eq!(text(&h).unwrap().text, "Glitch\nCraft");
    settle(&mut h);
    snap(&mut h, "34-text-tool");
    // Esc — the session ends with one history step.
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert!(h.state().shell.text_session.is_none());
    assert_eq!(steps(&h), s1 + 1);
    assert_eq!(
        h.state()
            .shell
            .tab()
            .unwrap()
            .history
            .labels()
            .last()
            .unwrap(),
        "Edit text"
    );
    assert_eq!(h.state().shell.tab().unwrap().doc.layers.len(), n0 + 1);
    // A corner handle — a larger font size (one step).
    let tx = text(&h).unwrap();
    let c = gc_algos::typeset::corners(&tx);
    let from = canvas_screen(&h, c[2]);
    let to = canvas_screen(&h, [c[2][0] + (c[2][0] - tx.x), c[2][1] + (c[2][1] - tx.y)]);
    let s2 = steps(&h);
    drag(&mut h, from, to);
    let big = text(&h).unwrap();
    assert!(big.size > tx.size * 1.6, "{} -> {}", tx.size, big.size);
    assert_eq!(steps(&h), s2 + 1);
    // The rotation handle: drag to the right of the centre — rotation ≈ 90°.
    let c = gc_algos::typeset::corners(&big);
    let top = [(c[0][0] + c[1][0]) / 2.0, (c[0][1] + c[1][1]) / 2.0];
    let rot = canvas_screen(&h, top) + egui::vec2(0.0, -22.0);
    let right = canvas_screen(&h, [big.x + 300.0, big.y]);
    drag(&mut h, rot, right);
    let r = text(&h).unwrap().rotation;
    assert!((r - 90.0).abs() < 8.0, "rotation {r}");
    settle(&mut h);
    snap(&mut h, "35-text-handles");
    // A click on text opens it for editing.
    let at = canvas_screen(&h, [big.x, big.y]);
    h.state_mut().shell.with_tab(|t| t.selected = None);
    click_at(&mut h, at);
    assert!(h.state().shell.text_session.is_some());
    assert!(text(&h).is_some());
}

#[test]
fn clipping_mask_from_context_bar_keys_and_alt_click() {
    use egui::{Key, Modifiers};
    use egui_kittest::kittest::Queryable;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    // Text, with an "Invert" adjustment above it.
    h.state_mut().shell.add_text_layer(None);
    h.state_mut().shell.with_tab(|t| {
        let id = t.add_adjustment("Clip me");
        if let gc_core::LayerKind::Adjustment(a) = &mut t.doc.find_mut(id).unwrap().kind {
            a.invert = true;
        }
    });
    h.run_steps(2);
    let clip = |h: &Harness<'static, GlitchApp>| {
        let t = h.state().shell.tab().unwrap();
        t.doc.find(t.selected.unwrap()).unwrap().clip
    };
    let last = |h: &Harness<'static, GlitchApp>| {
        h.state()
            .shell
            .tab()
            .unwrap()
            .history
            .labels()
            .last()
            .unwrap()
            .clone()
    };
    h.get_by_label(&format!("{} Clip", gc_app::ui::icons::CLIP))
        .click();
    h.run_steps(2);
    assert!(clip(&h));
    assert_eq!(last(&h), "Clipping mask");
    settle(&mut h);
    snap(&mut h, "36-clipping-mask");
    // Ctrl+Alt+G — unclipped again.
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::ALT, Key::G);
    h.run_steps(2);
    assert!(!clip(&h));
    // Alt+click on the bottom edge of the "Clip me" row.
    let row = h.get_by_label("Clip me").rect();
    let p = egui::pos2(row.center().x, row.bottom() - 2.0);
    h.event(egui::Event::ModifiersChanged(Modifiers::ALT));
    h.event(egui::Event::PointerMoved(p));
    h.run_steps(1);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::ALT,
        });
        h.run_steps(1);
    }
    h.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    h.run_steps(2);
    assert!(clip(&h));
}

#[test]
fn layer_style_window_ok_and_cancel() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    h.state_mut().shell.add_text_layer(None);
    settle(&mut h);
    let steps = |h: &Harness<'static, GlitchApp>| h.state().shell.tab().unwrap().history.position();
    let style = |h: &Harness<'static, GlitchApp>| {
        let t = h.state().shell.tab().unwrap();
        t.doc.find(t.selected.unwrap()).unwrap().style.clone()
    };
    let open = |h: &mut Harness<'static, GlitchApp>| {
        h.query_all_by_label("Layer")
            .min_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
            .unwrap()
            .click();
        h.run_steps(2);
        h.get_by_label_contains("Layer style…").click();
        h.run_steps(3);
        assert!(h.state().shell.style_dialog.is_some());
    };
    let s0 = steps(&h);
    open(&mut h);
    // A click on the name — the component is on, visible right away.
    h.get_by_label("Drop shadow").click();
    h.run_steps(3);
    assert!(style(&h).is_some_and(|s| s.shadow.enabled));
    settle(&mut h);
    snap(&mut h, "37-layer-style");
    h.get_by_label("Cancel").click();
    h.run_steps(3);
    assert!(h.state().shell.style_dialog.is_none());
    assert!(style(&h).is_none());
    assert_eq!(steps(&h), s0);
    // Stroke + OK — one history step, "fx" in the layer row.
    open(&mut h);
    h.get_by_label("Stroke").click();
    h.run_steps(3);
    h.get_by_label("OK").click();
    h.run_steps(3);
    assert!(style(&h).is_some_and(|s| s.stroke.enabled && !s.shadow.enabled));
    assert_eq!(steps(&h), s0 + 1);
    assert_eq!(
        h.state()
            .shell
            .tab()
            .unwrap()
            .history
            .labels()
            .last()
            .unwrap(),
        "Layer style"
    );
    settle(&mut h);
    snap(&mut h, "38-layer-style-applied");
}

#[test]
fn library_styles_try_on_and_apply() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    h.state_mut().shell.add_text_layer(None);
    h.state_mut()
        .shell
        .open_library(gc_app::ui::library::LibTab::Styles);
    settle(&mut h);
    let s0 = h.state().shell.tab().unwrap().history.position();
    h.get_by_label("Gold").click();
    h.run_steps(3);
    assert_eq!(
        h.state().shell.try_on.as_ref().map(|t| t.key.as_str()),
        Some("style/gold")
    );
    settle(&mut h);
    snap(&mut h, "39-library-styles");
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    let t = h.state().shell.tab().unwrap();
    let st = t
        .doc
        .find(t.selected.unwrap())
        .unwrap()
        .style
        .clone()
        .unwrap();
    assert!(st.bevel.enabled && st.gradient_overlay.enabled);
    assert_eq!(t.history.position(), s0 + 1);
    assert!(!h.state().shell.library_open);
}

#[test]
fn ai_dialog_toggle_and_live_call() {
    use egui_kittest::kittest::Queryable;
    let dir = std::env::temp_dir().join(format!("gc-ui-ai-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    h.state_mut().shell.ai.dir = Some(dir.clone());
    settle(&mut h);
    h.get_by_label("Help").click();
    h.run_steps(2);
    h.get_by_label("Connect AI…").click();
    h.run_steps(3);
    assert!(h.state().shell.ai.dialog);
    // Off (tests) → turn on: the bridge listens, the bridge file is in the settings folder.
    h.get_by_label("Allow AI to control the app").click();
    h.run_steps(3);
    assert!(h.state().shell.ai.bridge.is_some());
    assert!(dir.join("ai-bridge.json").is_file());

    // A fake MCP server: the call runs in the app frame as one "AI: …" step.
    let client = std::thread::spawn({
        let dir = dir.clone();
        move || {
            let mut c = gc_app::ai::bridge::Client::connect(&dir).unwrap();
            let r = c
                .call(
                    "add_effect",
                    &serde_json::json!({ "effect": "floyd-steinberg" }),
                )
                .unwrap();
            (c, r)
        }
    });
    let t0 = std::time::Instant::now();
    while !client.is_finished() && t0.elapsed() < Duration::from_secs(30) {
        h.run_steps(1);
        std::thread::sleep(Duration::from_millis(5));
    }
    let (conn, r) = client.join().unwrap();
    assert!(r.unwrap().text.contains("\"layer\""));
    let labels = h.state().shell.tab().unwrap().history.labels();
    assert_eq!(labels.last().map(String::as_str), Some("AI: Add layer"));
    settle(&mut h);
    assert!(h.state().shell.ai.clients() > 0);
    h.get_by_label(&format!("{} AI", gc_app::ui::icons::EFFECT));
    show_panel(&mut h, gc_app::ui::Panel::History);
    h.run_steps(3);
    snap(&mut h, "40-ai-connect");
    drop(conn);

    h.get_by_label("Allow AI to control the app").click();
    h.run_steps(3);
    assert!(h.state().shell.ai.bridge.is_none());
    assert!(!dir.join("ai-bridge.json").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Ctrl+C / Ctrl+X / Ctrl+V come from egui-winit as Copy / Cut / Paste events, not Key;
/// the other shortcuts work even after a click on a layer row (the focus is on a button).
#[test]
fn clipboard_events_and_hotkeys_after_ui_click() {
    use egui::{Event, Key, Modifiers};
    use egui_kittest::kittest::Queryable;
    use gc_app::Tool;
    use gc_app::ui::Panel;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    let mut t = sample_tab();
    for (l, n) in t
        .doc
        .layers
        .iter_mut()
        .zip(["Layer A", "Layer B", "Layer C"])
    {
        l.name = n.into();
    }
    h.state_mut().shell.add_tab(t);
    gc_app::ui::close_panel(&mut h.state_mut().dock, Panel::Inspector);
    settle(&mut h);
    show_panel(&mut h, Panel::Layers);
    h.run_steps(2);
    let names = |h: &Harness<'static, GlitchApp>| {
        let t = h.state().shell.tab().unwrap();
        t.doc
            .layers
            .iter()
            .map(|l| l.name.clone())
            .collect::<Vec<_>>()
    };
    let step = |h: &mut Harness<'static, GlitchApp>, e: Event| {
        h.event(e);
        h.run_steps(2);
    };
    h.get_by_label("Layer A").click();
    h.run_steps(2);

    step(&mut h, Event::Copy);
    let mark = h
        .state()
        .shell
        .layer_clip
        .as_ref()
        .expect("copied")
        .0
        .clone();
    step(&mut h, Event::Paste(mark.clone()));
    assert_eq!(names(&h), ["Layer A", "Layer A", "Layer B", "Layer C"]);
    let t = h.state().shell.tab().unwrap();
    assert_ne!(t.doc.layers[0].id, t.doc.layers[1].id);
    assert_eq!(t.selected, Some(t.doc.layers[1].id));
    assert_eq!(t.history.labels().last().map(String::as_str), Some("Paste"));

    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(2);
    assert_eq!(names(&h).len(), 3);

    // Cut B and paste above C.
    h.get_by_label("Layer B").click();
    h.run_steps(2);
    step(&mut h, Event::Cut);
    assert_eq!(names(&h), ["Layer A", "Layer C"]);
    h.get_by_label("Layer C").click();
    h.run_steps(2);
    let mark = h.state().shell.layer_clip.as_ref().unwrap().0.clone();
    step(&mut h, Event::Paste(mark));
    assert_eq!(names(&h), ["Layer A", "Layer C", "Layer B"]);

    // Space / Enter do not "press" the layer row that kept the focus.
    let before = (
        names(&h),
        h.state().shell.tab().unwrap().history.labels().len(),
    );
    h.key_press(Key::Space);
    h.key_press(Key::Enter);
    h.run_steps(2);
    let after = (
        names(&h),
        h.state().shell.tab().unwrap().history.labels().len(),
    );
    assert_eq!(before, after);

    // Tools.
    for (k, tool) in [
        (Key::B, Tool::Paint),
        (Key::N, Tool::Pencil),
        (Key::E, Tool::Eraser),
        (Key::L, Tool::Lasso),
        (Key::H, Tool::Hand),
        (Key::Z, Tool::Zoom),
        (Key::M, Tool::RectSelect),
        (Key::T, Tool::Text),
        (Key::P, Tool::Pen),
        (Key::V, Tool::Move),
    ] {
        h.key_press(k);
        h.run_steps(1);
        assert_eq!(h.state().shell.tool, tool, "{k:?}");
    }

    // Ctrl+J, Delete, Ctrl+Y.
    h.key_press_modifiers(Modifiers::COMMAND, Key::J);
    h.run_steps(2);
    assert_eq!(names(&h).len(), 4);
    h.key_press(Key::Delete);
    h.run_steps(2);
    assert_eq!(names(&h).len(), 3);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Y);
    h.run_steps(2);
    assert_eq!(names(&h).len(), 3);

    // Canvas zoom, not the UI.
    let zoom = |h: &Harness<'static, GlitchApp>| h.state().shell.tab().unwrap().view.zoom;
    let z0 = zoom(&h);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Minus);
    h.run_steps(2);
    assert!(zoom(&h) < z0);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Plus);
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Num0);
    h.run_steps(2);
    assert_eq!(h.ctx.zoom_factor(), 1.0);
}

#[test]
fn photo_animation_timeline_keys_motion_and_export_window() {
    use egui_kittest::kittest::Queryable;
    use gc_app::ui::Panel;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    assert!(!h.state().shell.tab().unwrap().is_animated());

    // The first moving effect: the timeline opens, the loop plays by itself.
    let mut fx = 0;
    h.state_mut().shell.with_tab(|t| {
        fx = t.add_effect("floating-dust");
    });
    assert!(run_until(&mut h, 10, |a| a
        .shell
        .tab()
        .unwrap()
        .anim
        .playing()));
    h.run_steps(2);
    h.get_by_label("Export animation…");
    let mut seen = std::collections::BTreeSet::new();
    // Under load (parallel tests) frames run slower — wait up to 15 s.
    run_until(&mut h, 15, |a| {
        seen.insert(a.shell.tab().unwrap().anim.frame);
        seen.len() >= 3
    });
    assert!(seen.len() >= 3, "{seen:?}");

    // Space — pause; → / Shift+→ — frames.
    h.key_press(egui::Key::Space);
    h.run_steps(1);
    let t = h.state().shell.tab().unwrap();
    assert!(!t.anim.playing());
    let f0 = t.anim.frame;
    let n = t.doc.anim.frames();
    h.key_press(egui::Key::ArrowRight);
    h.run_steps(1);
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::ArrowRight);
    h.run_steps(1);
    assert_eq!(h.state().shell.tab().unwrap().anim.frame, (f0 + 11) % n);

    // The "Motion" section in the inspector: parameter oscillation.
    h.state_mut().shell.with_tab(|t| t.selected = Some(fx));
    show_panel(&mut h, Panel::Inspector);
    h.run_steps(2);
    scroll_to(
        &mut h,
        "+ Oscillate a setting",
        egui::pos2(1240.0, 400.0),
        530.0,
    );
    h.get_by_label("+ Oscillate a setting").click();
    h.run_steps(2);
    let lfos = |h: &Harness<'static, GlitchApp>| match &h
        .state()
        .shell
        .tab()
        .unwrap()
        .doc
        .find(fx)
        .unwrap()
        .kind
    {
        gc_core::LayerKind::Effect(e) => e.motion.lfos.len(),
        _ => 0,
    };
    assert_eq!(lfos(&h), 1);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(2);
    assert_eq!(lfos(&h), 0);
    settle(&mut h);
    snap(&mut h, "30-photo-animation");

    show_panel(&mut h, Panel::Timeline);
    h.run_steps(2);
    // Preview settings: ping-pong also goes to the export; a part of the loop.
    h.get_by_label_contains("Ping-pong").click();
    h.run_steps(2);
    assert!(h.state().shell.export.pingpong);
    assert!(h.state().shell.tab().unwrap().anim.pingpong);
    h.state_mut().shell.with_tab(|t| t.seek_anim(3));
    h.run_steps(1);
    h.get_by_label("From here").click();
    h.run_steps(2);
    let t = h.state().shell.tab().unwrap();
    assert_eq!(t.anim.bounds(&t.doc.anim), (3, t.doc.anim.frames() - 1));
    settle(&mut h);
    snap(&mut h, "32-animation-timeline");
    h.get_by_label("Export animation…").click();
    h.run_steps(3);
    h.get_by_label("Export animation");
    snap(&mut h, "31-animation-export");
}

#[test]
fn memory_window_sets_frame_cache_limit() {
    let mut h = harness();
    h.state_mut().shell.show_memory = true;
    h.run_steps(3);
    let auto = h.state().shell.tr("mem-auto");
    let before = h.state().shell.frame_cache.limit();
    // The second "Auto" checkbox — the frame cache: turn auto off → a fixed 512 MB.
    use egui_kittest::kittest::Queryable;
    let boxes = h.get_all_by_label(&auto).collect::<Vec<_>>();
    assert_eq!(boxes.len(), 2);
    boxes[1].click();
    h.run_steps(2);
    let s = &h.state().shell;
    assert_eq!(s.memory.frame_mb, 512);
    assert_eq!(s.frame_cache.limit(), 512 << 20);
    assert!(before > 0);
    assert!(s.memory_file.is_none(), "tests never write settings");
    assert!(s.frame_cache.disk().is_none(), "nor the user's frame cache");
    snap(&mut h, "32-memory");
}

#[test]
fn big_video_plays_from_half_size_proxy() {
    let Some(t) = gc_video::Tools::locate() else {
        eprintln!("ffmpeg not found — skipping");
        return;
    };
    let path = out_dir().join("test-video-big.mp4");
    let st = gc_video::ffmpeg::quiet(&t.ffmpeg)
        .args(["-y", "-v", "error", "-f", "lavfi"])
        .args(["-i", "testsrc2=size=2560x1440:rate=10:duration=2"])
        .args(["-pix_fmt", "yuv420p"])
        .arg(&path)
        .status()
        .unwrap();
    assert!(st.success());
    let mut h = harness();
    h.state_mut().shell.open(path);
    h.run_steps(2);
    let proxy = video(h.state())
        .proxy
        .expect("2560×1440 plays from a proxy");
    assert!(proxy.0 < 2560 && proxy.0 as u64 * proxy.1 as u64 <= 2_000_000);
    h.state_mut()
        .shell
        .with_tab(|t| t.video.as_mut().unwrap().play());
    assert!(run_until(&mut h, 30, |a| {
        a.shell
            .tab()
            .unwrap()
            .proxy
            .as_ref()
            .is_some_and(|p| p.dimensions() == proxy)
    }));
    // The render runs from the proxy: the result is at proxy size, the document is full.
    let tab = h.state().shell.tab().unwrap();
    assert_eq!((tab.doc.width, tab.doc.height), (2560, 1440));
    h.state_mut()
        .shell
        .with_tab(|t| t.video.as_mut().unwrap().pause());
    // After a pause — the current frame at full resolution.
    assert!(run_until(&mut h, 30, |a| {
        let t = a.shell.tab().unwrap();
        t.proxy.is_none() && t.doc.source.dimensions() == (2560, 1440) && !video(a).playing()
    }));
    let frame = video(h.state()).frame;
    let info = video(h.state()).info.clone();
    let want =
        gc_video::reader::read_frame(&t, &out_dir().join("test-video-big.mp4"), &info, frame)
            .unwrap();
    assert!(h.state().shell.tab().unwrap().doc.source == want.into());
}

/// Dragging with modifiers held (Shift / Alt).
fn drag_mod(
    h: &mut Harness<'static, GlitchApp>,
    m: egui::Modifiers,
    from: egui::Pos2,
    to: egui::Pos2,
) {
    h.event(egui::Event::ModifiersChanged(m));
    h.run_steps(1);
    drag(h, from, to);
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    h.run_steps(1);
}

#[test]
fn selection_add_subtract_wand_and_clipped_brush() {
    use gc_app::selection::Shape;
    let mut h = harness();
    // The left half is red, the right one blue.
    let img = Image::from_fn(600, 400, |x, _| {
        if x < 300 {
            image::Rgba([220, 30, 30, 255])
        } else {
            image::Rgba([30, 30, 220, 255])
        }
    });
    h.state_mut()
        .shell
        .add_tab(DocTab::new(Document::new(img), "halves.png"));
    settle(&mut h);
    let rect = h
        .ctx
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::unique("canvas-rect")))
        .expect("canvas");
    let z = h.state().shell.tab().unwrap().view.zoom;
    let ir = h
        .state()
        .shell
        .tab()
        .unwrap()
        .view
        .image_rect(rect, egui::vec2(600.0, 400.0));
    let at = |x: f32, y: f32| ir.min + egui::vec2(x * z, y * z);
    let (p1, p2, p3, p4) = (
        at(20.0, 20.0),
        at(120.0, 120.0),
        at(400.0, 20.0),
        at(500.0, 120.0),
    );
    let mask = |h: &Harness<'static, GlitchApp>| {
        let t = h.state().shell.tab().unwrap();
        t.selection.as_ref().map(|s| s.mask(600, 400))
    };
    h.state_mut().shell.tool = gc_app::Tool::RectSelect;
    drag(&mut h, p1, p2);
    drag_mod(&mut h, egui::Modifiers::SHIFT, p3, p4);
    let m = mask(&h).expect("two rects");
    assert_eq!(
        (m.get(60, 60), m.get(450, 60), m.get(250, 60)),
        (255, 255, 0)
    );
    // Alt — subtract a piece of the first rectangle.
    drag_mod(
        &mut h,
        egui::Modifiers::ALT,
        at(10.0, 10.0),
        at(70.0, 130.0),
    );
    let m = mask(&h).unwrap();
    assert_eq!(
        (m.get(40, 60), m.get(100, 60), m.get(450, 60)),
        (0, 255, 255)
    );
    snap(&mut h, "33-selection-add-subtract");

    // Magic wand: a click on red selects the whole left half.
    h.state_mut().shell.tool = gc_app::Tool::MagicWand;
    click(&mut h, at(150.0, 300.0));
    let t = h.state().shell.tab().unwrap();
    assert!(matches!(
        t.selection.as_ref().unwrap().shape,
        Shape::Pixels(_)
    ));
    let m = mask(&h).unwrap();
    assert_eq!((m.get(0, 0), m.get(299, 399), m.get(300, 0)), (255, 255, 0));

    // By the result: a green square on a layer above the photo is selected separately from the red.
    h.state_mut().shell.with_tab(|t| {
        let id = t.doc.alloc_id();
        let sq = Image::from_pixel(100, 100, image::Rgba([30, 200, 30, 255]));
        t.doc.layers.push(gc_core::Layer::new(
            id,
            "square",
            gc_core::LayerKind::Image(gc_core::ImageLayer {
                image: gc_core::Shared::new(sq),
                x: 50,
                y: 50,
                frame: None,
                round: 0.0,
            }),
        ));
        t.changed();
    });
    settle(&mut h);
    click(&mut h, at(100.0, 100.0));
    let m = mask(&h).unwrap();
    assert_eq!(
        (
            m.get(60, 60),
            m.get(149, 149),
            m.get(200, 300),
            m.get(10, 10)
        ),
        (255, 255, 0, 0)
    );
    // Off — by the original photo: the square does not get in the way, the whole left half is selected.
    h.state_mut().shell.wand_result = false;
    click(&mut h, at(100.0, 100.0));
    let m = mask(&h).unwrap();
    assert_eq!(
        (m.get(60, 60), m.get(200, 300), m.get(300, 0)),
        (255, 255, 0)
    );

    // A mask brush with a selection: a stroke across the border paints only the left half.
    h.state_mut().shell.with_tab(|t| {
        t.add_effect("atkinson");
    });
    h.state_mut().shell.tool = gc_app::Tool::Brush;
    h.state_mut().shell.brush.radius = 30.0;
    h.state_mut().shell.brush.hardness = 1.0;
    drag(&mut h, at(200.0, 200.0), at(400.0, 200.0));
    let t = h.state().shell.tab().unwrap();
    let id = t.selected.unwrap();
    let m = t.doc.find(id).unwrap().mask.as_ref().expect("mask painted");
    assert_eq!((m.get(250, 200), m.get(350, 200)), (255, 0));
    snap(&mut h, "34-wand-brush");
}

#[test]
fn pen_path_layer_edit_move_and_ornament_guide() {
    use gc_core::LayerKind;
    let mut h = harness();
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    let rect = h
        .ctx
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::unique("canvas-rect")))
        .expect("canvas");
    let c = rect.center();
    h.state_mut().shell.tool = gc_app::Tool::Pen;
    // A triangle with a smooth vertex, closed by a click on the first node.
    click(&mut h, c + egui::vec2(-120.0, 90.0));
    click(&mut h, c + egui::vec2(120.0, 90.0));
    drag(
        &mut h,
        c + egui::vec2(0.0, -110.0),
        c + egui::vec2(-60.0, -110.0),
    );
    click(&mut h, c + egui::vec2(-120.0, 90.0));
    assert!(h.state().shell.tab().unwrap().selection.is_some());
    // A handle of a closed path can be dragged.
    let handle = c + egui::vec2(-60.0, -110.0);
    drag(&mut h, handle, handle + egui::vec2(-30.0, 0.0));
    let (_, nodes) = gc_app::ui::pen::target(&h.state().shell).unwrap();
    let z = h.state().shell.tab().unwrap().view.zoom;
    assert!(
        (nodes[2].h_out[0] * z - (-90.0)).abs() < 4.0,
        "{:?}",
        nodes[2]
    );
    assert!(
        (nodes[2].h_in[0] + nodes[2].h_out[0]).abs() < 0.01,
        "mirrored"
    );

    // A path layer: appears, renders, the selection is removed.
    assert!(gc_app::ui::pen::to_layer(&mut h.state_mut().shell));
    let t = h.state().shell.tab().unwrap();
    let id = t.selected.unwrap();
    assert!(t.selection.is_none());
    let LayerKind::Path(p) = &t.doc.find(id).unwrap().kind else {
        panic!("path layer")
    };
    assert!(p.closed && p.stroke.is_some());
    let before = p.nodes.clone();
    settle(&mut h);
    snap(&mut h, "41-path-layer");

    // A layer node is dragged with the pen; Ctrl — the whole path. Each is one history step.
    let steps = h.state().shell.tab().unwrap().history.position();
    let n0 = c + egui::vec2(120.0, 90.0);
    drag(&mut h, n0, n0 + egui::vec2(20.0, 0.0));
    drag_mod(
        &mut h,
        egui::Modifiers::COMMAND,
        c + egui::vec2(0.0, 40.0),
        c + egui::vec2(10.0, 50.0),
    );
    let t = h.state().shell.tab().unwrap();
    assert_eq!(t.history.position(), steps + 2);
    let LayerKind::Path(p) = &t.doc.find(id).unwrap().kind else {
        panic!()
    };
    let d = |a: [f32; 2], b: [f32; 2]| [(a[0] - b[0]) * z, (a[1] - b[1]) * z];
    let moved0 = d(p.nodes[0].p, before[0].p);
    let moved1 = d(p.nodes[1].p, before[1].p);
    assert!(
        (moved0[0] - 10.0).abs() < 2.0 && (moved0[1] - 10.0).abs() < 2.0,
        "{moved0:?}"
    );
    assert!((moved1[0] - 30.0).abs() < 2.0, "{moved1:?}");

    // An ornament along a path: a new layer with the "Path" guide.
    assert!(gc_app::ui::pen::to_ornament_guide(&mut h.state_mut().shell));
    let t = h.state().shell.tab().unwrap();
    let LayerKind::Effect(e) = &t.doc.find(t.selected.unwrap()).unwrap().kind else {
        panic!("ornament layer")
    };
    assert_eq!(e.algo_id, "ornaments");
    assert_eq!(e.params.text("guide"), "path");
    assert!(e.params.text("guidePath").starts_with("c;"));
    settle(&mut h);
    snap(&mut h, "42-path-ornament");
}

#[test]
fn first_run_tour_walks_five_steps_and_tips_rotate() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness();
    // Tests have no "tour completed" file — we start the tour ourselves.
    assert!(h.state().shell.tour.is_none());
    assert!(h.state().shell.tour_file.is_none());
    gc_app::ui::tour::start(&mut h.state_mut().shell);
    h.run_steps(3);
    assert!(h.state().shell.tour_rects[0].is_some(), "canvas is marked");
    snap(&mut h, "43-tour-start");
    h.state_mut().shell.add_tab(sample_tab());
    h.run_steps(3);
    let next = h.state().shell.tr("tour-next");
    for step in 1..5 {
        h.get_by_label(&next).click();
        h.run_steps(3);
        assert_eq!(h.state().shell.tour, Some(step));
        assert!(
            h.state().shell.tour_rects[step].is_some(),
            "step {step} highlights its target"
        );
        if step == 2 {
            snap(&mut h, "44-tour-inspector");
        }
    }
    let back = h.state().shell.tr("tour-back");
    h.get_by_label(&back).click();
    h.run_steps(2);
    assert_eq!(h.state().shell.tour, Some(3));
    let skip = h.state().shell.tr("tour-skip");
    h.get_by_label(&skip).click();
    h.run_steps(2);
    assert!(h.state().shell.tour.is_none());
    // A tip in the status bar: click — the next one.
    let tip = |h: &Harness<'static, GlitchApp>| {
        let s = &h.state().shell;
        (1..=gc_app::ui::TIPS)
            .map(|k| format!("{} {}", gc_app::ui::icons::TIP, s.tr(&format!("tip-{k}"))))
            .find(|t| h.query_by_label(t).is_some())
    };
    let first = tip(&h).expect("a tip is shown");
    h.get_by_label(&first).click();
    h.run_steps(2);
    let second = tip(&h).expect("still a tip");
    assert_ne!(first, second);
}

/// The screen point of a document pixel on the canvas.
fn doc_to_screen(h: &Harness<'static, GlitchApp>, p: [f32; 2]) -> egui::Pos2 {
    let canvas = h
        .ctx
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::unique("canvas-rect")))
        .expect("canvas");
    let t = h.state().shell.tab().unwrap();
    let img = egui::vec2(t.doc.width as f32, t.doc.height as f32);
    let r = t.view.image_rect(canvas, img);
    r.min + egui::vec2(p[0], p[1]) * t.view.zoom
}

fn doc_size(h: &Harness<'static, GlitchApp>) -> (u32, u32) {
    let t = h.state().shell.tab().unwrap();
    (t.doc.width, t.doc.height)
}

#[test]
fn photo_basics_new_canvas_size_and_crop() {
    use egui::{Key, Modifiers};
    use egui_kittest::kittest::Queryable;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.run_steps(1);
    // Ctrl+N — the "New document" window, Enter — a 1080 square with a white background.
    h.key_press_modifiers(Modifiers::COMMAND, Key::N);
    h.run_steps(2);
    assert!(h.state().shell.new_dialog.is_some());
    h.run_steps(4);
    // As tall as what is in it (the column lines once took the whole screen), its buttons
    // right under the columns.
    let title = h.get_by_label("New Document").rect();
    let create = h.get_by_label("Create").rect();
    let tall = create.bottom() - title.top();
    assert!(tall < 480.0, "title {title:?}, Create {create:?}");
    snap(&mut h, "40-new-document");
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert_eq!(doc_size(&h), (1080, 1080));
    assert_eq!(h.state().shell.tab().unwrap().title, "Untitled 1.png");
    // It is in "Recent" now, and the window opens there: a click takes its settings.
    assert_eq!(h.state().shell.recent_docs.items().len(), 1);
    h.key_press_modifiers(Modifiers::COMMAND, Key::N);
    h.run_steps(2);
    let d = h.state().shell.new_dialog.as_ref().unwrap();
    assert_eq!(d.group, gc_app::ui::new_doc::RECENT);
    h.state_mut().shell.new_dialog.as_mut().unwrap().w = 64;
    h.get_by_label("Untitled").click();
    h.run_steps(2);
    assert_eq!(h.state().shell.new_dialog.as_ref().unwrap().w, 1080);
    assert!(h.query_by_label_contains("1080×1080 · White").is_some());
    snap(&mut h, "41-new-document-recent");
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert!(h.state().shell.new_dialog.is_none());
    h.state_mut().shell.close_tab(0);
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);

    // Ctrl+Alt+C — canvas size, the edges are extended.
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::ALT, Key::C);
    h.run_steps(2);
    {
        let d = h.state_mut().shell.canvas_dialog.as_mut().expect("dialog");
        d.w = 1060;
        d.fill = gc_app::ui::image_menu::FillKind::Edge;
    }
    h.run_steps(1);
    snap(&mut h, "41-canvas-size");
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert_eq!(doc_size(&h), (1060, 640));
    assert_eq!(
        h.state().shell.tab().unwrap().doc.source.get_pixel(0, 0).0[3],
        255
    );
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(2);
    assert_eq!(doc_size(&h), (960, 640));

    // C — crop: drag the bottom right corner inwards, Enter.
    h.key_press(Key::C);
    h.run_steps(2);
    assert_eq!(h.state().shell.tool, gc_app::Tool::Crop);
    let zoom = h.state().shell.tab().unwrap().view.zoom;
    let br = doc_to_screen(&h, [960.0, 640.0]);
    drag(&mut h, br, br - egui::vec2(200.0, 100.0) * zoom);
    settle(&mut h);
    snap(&mut h, "42-crop");
    h.key_press(Key::Enter);
    h.run_steps(2);
    let (w, hh) = doc_size(&h);
    assert!(w.abs_diff(760) <= 2 && hh.abs_diff(540) <= 2, "{w}×{hh}");

    // Straighten: the frame shrinks, the result has no transparent corners.
    h.run_steps(1);
    h.state_mut()
        .shell
        .crop
        .as_mut()
        .expect("crop")
        .set_angle(8.0);
    settle(&mut h);
    snap(&mut h, "43-crop-straighten");
    h.key_press(Key::Enter);
    h.run_steps(2);
    let t = h.state().shell.tab().unwrap();
    assert!(t.doc.width < w && t.doc.height < hh);
    let (cw, ch) = (t.doc.width - 1, t.doc.height - 1);
    for (x, y) in [(0, 0), (cw, 0), (0, ch), (cw, ch)] {
        assert_eq!(t.doc.source.get_pixel(x, y).0[3], 255, "corner {x},{y}");
    }
}

#[test]
fn free_transform_scales_layer_and_cancels() {
    use egui::{Key, Modifiers};
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    let png = out_dir().join("test-xform.png");
    Image::from_fn(200, 120, |x, _| image::Rgba([250, x as u8, 60, 255]))
        .save(&png)
        .unwrap();
    h.state_mut().shell.place_image_path(&png);
    h.run_steps(2);
    let layer = |h: &Harness<'static, GlitchApp>| {
        let t = h.state().shell.tab().unwrap();
        match &t.doc.find(t.selected.unwrap()).unwrap().kind {
            gc_core::LayerKind::Image(im) => (im.image.width(), im.image.height(), im.x, im.y),
            _ => panic!("not an image layer"),
        }
    };
    assert_eq!(layer(&h), (200, 120, 380, 260));
    let steps = h.state().shell.tab().unwrap().history.position();
    h.key_press_modifiers(Modifiers::COMMAND, Key::T);
    h.run_steps(2);
    assert!(h.state().shell.xform.is_some());
    // The bottom right corner (580, 380) → (680, 440): proportionally ×1.5 from the top left.
    let from = doc_to_screen(&h, [580.0, 380.0]);
    let to = doc_to_screen(&h, [680.0, 440.0]);
    drag(&mut h, from, to);
    settle(&mut h);
    snap(&mut h, "44-free-transform");
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert!(h.state().shell.xform.is_none());
    let (w, hh, x, y) = layer(&h);
    assert!(w.abs_diff(300) <= 2 && hh.abs_diff(180) <= 2, "{w}×{hh}");
    assert!((x - 380).abs() <= 1 && (y - 260).abs() <= 1, "{x},{y}");
    assert_eq!(h.state().shell.tab().unwrap().history.position(), steps + 1);
    // Once more: a rotation outside the box, Esc — everything as it was, no history step.
    let before = layer(&h);
    h.key_press_modifiers(Modifiers::COMMAND, Key::T);
    h.run_steps(2);
    let outside = doc_to_screen(&h, [900.0, 100.0]);
    drag(&mut h, outside, outside + egui::vec2(0.0, 120.0));
    h.run_steps(1);
    assert_ne!(layer(&h), before);
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert_eq!(layer(&h), before);
    assert_eq!(h.state().shell.tab().unwrap().history.position(), steps + 1);
}

#[test]
fn composition_guides_and_rulers() {
    use egui::{Key, Modifiers};
    use gc_app::ui::guides::Overlay;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    // Ctrl+' — the grid (4×4 by default), Ctrl+R — rulers.
    h.key_press_modifiers(Modifiers::COMMAND, Key::Quote);
    h.key_press_modifiers(Modifiers::COMMAND, Key::R);
    h.run_steps(2);
    assert_eq!(h.state().shell.guides.overlay, Overlay::Grid);
    assert_eq!(h.state().shell.guides.grid, 4);
    assert!(h.state().shell.guides.rulers);
    snap(&mut h, "45-grid-rulers");
    h.state_mut().shell.guides.set(Overlay::Spiral);
    h.run_steps(1);
    h.key_press(Key::O);
    h.run_steps(2);
    assert_eq!(h.state().shell.guides.turn, 1);
    snap(&mut h, "46-golden-spiral");
    h.key_press_modifiers(Modifiers::COMMAND, Key::Quote);
    h.run_steps(1);
    assert_eq!(h.state().shell.guides.overlay, Overlay::None);
    // In the crop frame — the golden ratio.
    h.state_mut().shell.guides.crop = Overlay::Golden;
    h.key_press(Key::C);
    h.run_steps(2);
    snap(&mut h, "47-crop-golden");
}

#[test]
fn zoom_below_100_shows_exact_size_copy() {
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    // Fine detail: a 1 px checkerboard and thin lines — blur shows here right away.
    let img = Image::from_fn(1000, 700, |x, y| {
        let v = if (x / 4 + y / 4) % 2 == 0 { 230 } else { 30 };
        let line = x % 50 == 0 || y % 50 == 0;
        image::Rgba(if line {
            [255, 40, 40, 255]
        } else {
            [v, v, v, 255]
        })
    });
    h.state_mut()
        .shell
        .add_tab(DocTab::new(Document::new(img), "detail.png"));
    settle(&mut h);
    {
        let t = h.state_mut().shell.tabs.last_mut().unwrap();
        t.view.zoom = 0.9;
        t.view.fitted_to = None;
        t.view.fit_pending = false;
    }
    let t0 = std::time::Instant::now();
    let uid = h.state().shell.tab().unwrap().uid;
    loop {
        h.run_steps(1);
        let ready = h.state().shell.renders[&uid]
            .display
            .as_ref()
            .is_some_and(|(k, _)| (k.2, k.3) == (900, 630));
        if ready {
            break;
        }
        assert!(t0.elapsed() < Duration::from_secs(30), "no display copy");
        std::thread::sleep(Duration::from_millis(5));
    }
    h.run_steps(1);
    snap(&mut h, "48-zoom-90-sharp");
    // 100 % and above — no copy is needed.
    h.state_mut().shell.tabs.last_mut().unwrap().view.zoom = 1.0;
    h.run_steps(1);
    assert_eq!(h.state_mut().shell.want_display(1.0), None);
}

#[test]
fn try_on_survives_playback() {
    use gc_app::state::Addition;
    let mut h = harness();
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    h.state_mut().shell.with_tab(|t| {
        t.add_effect("floating-dust");
    });
    assert!(run_until(&mut h, 10, |a| a
        .shell
        .tab()
        .unwrap()
        .anim
        .playing()));
    // An effect try-on during playback: frames run, the try-on stays.
    h.state_mut().shell.set_try_on(
        "fx/atkinson",
        "Atkinson".into(),
        Addition::Effect("atkinson".into()),
    );
    let f0 = h.state().shell.tab().unwrap().anim.frame;
    let mut seen = std::collections::BTreeSet::new();
    run_until(&mut h, 15, |a| {
        seen.insert(a.shell.tab().unwrap().anim.frame);
        seen.len() >= 4
    });
    assert!(seen.len() >= 4 && seen.iter().any(|f| *f != f0), "{seen:?}");
    assert!(
        h.state().shell.try_on.is_some(),
        "try-on dropped by playback"
    );
    // Apply — the effect becomes a layer.
    let n = h.state().shell.tab().unwrap().doc.layers.len();
    h.state_mut().shell.apply_try_on();
    assert_eq!(h.state().shell.tab().unwrap().doc.layers.len(), n + 1);
    // Editing the document during playback cancels the try-on.
    h.state_mut()
        .shell
        .set_try_on("fx/bayer", "Bayer".into(), Addition::Effect("bayer".into()));
    h.run_steps(1);
    h.state_mut().shell.with_tab(|t| {
        t.add_effect("atkinson");
    });
    h.run_steps(2);
    assert!(h.state().shell.try_on.is_none());
}

#[test]
fn english_by_default_and_language_in_settings() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness();
    assert_eq!(h.state().shell.i18n.lang(), Lang::En);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Comma);
    h.run_steps(2);
    assert!(h.state().shell.show_settings);
    h.get_by_label("Settings");
    snap(&mut h, "50-settings");
    // The choice in Settings switches the language (in tests the settings file is not written).
    assert!(h.state().shell.settings_file.is_none());
    h.state_mut().shell.choose_lang(Lang::Uk);
    h.run_steps(2);
    assert_eq!(h.state().shell.i18n.lang(), Lang::Uk);
    h.get_by_label("Налаштування");
}

/// A number field (DragValue) with value `v` in the row of label `row`: they have no
/// accessible label of their own.
fn spin<'a>(h: &'a Harness<'static, GlitchApp>, row: &str, v: f64) -> egui_kittest::Node<'a> {
    use egui_kittest::kittest::{NodeT, Queryable};
    let y = h.get_by_label(row).rect().center().y;
    h.query_all_by_role(egui::accesskit::Role::SpinButton)
        .find(|n| {
            n.accesskit_node().numeric_value() == Some(v) && (n.rect().center().y - y).abs() < 8.0
        })
        .unwrap_or_else(|| panic!("no number field with {v} next to {row}"))
}

/// The chain button links width and height: canvas size grows proportionally, image size
/// can be typed in percent.
#[test]
fn size_dialogs_link_width_and_height() {
    use egui::{Event, Key, Modifiers};
    use egui_kittest::kittest::Queryable;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    // Canvas size: unlinked by default; the chain links the sides.
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::ALT, Key::C);
    h.run_steps(2);
    assert!(!h.state().shell.canvas_dialog.as_ref().unwrap().linked);
    h.get_by_label("Keep proportions").click();
    h.run_steps(1);
    assert!(h.state().shell.canvas_dialog.as_ref().unwrap().linked);
    spin(&h, "Size", 960.0).click();
    h.run_steps(1);
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.event(Event::Text("1920".into()));
    h.key_press(Key::Tab);
    h.run_steps(2);
    let d = h.state().shell.canvas_dialog.as_ref().unwrap();
    assert_eq!((d.w, d.h), (1920, 1280));
    snap(&mut h, "51-canvas-size-linked");
    h.key_press(Key::Escape);
    h.run_steps(2);

    // Image size: in percent, 50 % halves both sides.
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::ALT, Key::I);
    h.run_steps(2);
    h.get_by_label("%").click();
    h.run_steps(2);
    assert!(h.state().shell.resize_dialog.as_ref().unwrap().percent);
    spin(&h, "Size", 100.0).click();
    h.run_steps(1);
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.event(Event::Text("50".into()));
    h.key_press(Key::Tab);
    h.run_steps(2);
    let d = h.state().shell.resize_dialog.as_ref().unwrap();
    assert_eq!((d.w, d.h), (480, 320));
    snap(&mut h, "52-image-size-percent");
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert_eq!(doc_size(&h), (480, 320));
}

/// Quitting with unsaved changes asks first; without them the window closes right away.
#[test]
fn quit_asks_about_unsaved_changes() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    h.state_mut().shell.tabs[0].dirty = false;
    assert!(h.state_mut().shell.allow_quit());
    // An edit — the close request is held and the question opens.
    h.state_mut().shell.tabs[0].dirty = true;
    assert!(!h.state_mut().shell.allow_quit());
    h.run_steps(2);
    assert!(h.query_by_label("Unsaved changes").is_some());
    snap(&mut h, "53-quit-unsaved");
    // Cancel — stay.
    h.get_by_label("Cancel").click();
    h.run_steps(2);
    assert!(!h.state().shell.quit_confirm);
    assert!(!h.state().shell.quit_ok);
    // Close without saving — the next request goes through.
    assert!(!h.state_mut().shell.allow_quit());
    h.run_steps(2);
    h.get_by_label("Close without saving").click();
    h.run_steps(2);
    assert!(h.state().shell.quit_ok);
    assert!(h.state_mut().shell.allow_quit());
    // Save — a document that has its file is written there, then the window closes.
    let file = out_dir().join("quit-save.gcraft");
    let _ = std::fs::remove_file(&file);
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    h.state_mut().shell.tabs[0].path = Some(file.clone());
    h.state_mut().shell.tabs[0].dirty = true;
    assert!(!h.state_mut().shell.allow_quit());
    h.run_steps(2);
    assert!(h.query_by_label("Save as…").is_some());
    h.get_by_label("Save").click();
    h.run_steps(2);
    assert!(file.exists());
    assert!(!h.state().shell.tabs[0].dirty);
    assert!(h.state().shell.quit_ok);
}

#[test]
fn closed_unsaved_document_is_recovered_from_autosave() {
    use egui_kittest::kittest::Queryable;
    let dir = out_dir().join("autosave-test");
    let _ = std::fs::remove_dir_all(&dir);
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.autosave = gc_app::autosave::Autosave::open(Some(dir.clone()));
    h.state_mut().shell.add_tab(sample_tab());
    h.state_mut().shell.with_tab(|t| {
        t.add_effect("halftone");
    });
    settle(&mut h);
    let layers = h.state().shell.tabs[0].doc.layers.len();
    let title = h.state().shell.tabs[0].title.clone();
    // Closing an unsaved document keeps it in autosave, with a thumbnail of the picture.
    h.state_mut().shell.close_tab(0);
    h.run_steps(2);
    let entries = h.state().shell.autosave.entries();
    assert_eq!(entries.len(), 1);
    assert!(
        h.state()
            .shell
            .autosave
            .thumb_file(&entries[0])
            .unwrap()
            .exists()
    );
    // File → Recover unsaved projects… → Open.
    h.get_by_label("File").click();
    h.run_steps(2);
    h.get_by_label("Recover unsaved projects…").click();
    h.run_steps(3);
    assert!(h.state().shell.show_recovery);
    assert!(h.query_by_label(&title).is_some());
    snap(&mut h, "55-recover-unsaved");
    h.get_by_label("Open").click();
    h.run_steps(3);
    let s = &h.state().shell;
    assert_eq!(s.tabs.len(), 1);
    assert_eq!(s.tabs[0].doc.layers.len(), layers);
    assert!(s.tabs[0].dirty, "recovered changes are still unsaved");
    assert_eq!(s.tabs[0].title, title);
    // The entry now belongs to the open tab: nothing else to recover.
    assert!(s.autosave.recoverable(&s.tabs).is_empty());
    assert_eq!(s.autosave.entries().len(), 1);
    h.state_mut().shell.finish_autosave();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn particles_taken_apart_are_picked_dragged_and_hidden() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    let id = h
        .state_mut()
        .shell
        .tab_mut()
        .unwrap()
        .add_effect("confetti");
    show_panel(&mut h, gc_app::ui::Panel::Inspector);
    settle(&mut h);
    let effect = |h: &Harness<'static, GlitchApp>| match &h
        .state()
        .shell
        .tab()
        .unwrap()
        .doc
        .find(id)
        .unwrap()
        .kind
    {
        gc_core::LayerKind::Effect(e) => (**e).clone(),
        _ => panic!("not an effect"),
    };
    // Take apart: one history step.
    let steps = h.state().shell.tab().unwrap().history.position();
    scroll_to(
        &mut h,
        "Take apart into objects",
        egui::pos2(1240.0, 300.0),
        530.0,
    );
    h.get_by_label("Take apart into objects").click();
    h.run_steps(3);
    assert!(effect(&h).objects.on);
    // Paused: playing particles move on between the lookup here and the press.
    h.state_mut().shell.tab_mut().unwrap().anim.pause();
    h.run_steps(1);
    // Where a particle is in the frame shown: the same lookup the canvas makes.
    let hits = gc_app::ui::objects::layer_hits(h.state().shell.tab().unwrap(), id);
    let hit = *hits
        .iter()
        .filter(|p| p.r > 3.0 && p.x > 100.0 && p.x < 800.0 && p.y > 100.0 && p.y < 540.0)
        .max_by(|a, b| a.r.total_cmp(&b.r))
        .expect("a particle inside the frame");
    h.state_mut().shell.tool = gc_app::Tool::Move;
    h.run_steps(1);
    let canvas = h
        .ctx
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::unique("canvas-rect")))
        .expect("canvas");
    let t = h.state().shell.tab().unwrap();
    let zoom = t.view.zoom;
    let r = t.view.image_rect(canvas, egui::vec2(960.0, 640.0));
    let at = egui::pos2(r.min.x + hit.x * zoom, r.min.y + hit.y * zoom);
    // Smart guides off: which particles lie near depends on the frame the pause caught.
    h.state_mut().shell.guides.snap = false;
    // Drag it 48 document px right and 32 down: one step, the rest stay.
    drag(&mut h, at, at + egui::vec2(48.0, 32.0) * zoom);
    assert_eq!(h.state().shell.obj_pick, Some((id, hit.i)));
    let e = effect(&h);
    let ed = e.objects.edits[&hit.i];
    assert!(
        (ed.dx * 960.0 - 48.0).abs() < 1.5 && (ed.dy * 640.0 - 32.0).abs() < 1.5,
        "{ed:?}"
    );
    assert_eq!(e.objects.edits.len(), 1);
    assert_eq!(h.state().shell.tab().unwrap().history.position(), steps + 2);
    let moved = gc_app::ui::objects::layer_hits(h.state().shell.tab().unwrap(), id);
    let m = moved.iter().find(|p| p.i == hit.i).unwrap();
    assert!((m.x - hit.x - 48.0).abs() < 1.5, "{m:?} vs {hit:?}");
    // The picked object in the Inspector: speed "Stand still" (paused: the ring shows).
    h.state_mut().shell.tab_mut().unwrap().anim.pause();
    scroll_to(&mut h, "Stand still", egui::pos2(1240.0, 300.0), 530.0);
    h.get_by_label("Stand still").click();
    h.run_steps(3);
    assert_eq!(effect(&h).objects.edits[&hit.i].speed, 0);
    settle(&mut h);
    snap(&mut h, "56-particle-objects");
    // Delete hides the particle, not the layer.
    h.key_press(egui::Key::Delete);
    h.run_steps(3);
    let s = &h.state().shell;
    assert!(s.tab().unwrap().doc.find(id).is_some(), "the layer stays");
    assert!(effect(&h).objects.edits[&hit.i].hidden);
    assert_eq!(h.state().shell.obj_pick, None);
    // The hidden one is listed and comes back on its own, picked again.
    h.run_steps(2);
    let back = format!("{} {}", gc_app::ui::icons::EYE, hit.i);
    scroll_to(&mut h, &back, egui::pos2(1240.0, 300.0), 530.0);
    h.get_by_label(&back).click();
    h.run_steps(3);
    assert!(!effect(&h).objects.edits[&hit.i].hidden);
    assert_eq!(h.state().shell.obj_pick, Some((id, hit.i)));
    // Hide again; undo brings it back; "Assemble back" keeps the edits but stops using them.
    h.key_press(egui::Key::Delete);
    h.run_steps(3);
    assert!(effect(&h).objects.edits[&hit.i].hidden);
    h.state_mut().shell.with_tab(gc_app::state::DocTab::undo);
    h.run_steps(2);
    assert!(!effect(&h).objects.edits[&hit.i].hidden);
    scroll_to(&mut h, "Assemble back", egui::pos2(1240.0, 300.0), 530.0);
    h.get_by_label("Assemble back").click();
    h.run_steps(3);
    let e = effect(&h);
    assert!(!e.objects.on && !e.objects.edits.is_empty());
}

#[test]
fn layout_cells_taken_apart_are_moved_resized_and_restyled() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    let id = h
        .state_mut()
        .shell
        .tab_mut()
        .unwrap()
        .add_effect("editorial-grid");
    show_panel(&mut h, gc_app::ui::Panel::Inspector);
    settle(&mut h);
    let effect = |h: &Harness<'static, GlitchApp>| match &h
        .state()
        .shell
        .tab()
        .unwrap()
        .doc
        .find(id)
        .unwrap()
        .kind
    {
        gc_core::LayerKind::Effect(e) => (**e).clone(),
        _ => panic!("not an effect"),
    };
    scroll_to(
        &mut h,
        "Take apart into objects",
        egui::pos2(1240.0, 300.0),
        530.0,
    );
    h.get_by_label("Take apart into objects").click();
    h.run_steps(3);
    assert!(effect(&h).objects.on);
    let hits = gc_app::ui::objects::layer_hits(h.state().shell.tab().unwrap(), id);
    assert!(hits.len() > 3 && hits.iter().all(|c| c.is_rect()));
    let hit = *hits
        .iter()
        .filter(|c| c.x > 150.0 && c.x < 700.0 && c.y > 120.0 && c.y < 500.0)
        .max_by(|a, b| (a.hw * a.hh).total_cmp(&(b.hw * b.hh)))
        .expect("a cell inside the frame");
    h.state_mut().shell.tool = gc_app::Tool::Move;
    h.run_steps(1);
    let canvas = h
        .ctx
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::unique("canvas-rect")))
        .expect("canvas");
    let t = h.state().shell.tab().unwrap();
    let zoom = t.view.zoom;
    let r = t.view.image_rect(canvas, egui::vec2(960.0, 640.0));
    let screen = |x: f32, y: f32| egui::pos2(r.min.x + x * zoom, r.min.y + y * zoom);
    // Smart guides off: the moves land exactly.
    h.state_mut().shell.guides.snap = false;
    // Drag the cell 48 document px right and 32 down.
    let at = screen(hit.x, hit.y);
    drag(&mut h, at, at + egui::vec2(48.0, 32.0) * zoom);
    assert_eq!(h.state().shell.obj_pick, Some((id, hit.i)));
    let ed = effect(&h).objects.edits[&hit.i];
    assert!(
        (ed.dx * 960.0 - 48.0).abs() < 1.5 && (ed.dy * 640.0 - 32.0).abs() < 1.5,
        "{ed:?}"
    );
    let moved = gc_app::ui::objects::layer_hits(h.state().shell.tab().unwrap(), id);
    let m = *moved.iter().find(|c| c.i == hit.i).unwrap();
    assert!((m.x - hit.x - 48.0).abs() < 1.5, "{m:?} vs {hit:?}");
    // The edited cell lies on top of the rest.
    assert_eq!(moved.last().map(|c| c.i), Some(hit.i));
    // Its right handle widens it by 40 px; the left side stays.
    let grip = screen(m.x + m.hw, m.y);
    drag(&mut h, grip, grip + egui::vec2(40.0 * zoom, 0.0));
    let wide = gc_app::ui::objects::layer_hits(h.state().shell.tab().unwrap(), id);
    let wcell = *wide.iter().find(|c| c.i == hit.i).unwrap();
    assert!((wcell.hw - m.hw - 20.0).abs() < 1.5, "{wcell:?} vs {m:?}");
    assert!(((wcell.x - wcell.hw) - (m.x - m.hw)).abs() < 1.5);
    assert!((wcell.hh - m.hh).abs() < 0.5);
    // A flat fill of its own colour from the Inspector.
    scroll_to(&mut h, "Fill", egui::pos2(1240.0, 300.0), 530.0);
    let row = h.get_by_label("Fill").rect().center().y;
    h.query_all_by_role(egui::accesskit::Role::ComboBox)
        .find(|n| (n.rect().center().y - row).abs() < 8.0)
        .expect("fill combo")
        .click();
    h.run_steps(2);
    h.get_by_label("Flat").click();
    h.run_steps(3);
    assert_eq!(effect(&h).objects.edits[&hit.i].fill, Some(3));
    scroll_to(&mut h, "Own colour", egui::pos2(1240.0, 300.0), 530.0);
    h.get_by_label("Own colour").click();
    h.run_steps(3);
    assert!(effect(&h).objects.edits[&hit.i].color.is_some());
    // Paused: the picked cell's frame and handles show.
    h.state_mut().shell.tab_mut().unwrap().anim.pause();
    h.hover_at(screen(20.0, 20.0));
    settle(&mut h);
    snap(&mut h, "57-layout-cells");
    // Delete hides the cell, not the layer.
    h.key_press(egui::Key::Delete);
    h.run_steps(3);
    assert!(effect(&h).objects.edits[&hit.i].hidden);
    assert!(h.state().shell.tab().unwrap().doc.find(id).is_some());
}

#[test]
fn glass_pieces_taken_apart_are_picked_moved_and_recoloured() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    let id = h
        .state_mut()
        .shell
        .tab_mut()
        .unwrap()
        .add_effect("stained-glass");
    show_panel(&mut h, gc_app::ui::Panel::Inspector);
    settle(&mut h);
    let effect = |h: &Harness<'static, GlitchApp>| match &h
        .state()
        .shell
        .tab()
        .unwrap()
        .doc
        .find(id)
        .unwrap()
        .kind
    {
        gc_core::LayerKind::Effect(e) => (**e).clone(),
        _ => panic!("not an effect"),
    };
    scroll_to(
        &mut h,
        "Take apart into objects",
        egui::pos2(1240.0, 300.0),
        530.0,
    );
    h.get_by_label("Take apart into objects").click();
    h.run_steps(3);
    let hits = gc_app::ui::objects::layer_hits(h.state().shell.tab().unwrap(), id);
    assert!(hits.len() > 10, "{} pieces", hits.len());
    let hit = *hits
        .iter()
        .min_by(|a, b| {
            let d = |c: &gc_algos::ObjHit| (c.x - 480.0).hypot(c.y - 320.0);
            d(a).total_cmp(&d(b))
        })
        .unwrap();
    h.state_mut().shell.tool = gc_app::Tool::Move;
    h.state_mut().shell.guides.snap = false;
    h.run_steps(1);
    let canvas = h
        .ctx
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::unique("canvas-rect")))
        .expect("canvas");
    let t = h.state().shell.tab().unwrap();
    let zoom = t.view.zoom;
    let r = t.view.image_rect(canvas, egui::vec2(960.0, 640.0));
    let at = egui::pos2(r.min.x + hit.x * zoom, r.min.y + hit.y * zoom);
    // The piece under its own middle is the one picked, then dragged 40 px left.
    drag(&mut h, at, at + egui::vec2(-40.0, 0.0) * zoom);
    assert_eq!(h.state().shell.obj_pick, Some((id, hit.i)));
    let ed = effect(&h).objects.edits[&hit.i];
    assert!((ed.dx * 960.0 + 40.0).abs() < 1.5, "{ed:?}");
    // Pieces have width, height and colour; no speed.
    scroll_to(&mut h, "Own colour", egui::pos2(1240.0, 300.0), 530.0);
    assert!(h.query_by_label("Width").is_some() && h.query_by_label("Stand still").is_none());
    h.get_by_label("Own colour").click();
    h.run_steps(3);
    assert!(effect(&h).objects.edits[&hit.i].color.is_some());
    h.state_mut().shell.tab_mut().unwrap().anim.pause();
    settle(&mut h);
    snap(&mut h, "58-glass-pieces");
}

#[test]
fn moved_layers_snap_to_the_canvas_unless_ctrl_is_held_and_align_buttons_work() {
    use egui::Modifiers;
    use egui_kittest::kittest::Queryable;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    let png = out_dir().join("test-snap-sticker.png");
    Image::from_pixel(200, 120, image::Rgba([250, 120, 60, 255]))
        .save(&png)
        .unwrap();
    h.state_mut().shell.place_image_path(&png);
    std::fs::remove_file(&png).ok();
    h.state_mut().shell.tool = gc_app::Tool::Move;
    h.run_steps(2);
    let pos = |h: &Harness<'static, GlitchApp>| {
        let t = h.state().shell.tab().unwrap();
        match &t.doc.find(t.selected.unwrap()).unwrap().kind {
            gc_core::LayerKind::Image(im) => (im.x, im.y),
            _ => panic!("not an image layer"),
        }
    };
    // Placed in the centre of the 960×640 canvas.
    assert_eq!(pos(&h), (380, 260));
    let rect = h
        .ctx
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::unique("canvas-rect")))
        .expect("canvas");
    let zoom = h.state().shell.tab().unwrap().view.zoom;
    let c = rect.center();
    // 4 screen px off the centre: it stays on the centre lines.
    drag(&mut h, c, c + egui::vec2(4.0, 4.0));
    assert_eq!(pos(&h), (380, 260));
    // With Ctrl it moves freely.
    drag_mod(&mut h, Modifiers::COMMAND, c, c + egui::vec2(4.0, 4.0));
    let (x, y) = pos(&h);
    let off = (4.0 / zoom).round() as i32;
    assert!(
        (x - 380 - off).abs() <= 1 && (y - 260 - off).abs() <= 1,
        "{x},{y}"
    );
    // Snapping off in the View settings: it moves freely too.
    h.state_mut().shell.guides.snap = false;
    drag(&mut h, c, c + egui::vec2(4.0, 4.0));
    let (x2, _) = pos(&h);
    assert!((x2 - x - off).abs() <= 1, "{x2}");
    h.state_mut().shell.guides.snap = true;
    // The align buttons in the Move bar.
    h.get_by_label("Align to the right edge of the canvas")
        .click();
    h.run_steps(2);
    assert_eq!(pos(&h).0, 760);
    h.get_by_label("Align to the top edge of the canvas")
        .click();
    h.run_steps(2);
    assert_eq!(pos(&h), (760, 0));
    h.get_by_label("Centre horizontally on the canvas").click();
    h.run_steps(2);
    assert_eq!(pos(&h).0, 380);
    settle(&mut h);
    snap(&mut h, "57-align-bar");
    // Three selected layers align to each other and spread evenly.
    let first = h.state().shell.tab().unwrap().selected.unwrap();
    h.state_mut().shell.tab_mut().unwrap().nudge(-300, 40);
    h.state_mut().shell.tab_mut().unwrap().commit_edit();
    let mut ids = vec![first];
    for (w, hh) in [(60, 60), (100, 30)] {
        let png = out_dir().join(format!("test-snap-{w}.png"));
        Image::from_pixel(w, hh, image::Rgba([60, 200, 120, 255]))
            .save(&png)
            .unwrap();
        h.state_mut().shell.place_image_path(&png);
        std::fs::remove_file(&png).ok();
        ids.push(h.state().shell.tab().unwrap().selected.unwrap());
    }
    {
        let t = h.state_mut().shell.tab_mut().unwrap();
        t.select_only(ids[0]);
        t.toggle_selected(ids[1]);
        t.toggle_selected(ids[2]);
    }
    h.run_steps(2);
    let at = |h: &Harness<'static, GlitchApp>, id| match &h
        .state()
        .shell
        .tab()
        .unwrap()
        .doc
        .find(id)
        .unwrap()
        .kind
    {
        gc_core::LayerKind::Image(im) => (im.x, im.y),
        _ => panic!("not an image layer"),
    };
    // 200×120 at (80, 40), 60×60 at (450, 290), 100×30 at (430, 305).
    assert_eq!(at(&h, ids[0]), (80, 40));
    h.get_by_label("Align top edges").click();
    h.run_steps(2);
    assert!(ids.iter().all(|&id| at(&h, id).1 == 40));
    // The canvas buttons are gone while several layers are selected.
    assert!(
        h.query_by_label("Align to the top edge of the canvas")
            .is_none()
    );
    h.get_by_label("Space evenly across").click();
    h.run_steps(2);
    // 80…530 holds 200 + 60 + 100: two gaps of 45. The 100-wide one is the rightmost.
    assert_eq!(at(&h, ids[0]).0, 80);
    assert_eq!(at(&h, ids[1]).0, 325);
    assert_eq!(at(&h, ids[2]).0, 430);
    // One undo puts the spacing back.
    h.state_mut().shell.tab_mut().unwrap().undo();
    assert_eq!(at(&h, ids[1]).0, 450);
    h.state_mut().shell.tab_mut().unwrap().redo();
    settle(&mut h);
    snap(&mut h, "60-align-selection");
}

/// The ◆ next to a slider adds a key on the current frame; two keys animate the value
/// along the curve, and ◆ on a key removes it.
#[test]
fn keyframe_buttons_animate_a_parameter_along_a_curve() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    let id = h
        .state_mut()
        .shell
        .tab_mut()
        .unwrap()
        .add_effect("halftone");
    show_panel(&mut h, gc_app::ui::Panel::Inspector);
    settle(&mut h);
    let effect = |h: &Harness<'static, GlitchApp>| match &h
        .state()
        .shell
        .tab()
        .unwrap()
        .doc
        .find(id)
        .unwrap()
        .kind
    {
        gc_core::LayerKind::Effect(e) => (**e).clone(),
        _ => panic!("not an effect"),
    };
    const ADD: &str = "Add a key on this frame (the parameter starts to animate)";
    const REMOVE: &str = "Remove the key on this frame";
    // Frame 0: the first ◆ belongs to Cell Size (8 px).
    h.get_all_by_label(ADD).next().expect("key button").click();
    h.run_steps(3);
    let e = effect(&h);
    assert_eq!(e.motion.tracks.len(), 1);
    let tr = &e.motion.tracks[0];
    assert_eq!(tr.target, "cellSize");
    assert_eq!(tr.keys.len(), 1);
    assert_eq!((tr.keys[0].t, tr.keys[0].v), (0.0, 8.0));
    // The first key makes the document animated, but playback does not start by itself.
    assert!(!h.state().shell.tab().unwrap().anim.playing());
    // The middle frame: a second key.
    let frames = h.state().shell.tab().unwrap().doc.anim.frames();
    h.state_mut().shell.tab_mut().unwrap().seek_anim(frames / 2);
    h.run_steps(3);
    h.get_all_by_label(ADD).next().unwrap().click();
    h.run_steps(3);
    let e = effect(&h);
    assert_eq!(e.motion.tracks[0].keys.len(), 2);
    assert!((e.motion.tracks[0].keys[1].t - 0.5).abs() < 1e-6);
    // On a key the ◆ removes it; again — adds it back.
    h.get_all_by_label(REMOVE).next().expect("on a key").click();
    h.run_steps(3);
    assert_eq!(effect(&h).motion.tracks[0].keys.len(), 1);
    h.get_all_by_label(ADD).next().unwrap().click();
    h.run_steps(3);
    assert_eq!(effect(&h).motion.tracks[0].keys.len(), 2);
    // Raise the second key and check the frames in between follow the curve.
    {
        let t = h.state_mut().shell.tab_mut().unwrap();
        if let gc_core::LayerKind::Effect(e) = &mut t.doc.find_mut(id).unwrap().kind {
            e.motion.tracks[0].keys[1].v = 24.0;
        }
    }
    let doc = h.state().shell.tab().unwrap().doc.clone();
    let cell = |k: u32| match &gc_algos::anim::frame(&doc, k).find(id).unwrap().kind {
        gc_core::LayerKind::Effect(e) => e.params.num("cellSize"),
        _ => unreachable!(),
    };
    assert_eq!(cell(0), 8.0);
    assert_eq!(cell(frames / 2), 24.0);
    let quarter = cell(frames / 4);
    assert!(quarter > 8.0 && quarter < 24.0, "{quarter}");
    // Holds after the last key.
    assert_eq!(cell(frames * 3 / 4), 24.0);
    h.run_steps(3);
    // The curve editor shows up in Motion.
    scroll_to(&mut h, "Curve", egui::pos2(1240.0, 300.0), 600.0);
    settle(&mut h);
    snap(&mut h, "58-keyframes");
}

/// A picture layer gets keys on X from the Inspector; the frames between follow the curve,
/// and dragging the layer moves its whole path.
#[test]
fn picture_layers_animate_with_keys_and_move_with_their_path() {
    use egui::Modifiers;
    use egui_kittest::kittest::Queryable;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    let png = out_dir().join("test-keys-pic.png");
    Image::from_pixel(200, 120, image::Rgba([250, 120, 60, 255]))
        .save(&png)
        .unwrap();
    h.state_mut().shell.place_image_path(&png);
    std::fs::remove_file(&png).ok();
    let id = h.state().shell.tab().unwrap().selected.unwrap();
    show_panel(&mut h, gc_app::ui::Panel::Inspector);
    h.state_mut().shell.tool = gc_app::Tool::Move;
    settle(&mut h);
    let layer = |h: &Harness<'static, GlitchApp>| {
        h.state().shell.tab().unwrap().doc.find(id).unwrap().clone()
    };
    const ADD: &str = "Add a key on this frame (the parameter starts to animate)";
    scroll_to(&mut h, "Keyframes", egui::pos2(1240.0, 300.0), 530.0);
    h.get_by_label("Keyframes").click();
    h.run_steps(3);
    // The rows under the heading in view.
    scroll_to(&mut h, "Keyframes", egui::pos2(1240.0, 300.0), 330.0);
    // Frame 0: the first key button belongs to X (380, the placed position).
    h.get_all_by_label(ADD).next().expect("key button").click();
    h.run_steps(3);
    let l = layer(&h);
    assert_eq!(l.tracks.len(), 1);
    assert_eq!(l.tracks[0].target, "x");
    assert_eq!((l.tracks[0].keys[0].t, l.tracks[0].keys[0].v), (0.0, 380.0));
    assert!(h.state().shell.tab().unwrap().is_animated());
    assert!(!h.state().shell.tab().unwrap().anim.playing());
    // The middle frame: a second key, then raised to 680.
    let frames = h.state().shell.tab().unwrap().doc.anim.frames();
    h.state_mut().shell.tab_mut().unwrap().seek_anim(frames / 2);
    h.run_steps(3);
    h.get_all_by_label(ADD).next().unwrap().click();
    h.run_steps(3);
    assert_eq!(layer(&h).tracks[0].keys.len(), 2);
    h.state_mut()
        .shell
        .tab_mut()
        .unwrap()
        .doc
        .find_mut(id)
        .unwrap()
        .tracks[0]
        .keys[1]
        .v = 680.0;
    let x_at = |h: &Harness<'static, GlitchApp>, k: u32| {
        let doc = h.state().shell.tab().unwrap().doc.clone();
        match &gc_algos::anim::frame(&doc, k).find(id).unwrap().kind {
            gc_core::LayerKind::Image(im) => im.x,
            _ => unreachable!(),
        }
    };
    assert_eq!(x_at(&h, 0), 380);
    assert_eq!(x_at(&h, frames / 2), 680);
    let q = x_at(&h, frames / 4);
    assert!(q > 380 && q < 680, "{q}");
    // Dragging (on the middle frame, where it is now drawn) moves the whole path.
    h.run_steps(3);
    let rect = h
        .ctx
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::unique("canvas-rect")))
        .expect("canvas");
    let zoom = h.state().shell.tab().unwrap().view.zoom;
    let c = rect.center();
    drag_mod(
        &mut h,
        Modifiers::COMMAND,
        c,
        c + egui::vec2(0.0, 50.0) * zoom,
    );
    let l = layer(&h);
    let dx = (l.tracks[0].keys[0].v - 380.0, l.tracks[0].keys[1].v - 680.0);
    assert_eq!(dx, (0.0, 0.0), "X keys stay: the drag was straight down");
    match &l.kind {
        gc_core::LayerKind::Image(im) => assert!((im.y - 310).abs() <= 1, "{}", im.y),
        _ => unreachable!(),
    }
    drag_mod(
        &mut h,
        Modifiers::COMMAND,
        c,
        c + egui::vec2(-40.0, 0.0) * zoom,
    );
    let l = layer(&h);
    let k0 = l.tracks[0].keys[0].v;
    assert!((k0 - 340.0).abs() <= 1.0, "{k0}");
    assert!((l.tracks[0].keys[1].v - k0 - 300.0).abs() < 1e-9);
    // Keyed opacity: the Layer slider shows this frame's value without writing anything.
    h.state_mut()
        .shell
        .tab_mut()
        .unwrap()
        .doc
        .find_mut(id)
        .unwrap()
        .tracks
        .push(gc_core::Track::new(
            "opacity",
            vec![gc_core::Key::new(0.0, 1.0), gc_core::Key::new(1.0, 0.0)],
        ));
    let steps = h.state().shell.tab().unwrap().history.position();
    let edits = h.state().shell.tab().unwrap().edits();
    h.run_steps(4);
    assert_eq!(h.state().shell.tab().unwrap().history.position(), steps);
    assert_eq!(h.state().shell.tab().unwrap().edits(), edits);
    assert_eq!(layer(&h).opacity, 1.0);
    settle(&mut h);
    snap(&mut h, "61-picture-keys");
}

/// The Move tool drags an effect layer's result; the Position section shows and keys it.
#[test]
fn effect_layers_move_with_the_move_tool_and_their_position_animates() {
    use egui::Modifiers;
    use egui_kittest::kittest::Queryable;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    let id = h
        .state_mut()
        .shell
        .tab_mut()
        .unwrap()
        .add_effect("halftone");
    show_panel(&mut h, gc_app::ui::Panel::Inspector);
    h.state_mut().shell.tool = gc_app::Tool::Move;
    settle(&mut h);
    let place = |h: &Harness<'static, GlitchApp>| match &h
        .state()
        .shell
        .tab()
        .unwrap()
        .doc
        .find(id)
        .unwrap()
        .kind
    {
        gc_core::LayerKind::Effect(e) => e.place,
        _ => panic!("not an effect"),
    };
    let rect = h
        .ctx
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::unique("canvas-rect")))
        .expect("canvas");
    let zoom = h.state().shell.tab().unwrap().view.zoom;
    let c = rect.center();
    // A small drag sticks to the canvas (snapping); with Ctrl it moves freely.
    drag(&mut h, c, c + egui::vec2(3.0, 3.0));
    assert!(place(&h).is_identity());
    let steps = h.state().shell.tab().unwrap().history.position();
    drag_mod(
        &mut h,
        Modifiers::COMMAND,
        c,
        c + egui::vec2(96.0, 0.0) * zoom,
    );
    let p = place(&h);
    assert!((p.x * 960.0 - 96.0).abs() <= 1.0 && p.y == 0.0, "{p:?}");
    assert_eq!(h.state().shell.tab().unwrap().history.position(), steps + 1);
    // Nudged by a pixel (the arrow keys stay with the timeline for effect layers).
    h.state_mut().shell.with_tab(|t| {
        t.nudge(0, 1);
        t.commit_edit();
    });
    h.run_steps(2);
    assert!((place(&h).y * 640.0 - 1.0).abs() < 1e-3);
    // The Position section shows it in per cent, with key buttons.
    scroll_to(&mut h, "Position", egui::pos2(1240.0, 300.0), 530.0);
    h.get_by_label("Position").click();
    h.run_steps(3);
    assert_eq!(h.state().shell.tab().unwrap().selected, Some(id));
    scroll_to(&mut h, "Scale", egui::pos2(1240.0, 300.0), 530.0);
    // Keys on X: 0 at the start, 50 % in the middle — the frames in between move along.
    {
        let t = h.state_mut().shell.tab_mut().unwrap();
        if let gc_core::LayerKind::Effect(e) = &mut t.doc.find_mut(id).unwrap().kind {
            e.motion.tracks.push(gc_core::Track::new(
                "place.x",
                vec![gc_core::Key::new(0.0, 0.0), gc_core::Key::new(0.5, 0.5)],
            ));
        }
    }
    let doc = h.state().shell.tab().unwrap().doc.clone();
    let frames = doc.anim.frames();
    let x_at = |k: u32| match &gc_algos::anim::frame(&doc, k).find(id).unwrap().kind {
        gc_core::LayerKind::Effect(e) => e.place.x,
        _ => unreachable!(),
    };
    assert_eq!(x_at(0), 0.0);
    assert!((x_at(frames / 2) - 0.5).abs() < 1e-6);
    let q = x_at(frames / 4);
    assert!(q > 0.0 && q < 0.5, "{q}");
    settle(&mut h);
    snap(&mut h, "59-effect-position");
}

#[test]
fn an_effect_dropped_on_a_picture_acts_on_it_alone() {
    use egui_kittest::kittest::Queryable;
    use gc_app::ui::Panel;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    let bg: Image = (*sample_tab_sized(960, 640).doc.source).clone();
    let mut t = DocTab::new(Document::new(bg.clone()), "picture-filters.png");
    // A round picture in the middle, and an effect above it that acts on everything.
    let disc = Image::from_fn(360, 360, |x, y| {
        let d = ((x as f32 - 180.0).powi(2) + (y as f32 - 180.0).powi(2)).sqrt();
        let v = (255.0 * (1.0 - d / 180.0)).clamp(0.0, 255.0) as u8;
        image::Rgba([240, v, 255 - v / 2, if d < 180.0 { 255 } else { 0 }])
    });
    let pic = t.place_image(disc, "Disc");
    let fx = t.add_effect("atkinson");
    t.doc.find_mut(fx).unwrap().name = "Dither".into();
    h.state_mut().shell.add_tab(t);
    gc_app::ui::close_panel(&mut h.state_mut().dock, Panel::Inspector);
    settle(&mut h);
    show_panel(&mut h, Panel::Layers);
    h.run_steps(2);

    let from = h.get_by_label("Dither").rect().center();
    let to = h.get_by_label("Disc").rect().center();
    drag(&mut h, from, to);
    settle(&mut h);
    let doc = h.state().shell.tab().unwrap().doc.clone();
    assert_eq!(doc.layers.len(), 1, "the effect went into the picture");
    assert_eq!(doc.find(pic).unwrap().filters[0].id, fx);
    // The photo around the disc is as it was; the disc is dithered.
    let img = gc_algos::Renderer::new(1 << 30).render(&doc).image;
    assert_eq!(img.get_pixel(20, 20), bg.get_pixel(20, 20));
    let inside: std::collections::HashSet<_> = (460..500)
        .flat_map(|x| (300..340).map(move |y| (x, y)))
        .map(|(x, y)| img.get_pixel(x, y).0)
        .collect();
    assert!(inside.len() <= 2, "1-bit inside the disc: {inside:?}");
    // The effect is listed under its picture.
    let (r_pic, r_fx) = (
        h.get_by_label("Disc").rect(),
        h.get_by_label("Dither").rect(),
    );
    assert!(r_fx.top() > r_pic.top() && r_fx.left() >= r_pic.left());
    snap(&mut h, "62-picture-filters");
    // In the inspector: the effects act on the picture alone or on the whole canvas.
    h.state_mut().dock = gc_app::ui::default_dock();
    h.state_mut().shell.with_tab(|t| t.selected = Some(pic));
    settle(&mut h);
    let steps = h.state().shell.tab().unwrap().history.position();
    assert!(
        !h.state()
            .shell
            .tab()
            .unwrap()
            .doc
            .find(pic)
            .unwrap()
            .filters_everywhere
    );
    h.get_by_label("Whole canvas").click();
    settle(&mut h);
    let t = h.state().shell.tab().unwrap();
    assert!(t.doc.find(pic).unwrap().filters_everywhere);
    assert_eq!(t.history.position(), steps + 1);
    snap(&mut h, "62-picture-filters-canvas");
}

#[test]
fn the_background_becomes_a_photo_layer_with_a_click_or_a_dropped_effect() {
    use egui_kittest::kittest::Queryable;
    use gc_app::ui::Panel;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    let bg: Image = (*sample_tab_sized(480, 320).doc.source).clone();
    let mut t = DocTab::new(Document::new(bg.clone()), "bg.png");
    let fx = t.add_effect("atkinson");
    t.doc.find_mut(fx).unwrap().name = "Dither".into();
    h.state_mut().shell.add_tab(t);
    gc_app::ui::close_panel(&mut h.state_mut().dock, Panel::Inspector);
    settle(&mut h);
    show_panel(&mut h, Panel::Layers);
    h.run_steps(2);
    let from = h.get_by_label("Dither").rect().center();
    let to = h.get_by_label_contains("Background").rect().center();
    drag(&mut h, from, to);
    h.run_steps(2);
    let doc = h.state().shell.tab().unwrap().doc.clone();
    assert_eq!(doc.layers.len(), 1);
    assert_eq!(doc.layers[0].name, "Photo");
    assert_eq!(
        doc.layers[0]
            .filters
            .iter()
            .map(|l| l.id)
            .collect::<Vec<_>>(),
        [fx]
    );
    assert!(doc.source.pixels().all(|p| p[3] == 0));
    // A click on the (now transparent) background only explains.
    h.get_by_label_contains("Background").click();
    h.run_steps(2);
    assert_eq!(h.state().shell.tab().unwrap().doc.layers.len(), 1);
}

#[test]
fn a_transformed_photo_keeps_what_goes_past_the_canvas() {
    use egui::{Key, Modifiers};
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    let bg: Image = (*sample_tab_sized(480, 320).doc.source).clone();
    h.state_mut()
        .shell
        .add_tab(DocTab::new(Document::new(bg), "photo.png"));
    settle(&mut h);
    {
        // Small enough that there is room around the picture to turn it.
        let t = h.state_mut().shell.tabs.last_mut().unwrap();
        t.view.zoom = 1.0;
        t.view.fitted_to = None;
        t.view.fit_pending = false;
    }
    h.run_steps(2);
    // Ctrl+T without a layer: the photo becomes a layer and is transformed as one.
    h.key_press_modifiers(Modifiers::COMMAND, Key::T);
    h.run_steps(2);
    assert!(h.state().shell.xform.is_some());
    let t = h.state().shell.tab().unwrap();
    assert_eq!(t.doc.layers.len(), 1);
    // A rotation (dragging outside the box), Enter.
    let outside = doc_to_screen(&h, [560.0, 40.0]);
    drag(&mut h, outside, outside + egui::vec2(0.0, 140.0));
    h.key_press(Key::Enter);
    h.run_steps(2);
    let t = h.state().shell.tab().unwrap();
    let gc_core::LayerKind::Image(im) = &t.doc.layers[0].kind else {
        panic!("an image layer")
    };
    // The turned photo is larger than the canvas and reaches past it: nothing was cut.
    assert!(
        im.image.width() > 480 && im.image.height() > 320,
        "{}×{}",
        im.image.width(),
        im.image.height()
    );
    assert!(im.x < 0 && im.y < 0, "{},{}", im.x, im.y);
    // What is past the canvas stays in view, faintly.
    settle(&mut h);
    snap(&mut h, "63-beyond-canvas");
    // Undo brings the photo back as it was (two steps: the layer, the transform).
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(2);
    let t = h.state().shell.tab().unwrap();
    assert!(t.doc.layers.is_empty() && t.doc.source.get_pixel(0, 0)[3] == 255);
}

#[test]
fn a_selection_can_start_past_the_picture_and_a_click_there_drops_it() {
    use gc_app::selection::Shape;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    {
        let t = h.state_mut().shell.tabs.last_mut().unwrap();
        t.view.zoom = 0.5;
        t.view.fitted_to = None;
        t.view.fit_pending = false;
    }
    h.run_steps(2);
    h.state_mut().shell.tool = gc_app::Tool::RectSelect;
    // From above-left of the picture into it: the frame stops at the picture's edges.
    let (a, b) = (
        doc_to_screen(&h, [-60.0, -60.0]),
        doc_to_screen(&h, [300.0, 200.0]),
    );
    drag(&mut h, a, b);
    let sel = h.state().shell.tab().unwrap().selection.clone();
    let Some(Shape::Rect { a, b }) = sel.map(|s| s.shape) else {
        panic!("a frame")
    };
    let lo = [a[0].min(b[0]), a[1].min(b[1])];
    let hi = [a[0].max(b[0]), a[1].max(b[1])];
    assert!(
        lo == [0.0, 0.0] && (hi[0] - 300.0).abs() < 3.0 && (hi[1] - 200.0).abs() < 3.0,
        "{lo:?} {hi:?}"
    );
    // A frame drawn wholly beside the picture selects nothing.
    let (a, b) = (
        doc_to_screen(&h, [-200.0, 100.0]),
        doc_to_screen(&h, [-40.0, 300.0]),
    );
    drag(&mut h, a, b);
    assert!(h.state().shell.tab().unwrap().selection.is_none());
    // With the move tool, a click past the picture drops the selection too.
    let (a, b) = (
        doc_to_screen(&h, [100.0, 100.0]),
        doc_to_screen(&h, [300.0, 200.0]),
    );
    drag(&mut h, a, b);
    assert!(h.state().shell.tab().unwrap().selection.is_some());
    h.state_mut().shell.tool = gc_app::Tool::Move;
    let past = doc_to_screen(&h, [-80.0, 300.0]);
    click(&mut h, past);
    assert!(h.state().shell.tab().unwrap().selection.is_none());
}

#[test]
fn shapes_eyedropper_bucket_and_a_colour_layer() {
    use gc_app::ui::shapes::ShapeKind;
    use gc_core::LayerKind;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    let grey = Image::from_pixel(960, 640, image::Rgba([90, 90, 90, 255]));
    h.state_mut()
        .shell
        .add_tab(DocTab::new(Document::new(grey), "plain.png"));
    settle(&mut h);
    {
        let t = h.state_mut().shell.tabs.last_mut().unwrap();
        t.view.zoom = 0.5;
        t.view.fitted_to = None;
        t.view.fit_pending = false;
    }
    h.run_steps(2);
    let green = gc_palette::Rgb(10, 200, 30);
    h.state_mut().shell.color = green;
    // A rectangle: a filled path layer of the current colour.
    h.state_mut().shell.tool = gc_app::Tool::Shape;
    let (a, b) = (
        doc_to_screen(&h, [100.0, 100.0]),
        doc_to_screen(&h, [300.0, 200.0]),
    );
    drag(&mut h, a, b);
    let path = |h: &Harness<'static, GlitchApp>| {
        let t = h.state().shell.tab().unwrap();
        match &t.doc.find(t.selected.unwrap()).unwrap().kind {
            LayerKind::Path(p) => (**p).clone(),
            k => panic!("not a path: {k:?}"),
        }
    };
    let p = path(&h);
    assert_eq!((p.nodes.len(), p.fill, p.stroke), (4, Some(green), None));
    // A star with five rays, an outlined ellipse.
    h.state_mut().shell.shape.kind = ShapeKind::Star;
    let (a, b) = (
        doc_to_screen(&h, [500.0, 100.0]),
        doc_to_screen(&h, [700.0, 300.0]),
    );
    drag(&mut h, a, b);
    assert_eq!(path(&h).nodes.len(), 10);
    h.state_mut().shell.shape.kind = ShapeKind::Ellipse;
    h.state_mut().shell.shape.stroke = true;
    let (a, b) = (
        doc_to_screen(&h, [100.0, 400.0]),
        doc_to_screen(&h, [300.0, 600.0]),
    );
    drag(&mut h, a, b);
    let p = path(&h);
    assert!(p.nodes.len() == 4 && p.stroke == Some(green) && p.fill == Some(green));
    settle(&mut h);
    snap(&mut h, "64-shapes");
    // The eyedropper takes the rectangle's colour back after another one was chosen.
    h.state_mut().shell.color = gc_palette::Rgb(0, 0, 0);
    h.state_mut().shell.tool = gc_app::Tool::Eyedropper;
    let inside = doc_to_screen(&h, [200.0, 150.0]);
    click(&mut h, inside);
    assert_eq!(h.state().shell.color, green);
    // The bucket with no picture layer selected: the rectangle's area on a new layer.
    let n = h.state().shell.tab().unwrap().doc.layers.len();
    h.state_mut().shell.with_tab(|t| t.selected = None);
    h.state_mut().shell.color = gc_palette::Rgb(255, 0, 0);
    h.state_mut().shell.tool = gc_app::Tool::Bucket;
    click(&mut h, inside);
    let fill = |h: &Harness<'static, GlitchApp>, x: u32, y: u32| {
        let t = h.state().shell.tab().unwrap();
        match &t.doc.find(t.selected.unwrap()).unwrap().kind {
            LayerKind::Image(im) => im.image.get_pixel(x, y).0,
            k => panic!("not a picture: {k:?}"),
        }
    };
    assert_eq!(h.state().shell.tab().unwrap().doc.layers.len(), n + 1);
    assert_eq!(fill(&h, 200, 150), [255, 0, 0, 255]);
    assert_eq!(fill(&h, 50, 50)[3], 0, "only the rectangle is filled");
    // On the selected picture layer the bucket paints in place.
    h.state_mut().shell.color = gc_palette::Rgb(0, 0, 255);
    click(&mut h, inside);
    assert_eq!(h.state().shell.tab().unwrap().doc.layers.len(), n + 1);
    assert_eq!(fill(&h, 200, 150), [0, 0, 255, 255]);
    // A colour layer covers the whole picture with the current colour.
    h.state_mut().shell.add_color_layer();
    let p = path(&h);
    assert_eq!(
        (p.nodes[2].p, p.fill),
        ([960.0, 640.0], Some(gc_palette::Rgb(0, 0, 255)))
    );
}

fn right_click_at(h: &mut Harness<'static, GlitchApp>, p: egui::Pos2) {
    use egui::{Event, Modifiers, PointerButton};
    h.event(Event::PointerMoved(p));
    h.run_steps(1);
    for pressed in [true, false] {
        h.event(Event::PointerButton {
            pos: p,
            button: PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        h.run_steps(1);
    }
    h.run_steps(2);
}

/// The picture layer named `name` of the active document.
fn picture<'a>(
    h: &'a Harness<'static, GlitchApp>,
    id: gc_core::LayerId,
) -> &'a gc_core::ImageLayer {
    match &h.state().shell.tab().unwrap().doc.find(id).unwrap().kind {
        gc_core::LayerKind::Image(im) => im,
        k => panic!("not a picture: {k:?}"),
    }
}

/// The scene from a bug report: an empty canvas, a colour layer, a pasted cut-out picture —
/// then what a Photoshop user does with it: library previews, turn and flip, select and
/// delete, copy to a new layer, erase, the Select menu, limiting an effect to the picture.
#[test]
fn photoshop_style_editing_of_a_pasted_picture() {
    use egui_kittest::kittest::Queryable;
    use gc_app::selection::{SelOp, Shape};
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    let blank = DocTab::new(Document::new(Image::new(800, 600)), "poster.png");
    h.state_mut().shell.add_tab(blank);
    h.state_mut().shell.color = gc_palette::Rgb(240, 140, 0);
    h.state_mut().shell.add_color_layer();
    let cut = Image::from_fn(300, 300, |x, y| {
        let (dx, dy) = (x as f32 - 150.0, y as f32 - 150.0);
        let a = if dx * dx + dy * dy < 120.0 * 120.0 {
            255
        } else {
            0
        };
        image::Rgba([(x * 255 / 300) as u8, 180, 200, a])
    });
    h.state_mut().shell.paste_image(cut, None);
    let pic = h.state().shell.tab().unwrap().selected.unwrap();
    settle(&mut h);

    // 1. Library previews show the effect on what is on the canvas, not on the empty photo.
    let ascii_cat = gc_algos::get("ascii").unwrap().meta().category;
    h.state_mut().shell.effects_cat = Some(ascii_cat);
    h.state_mut()
        .shell
        .open_library(gc_app::ui::library::LibTab::Effects);
    settle(&mut h);
    settle(&mut h);
    snap(&mut h, "ps-01-library-previews");
    let label = h.get_all_by_label("ASCII").next().unwrap().rect();
    let shot = h.render().unwrap();
    let ppp = h.ctx.pixels_per_point();
    let (mut sum, mut n) = (0u64, 0u64);
    for y in ((label.top() - 70.0) * ppp) as u32..((label.top() - 10.0) * ppp) as u32 {
        for x in ((label.left() + 10.0) * ppp) as u32..((label.right() - 10.0) * ppp) as u32 {
            let p = shot.get_pixel(x, y);
            sum += p[0] as u64 + p[1] as u64;
            n += 2;
        }
    }
    assert!(
        sum / n.max(1) > 40,
        "the ASCII preview is dark: {}",
        sum / n.max(1)
    );
    h.key_press(egui::Key::Escape);
    h.state_mut().shell.library_open = false;
    h.run_steps(2);

    // 2. A turned picture keeps its outline; the Move box follows it.
    h.state_mut().shell.with_tab(|t| {
        t.selected = Some(pic);
        assert!(t.rotate_layers(30.0));
    });
    assert!(picture(&h, pic).frame.is_some());
    h.state_mut().shell.tool = gc_app::Tool::Move;
    settle(&mut h);
    snap(&mut h, "ps-02-turned-outline");
    // Ctrl+T starts from the turned box, not from the square around it.
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::T);
    h.run_steps(2);
    let x = h.state().shell.xform.as_ref().expect("free transform");
    assert!((x.frame.angle - 30.0).abs() < 0.5, "{}", x.frame.angle);
    assert!((x.frame.half[0] - 150.0).abs() < 1.0, "{:?}", x.frame.half);
    snap(&mut h, "ps-02b-transform-box");
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    assert!(h.state().shell.xform.is_none());

    // 3. Right click on the canvas → Flip horizontal: the outline turns the other way.
    let centre = canvas_screen(&h, [400.0, 300.0]);
    right_click_at(&mut h, centre);
    snap(&mut h, "ps-03-canvas-menu");
    h.get_by_label_contains("Flip horizontal").click();
    h.run_steps(2);
    let f = gc_core::free::Frame::from_corners(picture(&h, pic).corners());
    assert!(
        (f.angle.rem_euclid(360.0) - 150.0).abs() < 0.5 || (f.angle + 30.0).abs() < 0.5,
        "angle {}",
        f.angle
    );
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(2);
    assert_eq!(picture(&h, pic).frame, None, "both undone");

    // 4. A rectangle over the left half of the picture, then Delete: those pixels go, the layer stays.
    h.state_mut().shell.tool = gc_app::Tool::RectSelect;
    let (a, b) = (
        canvas_screen(&h, [200.0, 100.0]),
        canvas_screen(&h, [400.0, 500.0]),
    );
    drag(&mut h, a, b);
    assert!(h.state().shell.tab().unwrap().selection.is_some());
    let layers = h.state().shell.tab().unwrap().doc.layers.len();
    h.key_press(egui::Key::Delete);
    h.run_steps(2);
    let im = picture(&h, pic);
    let at = |im: &gc_core::ImageLayer, dx: i32, dy: i32| {
        im.image.get_pixel((dx - im.x) as u32, (dy - im.y) as u32)[3]
    };
    assert_eq!((at(im, 350, 300), at(im, 450, 300)), (0, 255));
    assert_eq!(h.state().shell.tab().unwrap().doc.layers.len(), layers);
    settle(&mut h);
    snap(&mut h, "ps-04-delete-selection");
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(2);
    assert_eq!(at(picture(&h, pic), 350, 300), 255);

    // 5. Ctrl+J with the selection: a new layer with just that part.
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::J);
    h.run_steps(2);
    let t = h.state().shell.tab().unwrap();
    let copy = t.selected.unwrap();
    assert_ne!(copy, pic);
    assert_eq!(t.doc.find(copy).unwrap().name, "Layer via copy");
    let im = picture(&h, copy);
    assert_eq!((im.x, im.y, im.image.dimensions()), (200, 100, (200, 400)));
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(2);

    // 6. Selection modes: subtract a smaller rectangle with the options bar button.
    h.get_by_label("Subtract from selection (Alt)").click();
    h.run_steps(1);
    assert_eq!(h.state().shell.sel_mode, SelOp::Subtract);
    let (a, b) = (
        canvas_screen(&h, [250.0, 200.0]),
        canvas_screen(&h, [350.0, 300.0]),
    );
    drag(&mut h, a, b);
    let m = h
        .state()
        .shell
        .tab()
        .unwrap()
        .selection
        .as_ref()
        .unwrap()
        .mask(800, 600);
    assert_eq!((m.get(220, 150), m.get(300, 250)), (255, 0));
    assert!(matches!(
        h.state()
            .shell
            .tab()
            .unwrap()
            .selection
            .as_ref()
            .unwrap()
            .shape,
        Shape::Pixels(_)
    ));
    h.get_by_label("New selection").click();
    h.run_steps(1);

    // 7. The Select menu in the menu bar.
    h.get_by_label("Select").click();
    h.run_steps(2);
    snap(&mut h, "ps-05-select-menu");
    h.get_by_label_contains("Deselect").click();
    h.run_steps(2);
    assert!(h.state().shell.tab().unwrap().selection.is_none());
    h.get_by_label("Select").click();
    h.run_steps(2);
    h.get_by_label_contains("Layer pixels").click();
    h.run_steps(2);
    let m = h
        .state()
        .shell
        .tab()
        .unwrap()
        .selection
        .as_ref()
        .unwrap()
        .mask(800, 600);
    // The pasted circle (radius 120 at the canvas centre): inside yes, its square corner no.
    assert_eq!((m.get(400, 300), m.get(260, 160)), (255, 0));
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::D);
    h.run_steps(1);

    // 8. The eraser takes pixels off the picture (one history step).
    h.state_mut().shell.tool = gc_app::Tool::Eraser;
    h.state_mut().shell.brush.radius = 10.0;
    h.state_mut().shell.brush.hardness = 1.0;
    let steps = h.state().shell.tab().unwrap().history.position();
    let (a, b) = (
        canvas_screen(&h, [330.0, 300.0]),
        canvas_screen(&h, [470.0, 300.0]),
    );
    drag(&mut h, a, b);
    let t = h.state().shell.tab().unwrap();
    assert_eq!(t.history.position(), steps + 1);
    assert!(
        t.doc.find(pic).unwrap().mask.is_none(),
        "pixels, not a mask"
    );
    assert_eq!(at(picture(&h, pic), 400, 300), 0);
    assert_eq!(at(picture(&h, pic), 400, 250), 255);
    settle(&mut h);
    snap(&mut h, "ps-06-eraser");

    // 9. An effect above the picture limited to it in the Inspector: the colour around stays.
    h.state_mut().shell.tool = gc_app::Tool::Move;
    h.state_mut().shell.with_tab(|t| {
        t.selected = Some(pic);
        t.add_effect("thermal");
    });
    h.state_mut().shell.focus_panel = Some(gc_app::ui::Panel::Inspector);
    settle(&mut h);
    let corner = |h: &mut Harness<'static, GlitchApp>| {
        let t = h.state().shell.tab().unwrap().doc.clone();
        gc_algos::Renderer::new(1 << 28)
            .render(&t)
            .image
            .get_pixel(20, 20)
            .0
    };
    assert_ne!(
        corner(&mut h),
        [240, 140, 0, 255],
        "on everything below at first"
    );
    snap(&mut h, "ps-07a-effect-inspector");
    // The "Applies to" list is the second one in the Inspector, under the blend mode.
    let mut combos: Vec<_> = h
        .query_all_by_role(egui::accesskit::Role::ComboBox)
        .filter(|n| n.rect().left() > 1100.0)
        .map(|n| n.rect())
        .collect();
    combos.sort_by(|a, b| a.top().total_cmp(&b.top()));
    click(&mut h, combos[1].center());
    h.run_steps(2);
    h.get_by_label_contains("Only Pasted").click();
    h.run_steps(2);
    let fx = h.state().shell.tab().unwrap().selected.unwrap();
    assert_eq!(
        h.state().shell.tab().unwrap().scope(fx),
        Some((gc_app::edit_ops::Scope::Picture, pic))
    );
    assert_eq!(corner(&mut h), [240, 140, 0, 255]);
    settle(&mut h);
    snap(&mut h, "ps-07-effect-on-picture");
}

#[test]
fn tone_bands_are_split_distributed_reversed_and_dragged() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    let id = h
        .state_mut()
        .shell
        .tab_mut()
        .unwrap()
        .add_effect("tone-shapes");
    show_panel(&mut h, gc_app::ui::Panel::Inspector);
    settle(&mut h);
    let bands = |h: &Harness<'static, GlitchApp>| match &h
        .state()
        .shell
        .tab()
        .unwrap()
        .doc
        .find(id)
        .unwrap()
        .kind
    {
        gc_core::LayerKind::Effect(e) => gc_core::bands::parse(e.params.text("bands")),
        _ => panic!("not an effect"),
    };
    let starts = |b: &[gc_core::bands::Band]| b.iter().map(|x| x.start).collect::<Vec<_>>();
    let n0 = bands(&h).len();
    scroll_to(&mut h, "Distribute", egui::pos2(1240.0, 300.0), 530.0);
    // The second band is picked at first; splitting it adds one more.
    h.get_by_label("Split").click();
    h.run_steps(2);
    assert_eq!(bands(&h).len(), n0 + 1);
    h.get_by_label("Distribute").click();
    h.run_steps(2);
    assert_eq!(starts(&bands(&h)), [0, 43, 85, 128, 171, 213]);
    let before = bands(&h);
    h.get_by_label("Reverse").click();
    h.run_steps(2);
    let after = bands(&h);
    assert_eq!(after[0].shape, before[before.len() - 1].shape);
    assert_eq!(starts(&after), starts(&before));
    // Dragging the boundary at tone 85 to about 110.
    let bar = h
        .get_by_label("Drag a boundary to move it; click a band to pick it.")
        .rect();
    let x_of = |tone: f32| bar.left() + bar.width() * tone / 256.0;
    let y = bar.center().y;
    drag(
        &mut h,
        egui::pos2(x_of(85.0), y),
        egui::pos2(x_of(110.0), y),
    );
    let moved = bands(&h)[2].start;
    assert!((108..=112).contains(&moved), "{moved}");
    // A click picks the band under it.
    click_at(&mut h, egui::pos2(x_of(240.0), y));
    h.run_steps(2);
    h.get_by_label("Band 6: tones 213–255");
    settle(&mut h);
    snap(&mut h, "65-tone-bands");
}

/// With the pencil (or a brush) the mouse turns into the tool's outline on the canvas, but a
/// window over the canvas keeps the mouse and gets no outline.
#[test]
fn a_window_over_the_canvas_keeps_the_mouse() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    h.state_mut().shell.tool = gc_app::Tool::Pencil;
    let cursor = |h: &mut Harness<'static, GlitchApp>, at: egui::Pos2| {
        h.event(egui::Event::PointerMoved(at));
        h.run_steps(2);
        h.output().platform_output.cursor_icon
    };
    let (w, hh) = (1440.0, 900.0);
    let middle = egui::pos2(w * 0.4, hh * 0.5);
    assert_eq!(
        cursor(&mut h, middle),
        egui::CursorIcon::None,
        "the pencil square"
    );
    h.state_mut().shell.new_dialog = Some(gc_app::ui::new_doc::NewDialog::default());
    h.run_steps(2);
    // An empty part of the window: under the templates, above the buttons.
    let pin = h.get_by_label("Tall pin 2:3").rect();
    let create = h.get_by_label("Create").rect();
    let over = egui::pos2(pin.center().x, (pin.bottom() + create.top()) / 2.0);
    assert_ne!(
        cursor(&mut h, over),
        egui::CursorIcon::None,
        "over the window"
    );
}

/// Enter that ends typing a number in the New Document window does not create the document.
#[test]
fn enter_in_a_number_field_of_a_new_document_does_not_create_it() {
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.new_dialog = Some(gc_app::ui::new_doc::NewDialog::default());
    h.run_steps(2);
    let tabs = h.state().shell.tabs.len();
    let width = spin(&h, "Width", 1080.0).rect().center();
    click_at(&mut h, width);
    h.run_steps(1);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.event(egui::Event::Text("1920".into()));
    h.run_steps(1);
    h.key_press(egui::Key::Enter);
    h.run_steps(2);
    let d = h.state().shell.new_dialog.as_ref().expect("still open");
    assert_eq!(d.w, 1920);
    assert_eq!(h.state().shell.tabs.len(), tabs);
    // With nothing being typed Enter creates it.
    h.key_press(egui::Key::Enter);
    h.run_steps(2);
    assert!(h.state().shell.new_dialog.is_none());
    assert_eq!(h.state().shell.tabs.len(), tabs + 1);
}

/// The tools panel: a tool dragged onto another makes a group (one button, the picked tool
/// on it), right-click opens the group, a shortcut shows its tool, dragging between buttons
/// moves a tool, and the panel can be reset.
#[test]
fn tools_move_and_group_on_the_panel() {
    use egui::Key;
    use egui_kittest::kittest::Queryable;
    use gc_app::Tool;
    use gc_app::ui::icons;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    // A tool's button on the panel (the left column), if it shows there.
    let on_panel = |h: &Harness<'static, GlitchApp>, icon: &str| {
        h.query_all_by_label(icon)
            .map(|n| n.rect())
            .find(|r| r.right() < 50.0)
    };
    let pencil = on_panel(&h, icons::PENCIL).unwrap();
    let paint = on_panel(&h, icons::BRUSH).unwrap();
    drag(&mut h, pencil.center(), paint.center());
    h.run_steps(2);
    let face = |h: &Harness<'static, GlitchApp>, t: Tool| {
        let l = &h.state().shell.toolbar;
        let (b, s, _) = l.find(t).unwrap();
        (l.blocks[b][s].tools.clone(), l.blocks[b][s].shown())
    };
    assert_eq!(
        face(&h, Tool::Paint),
        (vec![Tool::Paint, Tool::Pencil], Tool::Pencil)
    );
    assert_eq!(h.state().shell.tool, Tool::Pencil);
    assert!(
        on_panel(&h, icons::BRUSH).is_none(),
        "one button for the two"
    );
    // Right-click: the group's tools; the brush picked shows on the button.
    let at = on_panel(&h, icons::PENCIL).unwrap().center();
    right_click_at(&mut h, at);
    snap(&mut h, "93-tool-group");
    h.get_by_label_contains("Brush (B)").click();
    h.run_steps(2);
    assert_eq!(h.state().shell.tool, Tool::Paint);
    assert_eq!(face(&h, Tool::Paint).1, Tool::Paint);
    assert!(
        h.query_by_label("Take out of the group").is_none(),
        "closed"
    );
    // The pencil's shortcut shows the pencil there again.
    h.key_press(Key::N);
    h.run_steps(2);
    assert_eq!(face(&h, Tool::Paint).1, Tool::Pencil);
    // Between buttons: the eyedropper above "Move", at the top of the panel.
    let mv = on_panel(&h, icons::MOVE).unwrap();
    let eye = on_panel(&h, icons::EYEDROPPER).unwrap();
    drag(
        &mut h,
        eye.center(),
        mv.center() - egui::vec2(0.0, mv.height() * 0.4),
    );
    h.run_steps(2);
    let first = h.state().shell.toolbar.blocks[0][0].shown();
    assert_eq!(first, Tool::Eyedropper);
    // A plain click still picks.
    h.get_all_by_label(icons::MOVE)
        .find(|n| n.rect().right() < 50.0)
        .unwrap()
        .click();
    h.run_steps(2);
    assert_eq!(h.state().shell.tool, Tool::Move);
    // Take the pencil out of the group, then reset the panel.
    h.key_press(Key::N);
    h.run_steps(2);
    let at = on_panel(&h, icons::PENCIL).unwrap().center();
    right_click_at(&mut h, at);
    h.get_by_label("Take out of the group").click();
    h.run_steps(2);
    assert_eq!(face(&h, Tool::Pencil).0, vec![Tool::Pencil]);
    let at = on_panel(&h, icons::MOVE).unwrap().center();
    right_click_at(&mut h, at);
    h.get_by_label("Reset the tools panel").click();
    h.run_steps(2);
    assert_eq!(h.state().shell.toolbar, gc_app::toolbar::Layout::default());
}

#[test]
fn settings_sections_change_the_app_and_reset_all_undoes_them() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    // The wheel zooms the canvas as it comes.
    let at = canvas_screen(&h, [480.0, 320.0]);
    let wheel = |h: &mut Harness<'static, GlitchApp>| {
        h.event(egui::Event::PointerMoved(at));
        h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, 60.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: egui::Modifiers::NONE,
        });
        h.run_steps(4);
    };
    let view = |h: &Harness<'static, GlitchApp>| {
        let v = &h.state().shell.tab().unwrap().view;
        (v.zoom, v.pan)
    };
    let (z0, p0) = view(&h);
    wheel(&mut h);
    let (z1, _) = view(&h);
    assert!(z1 > z0 * 1.05, "the wheel zooms: {z0} → {z1}");

    h.state_mut().shell.show_settings = true;
    h.run_steps(4);
    h.get_by_label("Canvas and work").click();
    h.run_steps(2);
    h.get_by_label("Scrolls").click();
    h.run_steps(2);
    snap(&mut h, "50b-settings-canvas");
    assert!(!h.state().shell.prefs.wheel_zooms);
    h.get_by_label("Performance").click();
    h.run_steps(2);
    h.get_by_label("Files").click();
    h.run_steps(2);
    h.get_by_label("Start from my own settings").click();
    h.run_steps(2);
    snap(&mut h, "50c-settings-files");
    assert!(h.state().shell.prefs.new_doc.is_some());
    h.get_by_label("Interface").click();
    h.run_steps(2);
    h.get_by_label("Show tips in the status bar").click();
    h.run_steps(2);
    assert!(!h.state().shell.prefs.tips);
    h.state_mut().shell.show_settings = false;
    h.run_steps(2);
    // Now the wheel scrolls: the zoom stays, the picture moves.
    let (z2, p2) = view(&h);
    wheel(&mut h);
    let (z3, p3) = view(&h);
    assert_eq!(z2, z3);
    assert!(
        (p3.y - p2.y).abs() > 10.0,
        "the wheel scrolls: {p2:?} → {p3:?}"
    );
    let _ = p0;

    // Undo depth and the quick preview size come into force at once.
    {
        let s = &mut h.state_mut().shell;
        s.prefs.undo_steps = 25;
        s.prefs.preview_mpx = 1.0;
    }
    let ctx = h.ctx.clone();
    h.state_mut().shell.apply_prefs(&ctx);
    assert_eq!(h.state().shell.tab().unwrap().history.limit(), 25);
    // Documents opened later keep as many steps.
    h.state_mut().shell.add_tab(sample_tab());
    assert_eq!(h.state().shell.tab().unwrap().history.limit(), 25);
    assert_eq!(h.state().shell.preview_px(), 1_000_000);

    h.state_mut().shell.show_settings = true;
    h.run_steps(2);
    h.get_by_label("Reset all").click();
    h.run_steps(2);
    let s = &h.state().shell;
    assert_eq!(s.prefs.lang, gc_app::settings::Settings::default().lang);
    assert!(s.prefs.wheel_zooms && s.prefs.tips && s.prefs.new_doc.is_none());
    assert_eq!(
        s.tab().unwrap().history.limit(),
        gc_app::state::HISTORY_LIMIT
    );
    assert_eq!(s.preview_px(), gc_app::worker::PREVIEW_PX);
    assert!(s.settings_file.is_none(), "tests never write settings");
}

#[test]
fn a_formula_effect_shows_its_mistake_and_names_its_sliders() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    let src = Image::from_fn(64, 48, |x, y| {
        image::Rgba([(x * 4) as u8, (y * 5) as u8, 90, 255])
    });
    let mut tab = DocTab::new(Document::new(src.clone()), "f.png");
    let fx = tab.add_effect(gc_algos::formula::ID);
    h.state_mut().shell.add_tab(tab);
    settle(&mut h);
    // The example code works: no mistake, and the guide is there.
    h.get_by_label("How to write a formula");
    assert!(h.query_all_by_label_contains("Line ").next().is_none());

    // Typed code with a mistake: shown under the code with its line, the picture stays.
    let code = h.get_by_role(egui::accesskit::Role::MultilineTextInput);
    code.focus();
    h.run_steps(1);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.get_by_role(egui::accesskit::Role::MultilineTextInput)
        .type_text("r = 1 - r\ng = q");
    settle(&mut h);
    h.get_by_label("⚠ Line 2: no name \"q\" (make one with let)");
    snap(&mut h, "94-formula-mistake");
    let shown = |h: &Harness<'static, GlitchApp>| {
        let s = &h.state().shell;
        s.renders[&s.tab().unwrap().uid].image.clone().unwrap()
    };
    assert_eq!(shown(&h).get_pixel(10, 10), src.get_pixel(10, 10));

    // Fixed: the effect applies; named sliders show their names.
    h.key_press(egui::Key::Backspace);
    h.get_by_role(egui::accesskit::Role::MultilineTextInput)
        .type_text("1 - g");
    {
        let t = h.state_mut().shell.tab_mut().unwrap();
        let l = t.doc.find_mut(fx).unwrap();
        let gc_core::LayerKind::Effect(e) = &mut l.kind else {
            panic!("an effect")
        };
        e.params.set("sliders", "Strength, Size");
        t.changed();
    }
    settle(&mut h);
    assert!(h.query_all_by_label_contains("Line ").next().is_none());
    let p = shown(&h).get_pixel(10, 10).0;
    let s = src.get_pixel(10, 10).0;
    assert_eq!(p, [255 - s[0], 255 - s[1], s[2], 255]);
    h.get_by_label("Strength");
    h.get_by_label("Size");
    h.get_by_label("p3");
}

#[test]
fn about_shows_the_version_and_links_that_open_only_on_a_click() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness();
    for (lang, name, support) in [
        (Lang::En, "65-about-en", "Support the project"),
        (Lang::Uk, "65-about-uk", "Підтримати проєкт"),
    ] {
        h.state_mut().shell.set_lang(lang);
        h.state_mut().shell.show_about = true;
        settle(&mut h);
        assert!(h.query_by_label(support).is_some(), "{lang:?}");
        assert!(h.query_by_label("Ko-fi").is_some());
        // Nothing was asked of the network: no link was opened.
        assert!(h.ctx.output(|o| o.commands.is_empty()), "{lang:?}");
        snap(&mut h, name);
    }
    let links = &gc_app::links::LINKS;
    assert_eq!(links.kofi, "https://ko-fi.com/w1z4rdd");
}

/// Press a button at `from` with keys held, go to `to` in steps and stay there pressed.
fn hold_drag(
    h: &mut Harness<'static, GlitchApp>,
    button: egui::PointerButton,
    m: egui::Modifiers,
    from: egui::Pos2,
    to: egui::Pos2,
) {
    use egui::Event;
    h.event(Event::ModifiersChanged(m));
    h.event(Event::PointerMoved(from));
    h.run_steps(1);
    h.event(Event::PointerButton {
        pos: from,
        button,
        pressed: true,
        modifiers: m,
    });
    h.run_steps(1);
    for i in 1..=6 {
        h.event(Event::PointerMoved(from + (to - from) * (i as f32 / 6.0)));
        h.run_steps(1);
    }
}

fn let_go(h: &mut Harness<'static, GlitchApp>, button: egui::PointerButton, at: egui::Pos2) {
    h.event(egui::Event::PointerButton {
        pos: at,
        button,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    h.run_steps(2);
}

/// Dodge, burn and liquify on the document's own photo, one undoable step each; the options
/// bar, the brush menu and the brush changed with Alt and the right button.
#[test]
fn retouching_tools_and_the_brush_by_mouse() {
    use egui::{Key, Modifiers, PointerButton};
    use egui_kittest::kittest::Queryable;
    use gc_app::Tool;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    let c = canvas_rect(&h).center();
    let z = h.state().shell.tab().unwrap().view.zoom;
    let made = h.state().shell.tab().unwrap().history.labels().len();
    let photo = |h: &Harness<'static, GlitchApp>| h.state().shell.tab().unwrap().doc.source.clone();
    let before = photo(&h);
    // O — dodge, O again — burn.
    h.key_press(Key::O);
    h.run_steps(1);
    assert_eq!(h.state().shell.tool, Tool::Dodge);
    h.state_mut().shell.tone.size = 90.0;
    drag(&mut h, c - egui::vec2(80.0, 0.0), c + egui::vec2(80.0, 0.0));
    h.run_steps(2);
    let lighter = photo(&h);
    let sum = |i: &Image| {
        i.pixels()
            .map(|p| p.0[..3].iter().map(|&v| v as u64).sum::<u64>())
            .sum::<u64>()
    };
    assert!(sum(&lighter) > sum(&before));
    h.key_press(Key::O);
    h.run_steps(1);
    assert_eq!(h.state().shell.tool, Tool::Burn);
    snap(&mut h, "70-burn");
    drag(
        &mut h,
        c - egui::vec2(80.0, 60.0),
        c + egui::vec2(80.0, 60.0),
    );
    h.run_steps(2);
    assert!(sum(&photo(&h)) < sum(&lighter));
    // Liquify, then back step by step.
    h.key_press(Key::R);
    h.run_steps(1);
    h.state_mut().shell.warp.size = 240.0;
    drag(&mut h, c, c + egui::vec2(60.0, -30.0));
    settle(&mut h);
    let labels = h.state().shell.tab().unwrap().history.labels();
    assert_eq!(labels[made..], ["Dodge", "Burn", "Liquify"]);
    for l in &labels {
        let key = gc_app::state::history_key(l);
        assert_ne!(h.state().shell.tr(&key), key, "{l} is translated");
    }
    snap(&mut h, "71-liquify");
    h.get_by_label("Reset").click();
    h.run_steps(2);
    for _ in 0..4 {
        undo_key(&mut h);
    }
    assert!(*photo(&h) == *before);
    // Alt and the right button: the edge of the brush follows the pointer, down is harder.
    h.state_mut().shell.tool = Tool::Paint;
    h.state_mut().shell.paint_brush.size = 40.0;
    h.state_mut().shell.paint_brush.hardness = 0.2;
    let to = c + egui::vec2(50.0, 68.0);
    hold_drag(&mut h, PointerButton::Secondary, Modifiers::ALT, c, to);
    let b = h.state().shell.paint_brush;
    assert!((b.size - (40.0 + 100.0 / z)).abs() < 2.0, "{b:?}");
    assert!((b.hardness - 0.6).abs() < 0.02, "{b:?}");
    snap(&mut h, "72-brush-resize");
    let_go(&mut h, PointerButton::Secondary, to);
    assert!(h.state().shell.brush_resize.is_none());
    assert!(
        h.query_by_label("Layer and selection").is_none(),
        "no menu after a drag"
    );
    // A plain right click: the sliders.
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: c,
            button: PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        h.run_steps(1);
    }
    h.run_steps(2);
    h.get_by_label_contains("Layer and selection");
    snap(&mut h, "73-brush-menu");
    h.key_press(Key::Escape);
    h.run_steps(2);
    // Digits: the opacity of the brush, not of a layer.
    h.key_press(Key::Num3);
    h.run_steps(1);
    assert_eq!(h.state().shell.paint_brush.opacity, 0.3);
    let t = h.state().shell.tab().unwrap();
    assert_eq!(
        t.doc.layers.last().unwrap().opacity,
        0.35,
        "layers keep theirs"
    );
}

/// Colours: Alt picks one while painting, X swaps the two, D — black and white.
#[test]
fn colours_by_keys_and_alt() {
    use egui::{Key, Modifiers, PointerButton};
    use gc_app::Tool;
    use gc_palette::Rgb;
    let mut h = harness();
    let img = Image::from_pixel(400, 300, image::Rgba([12, 200, 90, 255]));
    h.state_mut()
        .shell
        .add_tab(DocTab::new(Document::new(img), "green.png"));
    settle(&mut h);
    let c = canvas_rect(&h).center();
    h.state_mut().shell.tool = Tool::Paint;
    h.state_mut().shell.color = Rgb(250, 10, 10);
    h.state_mut().shell.color_back = Rgb(1, 2, 3);
    hold_drag(
        &mut h,
        PointerButton::Primary,
        Modifiers::ALT,
        c,
        c + egui::vec2(30.0, 0.0),
    );
    assert_eq!(h.state().shell.tool, Tool::Paint, "only for a moment");
    snap(&mut h, "74-alt-picker");
    let_go(&mut h, PointerButton::Primary, c);
    assert_eq!(h.state().shell.color, Rgb(12, 200, 90));
    assert!(
        h.state().shell.tab().unwrap().doc.layers.is_empty(),
        "nothing painted"
    );
    h.key_press(Key::X);
    h.run_steps(1);
    assert_eq!(h.state().shell.color, Rgb(1, 2, 3));
    assert_eq!(h.state().shell.color_back, Rgb(12, 200, 90));
    h.key_press(Key::D);
    h.run_steps(1);
    assert_eq!(h.state().shell.color, Rgb(0, 0, 0));
    assert_eq!(h.state().shell.color_back, Rgb(255, 255, 255));
}

/// The Move tool picks layers by a click, drags with Shift along an axis and with Alt a copy;
/// Ctrl borrows it from another tool.
#[test]
fn move_tool_picks_copies_and_keeps_to_an_axis() {
    use egui::{Modifiers, PointerButton};
    use gc_app::Tool;
    let mut h = harness();
    h.state_mut().shell.add_tab(sample_tab());
    let (mut a, mut b) = (0, 0);
    h.state_mut().shell.with_tab(|t| {
        let pic = |c: [u8; 3]| Image::from_pixel(60, 60, image::Rgba([c[0], c[1], c[2], 255]));
        a = t.place_image(pic([240, 60, 60]), "a");
        b = t.place_image(pic([60, 60, 240]), "b");
        for (id, x) in [(a, 40), (b, 200)] {
            if let Some(gc_core::LayerKind::Image(im)) = t.doc.find_mut(id).map(|l| &mut l.kind) {
                (im.x, im.y) = (x, 60);
            }
        }
        t.changed();
    });
    settle(&mut h);
    h.state_mut().shell.guides.snap = false;
    let at = |h: &Harness<'static, GlitchApp>, id| {
        let t = h.state().shell.tab().unwrap();
        match &t.doc.find(id).unwrap().kind {
            gc_core::LayerKind::Image(im) => (im.x, im.y),
            _ => panic!("a picture"),
        }
    };
    let (pa, pb) = (
        doc_to_screen(&h, [70.0, 90.0]),
        doc_to_screen(&h, [230.0, 90.0]),
    );
    let z = h.state().shell.tab().unwrap().view.zoom;
    let selected = |h: &Harness<'static, GlitchApp>| h.state().shell.tab().unwrap().selected;
    assert_eq!(selected(&h), Some(b));
    click(&mut h, pa);
    assert_eq!(selected(&h), Some(a), "a click picks");
    // Pressed on the other one: it is picked and dragged at once.
    drag(&mut h, pb, pb + egui::vec2(0.0, 40.0 * z));
    assert_eq!(selected(&h), Some(b));
    assert_eq!(at(&h, b), (200, 100));
    // Shift: along the longer way only.
    let pb = pb + egui::vec2(0.0, 40.0 * z);
    drag_with_key(
        &mut h,
        Modifiers::SHIFT,
        pb,
        pb + egui::vec2(30.0 * z, 8.0 * z),
    );
    assert_eq!(at(&h, b), (230, 100));
    // Alt: a copy, one step.
    let n = h.state().shell.tab().unwrap().history.labels().len();
    let layers = h.state().shell.tab().unwrap().doc.layers.len();
    drag_mod(&mut h, Modifiers::ALT, pa, pa + egui::vec2(0.0, 80.0 * z));
    let t = h.state().shell.tab().unwrap();
    assert_eq!(t.doc.layers.len(), layers + 1);
    assert_eq!(t.history.labels().len(), n + 1);
    let copy = t.selected.unwrap();
    assert_eq!((at(&h, a), at(&h, copy)), ((40, 60), (40, 140)));
    // Ctrl with the brush in hand: the Move tool for the time of the drag.
    h.state_mut().shell.tool = Tool::Paint;
    let from = doc_to_screen(&h, [70.0, 170.0]);
    let to = from + egui::vec2(20.0 * z, 0.0);
    hold_drag(&mut h, PointerButton::Primary, Modifiers::COMMAND, from, to);
    snap(&mut h, "75-ctrl-move");
    let_go(&mut h, PointerButton::Primary, to);
    assert_eq!(at(&h, copy), (60, 140));
    assert_eq!(h.state().shell.tool, Tool::Paint);
}

/// Dragging inside a selection moves its outline; the arrows too; Shift makes a square, Alt
/// goes from the centre.
#[test]
fn marquee_like_in_photoshop() {
    use egui::{Key, Modifiers};
    use gc_app::Tool;
    let mut h = harness();
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    let c = canvas_rect(&h).center();
    let z = h.state().shell.tab().unwrap().view.zoom;
    h.state_mut().shell.tool = Tool::RectSelect;
    let bounds = |h: &Harness<'static, GlitchApp>| {
        h.state().shell.tab().unwrap().selection_bounds().unwrap()
    };
    drag_with_key(&mut h, Modifiers::SHIFT, c, c + egui::vec2(80.0, 30.0));
    let (x, y, w, hh) = bounds(&h);
    assert!(
        w.abs_diff(hh) <= 1 && (w as f32 - 80.0 / z).abs() < 3.0,
        "{w}×{hh}"
    );
    // Inside it: the outline goes along, the size stays.
    drag(
        &mut h,
        c + egui::vec2(20.0, 20.0),
        c + egui::vec2(20.0 - 50.0, 20.0 + 25.0),
    );
    let (x1, y1, w1, h1) = bounds(&h);
    assert_eq!((w1, h1), (w, hh));
    assert!(
        (x as f32 - x1 as f32 - 50.0 / z).abs() < 2.0
            && (y1 as f32 - y as f32 - 25.0 / z).abs() < 2.0
    );
    h.key_press(Key::ArrowRight);
    h.run_steps(2);
    assert_eq!(bounds(&h).0, x1 + 1);
    undo_key(&mut h);
    assert_eq!(bounds(&h).0, x1);
    undo_key(&mut h);
    assert_eq!(bounds(&h).0, x);
    // From the centre: as far on the other side.
    h.state_mut().shell.deselect();
    drag_with_key(&mut h, Modifiers::ALT, c, c + egui::vec2(60.0, 40.0));
    let (_, _, w, hh) = bounds(&h);
    assert!(
        (w as f32 - 120.0 / z).abs() < 3.0 && (hh as f32 - 80.0 / z).abs() < 3.0,
        "{w}×{hh}"
    );
}

/// Zoom: dragging right zooms in around the press; Ctrl + Space borrows the tool.
#[test]
fn zoom_by_dragging() {
    use egui::{Modifiers, PointerButton};
    use gc_app::Tool;
    let mut h = harness();
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    let c = canvas_rect(&h).center() + egui::vec2(50.0, 20.0);
    let zoom = |h: &Harness<'static, GlitchApp>| h.state().shell.tab().unwrap().view.zoom;
    h.state_mut().shell.tool = Tool::Zoom;
    let z = zoom(&h);
    let p =
        h.state()
            .shell
            .tab()
            .unwrap()
            .view
            .to_image(c, canvas_rect(&h), egui::vec2(480.0, 320.0));
    drag(&mut h, c, c + egui::vec2(110.0, 0.0));
    assert!(
        (zoom(&h) / z - std::f32::consts::E).abs() < 0.2,
        "{}",
        zoom(&h) / z
    );
    let q =
        h.state()
            .shell
            .tab()
            .unwrap()
            .view
            .to_image(c, canvas_rect(&h), egui::vec2(480.0, 320.0));
    assert!((p - q).length() < 1.0, "{p:?} {q:?}");
    drag(&mut h, c, c - egui::vec2(110.0, 0.0));
    assert!((zoom(&h) / z - 1.0).abs() < 0.1);
    // Ctrl + Space with the brush: nothing is painted.
    let layers = h.state().shell.tab().unwrap().doc.layers.len();
    h.state_mut().shell.tool = Tool::Paint;
    h.key_down_modifiers(Modifiers::COMMAND, egui::Key::Space);
    hold_drag(
        &mut h,
        PointerButton::Primary,
        Modifiers::COMMAND,
        c,
        c + egui::vec2(60.0, 0.0),
    );
    let_go(&mut h, PointerButton::Primary, c);
    h.key_up_modifiers(Modifiers::NONE, egui::Key::Space);
    h.run_steps(2);
    assert!(zoom(&h) > z * 1.3);
    assert_eq!(h.state().shell.tab().unwrap().doc.layers.len(), layers);
}

fn right_click(h: &mut Harness<'static, GlitchApp>, at: egui::Pos2) {
    h.event(egui::Event::PointerMoved(at));
    h.run_steps(1);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        h.run_steps(1);
    }
    h.run_steps(2);
}

/// The bars are hidden with a right click, come back from the "Window" menu, are dragged over
/// the canvas and back to an edge.
#[test]
fn bars_hide_pin_and_come_back() {
    use egui_kittest::kittest::Queryable;
    use gc_app::ui::panels::{Bar, Place};
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    let bar = |h: &Harness<'static, GlitchApp>, b| *h.state().shell.prefs.bars.at(b);
    // A right click on the options bar.
    right_click(&mut h, egui::pos2(900.0, 52.0));
    snap(&mut h, "80-bar-menu");
    h.get_by_label_contains("Hide “Tool options”").click();
    h.run_steps(3);
    assert!(!bar(&h, Bar::Options).shown);
    assert!(h.query_by_label_contains("Fit on screen").is_none());
    let said = h.state().shell.message.as_ref().unwrap().text.clone();
    assert!(said.contains("Tool options"), "{said}");
    // Back from the "Window" menu.
    h.get_by_label("Window").click();
    h.run_steps(3);
    snap(&mut h, "81-window-menu");
    h.get_by_label("Tool options").click();
    h.run_steps(3);
    assert!(bar(&h, Bar::Options).shown);
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    // The tools: torn off by the grip and left over the canvas.
    let grip = h.get_by_label_contains("panel-tools").rect().center();
    let to = canvas_rect(&h).left_top() + egui::vec2(160.0, 60.0);
    drag(&mut h, grip, to);
    h.run_steps(3);
    assert_eq!(bar(&h, Bar::Tools).place, Place::Over);
    settle(&mut h);
    snap(&mut h, "82-tools-over");
    // Its buttons work there and nothing reaches the canvas below.
    let layers = h.state().shell.tab().unwrap().doc.layers.len();
    h.state_mut().shell.tool = gc_app::Tool::Paint;
    h.run_steps(2);
    let crop = h.get_by_label(gc_app::ui::icons::CROP).rect().center();
    assert!(canvas_rect(&h).contains(crop));
    click(&mut h, crop);
    assert_eq!(h.state().shell.tool, gc_app::Tool::Crop);
    assert_eq!(h.state().shell.tab().unwrap().doc.layers.len(), layers);
    h.state_mut().shell.tool = gc_app::Tool::Move;
    h.run_steps(2);
    // To the right edge, then to the left one from the menu.
    let grip = h.get_by_label_contains("panel-tools").rect().center();
    drag(&mut h, grip, egui::pos2(1425.0, 400.0));
    h.run_steps(2);
    assert_eq!(bar(&h, Bar::Tools).place, Place::Right);
    snap(&mut h, "83-tools-right");
    let grip = h.get_by_label_contains("panel-tools").rect().center();
    right_click(&mut h, grip);
    h.get_by_label_contains("On the left").click();
    h.run_steps(3);
    assert_eq!(bar(&h, Bar::Tools).place, Place::Left);
    // A right click on a tool: its group and the panel's own items.
    let crop = h.get_by_label(gc_app::ui::icons::CROP).rect().center();
    right_click(&mut h, crop);
    snap(&mut h, "84-tool-flyout");
    h.get_by_label_contains("Hide “Tools”").click();
    h.run_steps(3);
    assert!(!bar(&h, Bar::Tools).shown);
    // The status bar.
    right_click(&mut h, egui::pos2(700.0, 878.0));
    h.get_by_label_contains("Hide “Status bar”").click();
    h.run_steps(3);
    assert!(!bar(&h, Bar::Status).shown);
    settle(&mut h);
    snap(&mut h, "85-bars-hidden");
    // Resetting the layout brings everything back.
    h.state_mut().shell.workspace = Some(gc_app::ui::Workspace::Standard);
    h.run_steps(3);
    assert_eq!(h.state().shell.prefs.bars, Default::default());
}

/// Dock panels: pinned over the canvas and put back from the tab's right-click menu, hidden
/// there or by a right click on the panel itself.
#[test]
fn panels_pin_over_the_canvas_and_hide() {
    use egui_kittest::kittest::Queryable;
    use gc_app::ui::{Panel, panels};
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    let tab = |h: &Harness<'static, GlitchApp>, name: &str| {
        h.get_all_by_label(name)
            .map(|n| n.rect())
            .rfind(|r| r.height() < 40.0)
            .unwrap()
            .center()
    };
    let at = tab(&h, "Layers");
    right_click(&mut h, at);
    snap(&mut h, "86-panel-menu");
    h.get_by_label_contains("Pin over the canvas").click();
    h.run_steps(4);
    assert!(panels::is_floating(&h.state().dock, Panel::Layers));
    settle(&mut h);
    snap(&mut h, "87-layers-over");
    let r = panels::windows(&h.state().dock, &h.ctx)[0].1;
    assert!(canvas_rect(&h).expand(2.0).contains_rect(r), "{r:?}");
    // Moved by its tab strip; hidden and shown again — in the same place.
    let strip = egui::pos2(r.center().x + 20.0, r.top() + 14.0);
    drag(&mut h, strip, strip + egui::vec2(-300.0, 120.0));
    h.run_steps(2);
    let moved = panels::windows(&h.state().dock, &h.ctx)[0].1;
    assert!(
        (moved.min - r.min - egui::vec2(-300.0, 120.0)).length() < 12.0,
        "{moved:?}"
    );
    let at = tab(&h, "Layers");
    right_click(&mut h, at);
    h.get_by_label_contains("Hide “Layers”").click();
    h.run_steps(3);
    assert!(!h.state().shell.open_panels.contains(&Panel::Layers));
    h.state_mut().shell.toggle_panel = Some(Panel::Layers);
    h.run_steps(4);
    assert!(panels::is_floating(&h.state().dock, Panel::Layers));
    let back = panels::windows(&h.state().dock, &h.ctx)[0].1;
    assert!((back.min - moved.min).length() < 2.0, "{back:?} {moved:?}");
    // Back among the panels.
    let at = tab(&h, "Layers");
    right_click(&mut h, at);
    h.get_by_label_contains("Put back").click();
    h.run_steps(3);
    assert!(!panels::is_floating(&h.state().dock, Panel::Layers));
    // The empty place of a panel.
    let at = tab(&h, "History");
    click(&mut h, at);
    h.run_steps(2);
    right_click(&mut h, at + egui::vec2(0.0, 230.0));
    snap(&mut h, "88-panel-body-menu");
    h.get_by_label_contains("Hide “History”").click();
    h.run_steps(3);
    assert!(!h.state().shell.open_panels.contains(&Panel::History));
    // A tab dragged onto the canvas is pinned there.
    let at = tab(&h, "Layers");
    let c = canvas_rect(&h).center();
    drag(&mut h, at, c);
    h.run_steps(4);
    assert!(panels::is_floating(&h.state().dock, Panel::Layers));
    settle(&mut h);
    snap(&mut h, "89-dropped-on-canvas");
    let mut tabs: Vec<Panel> = h.state().dock.iter_all_tabs().map(|(_, p)| *p).collect();
    tabs.sort_by_key(|p| *p as u8);
    assert_eq!(tabs, [Panel::Canvas, Panel::Inspector, Panel::Layers]);
}

/// Tab leaves only the canvas, Shift+Tab — with the bars, ` — the panel under the pointer.
#[test]
fn only_the_canvas() {
    use egui::{Key, Modifiers};
    use gc_app::ui::{Panel, panels::Solo};
    let mut h = harness();
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    let usual = canvas_rect(&h);
    h.key_press(Key::Tab);
    h.run_steps(3);
    let solo = |h: &Harness<'static, GlitchApp>| h.state().shell.solo;
    assert_eq!(
        solo(&h),
        Some(Solo {
            panel: Panel::Canvas,
            bars: false
        })
    );
    assert!(canvas_rect(&h).width() > 1400.0);
    settle(&mut h);
    snap(&mut h, "90-only-canvas");
    h.key_press(Key::Tab);
    h.run_steps(3);
    assert_eq!(solo(&h), None);
    assert_eq!(canvas_rect(&h), usual);
    h.key_press_modifiers(Modifiers::SHIFT, Key::Tab);
    h.run_steps(3);
    assert!(solo(&h).unwrap().bars);
    h.key_press_modifiers(Modifiers::SHIFT, Key::Tab);
    h.run_steps(2);
    // The Inspector in all the room.
    h.event(egui::Event::PointerMoved(egui::pos2(1240.0, 300.0)));
    h.run_steps(1);
    h.key_press(Key::Backtick);
    h.run_steps(3);
    assert_eq!(solo(&h).unwrap().panel, Panel::Inspector);
    snap(&mut h, "91-only-inspector");
    h.key_press(Key::Backtick);
    h.run_steps(2);
    assert_eq!(solo(&h), None);
}

/// Small windows: the tools take more columns and stay above the status bar, nothing on the
/// options bar covers anything else, in both languages.
#[test]
fn small_windows() {
    use egui_kittest::kittest::Queryable;
    use gc_app::Tool;
    for (w, height) in [(1280.0, 720.0), (1000.0, 620.0), (820.0, 520.0)] {
        let mut h = harness_sized(None, 0.25, egui::vec2(w, height));
        h.state_mut().shell.add_tab(sample_tab());
        for lang in [Lang::Uk, Lang::En] {
            h.state_mut().shell.set_lang(lang);
            for tool in Tool::ALL {
                h.state_mut().shell.tool = tool;
                h.run_steps(4);
                if [Tool::Move, Tool::Pen, Tool::Liquify].contains(&tool) && lang == Lang::Uk {
                    settle(&mut h);
                    snap(&mut h, &format!("92-small-{w}-{tool:?}"));
                }
                // Buttons on the options bar.
                let mut on_bar: Vec<egui::Rect> = h
                    .get_all_by_role(egui::accesskit::Role::Button)
                    .map(|n| n.rect())
                    .filter(|r| r.center().y > 42.0 && r.center().y < 64.0)
                    .collect();
                on_bar.sort_by(|a, b| a.left().total_cmp(&b.left()));
                let right = h.get_by_label_contains(gc_app::ui::icons::LIBRARY).rect();
                assert!(right.right() < w, "{right:?}");
                // (options that are scrolled reach under it, cut off)
                let id = egui::Id::unique("options-widths");
                let widths: [f32; 5] = h.ctx.data(|d| d.get_temp(id)).unwrap();
                if widths[0] + widths[4] > w - 40.0 {
                    continue;
                }
                for r in on_bar {
                    let over = r.intersect(right);
                    assert!(
                        r == right || r.right() > right.right() || over.width() < 6.0,
                        "{tool:?} {lang:?} {w}: {r:?} {right:?}"
                    );
                }
            }
        }
        let front = h.state().shell.tr("color-current");
        let swap = h.get_by_label(&front).rect();
        assert!(swap.bottom() < height - 30.0, "{swap:?}");
    }
}

/// Pictures of the windows this release changed, in Ukrainian; the shortcuts fit the window.
#[test]
fn ukrainian_look_of_the_new_controls() {
    use egui_kittest::kittest::Queryable;
    use gc_app::ui::panels::{Bar, Place};
    use gc_app::{Tool, ui::Panel};
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::Uk);
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    h.state_mut().shell.show_shortcuts = true;
    h.run_steps(4);
    snap(&mut h, "95-shortcuts-uk");
    // Taller than this window, so it scrolls: the title stays in sight.
    let title = h.state().shell.tr("help-shortcuts");
    let screen = h.ctx.content_rect();
    let top = h
        .get_all_by_label(&title)
        .map(|n| n.rect())
        .collect::<Vec<_>>();
    assert!(top.iter().any(|r| screen.contains_rect(*r)), "{top:?}");
    h.state_mut().shell.show_shortcuts = false;
    let bars = &mut h.state_mut().shell.prefs.bars;
    bars.at_mut(Bar::Options).place = Place::Over;
    bars.at_mut(Bar::Options).pos = [120.0, 110.0];
    bars.at_mut(Bar::Tools).place = Place::Over;
    bars.at_mut(Bar::Tools).pos = [70.0, 170.0];
    bars.two_columns = true;
    h.state_mut().shell.pin_panel = Some(Panel::Layers);
    h.state_mut().shell.tool = Tool::Dodge;
    h.run_steps(4);
    settle(&mut h);
    snap(&mut h, "96-all-over-uk");
    // The bar over the canvas is as wide as its contents.
    let end = |h: &Harness<'static, GlitchApp>| {
        let all = h.get_all_by_label(gc_app::ui::icons::SEARCH);
        let bar = |r: &egui::Rect| (110.0..145.0).contains(&r.center().y);
        all.map(|n| n.rect()).find(bar).expect("the bar").right()
    };
    let dodge = end(&h);
    h.state_mut().shell.tool = Tool::Hand;
    h.run_steps(4);
    let hand = end(&h);
    assert!(hand + 200.0 < dodge, "{hand} {dodge}");
    snap(&mut h, "98-short-options-uk");
    h.state_mut().shell.tool = Tool::Dodge;
    h.run_steps(4);
    let r = canvas_rect(&h);
    right_click(&mut h, r.center() + egui::vec2(-100.0, 60.0));
    snap(&mut h, "97-brush-menu-uk");
}

/// The picture follows the strokes that change pixels while the button is down (every move
/// used to cancel the render), and paint is not shown twice in a pause.
#[test]
fn the_picture_follows_a_stroke() {
    use egui::{Event, Modifiers, PointerButton, vec2};
    use gc_app::Tool;
    let mut h = harness();
    // Large enough for a render to take several moves of the mouse.
    h.state_mut().shell.add_tab(sample_tab_sized(1920, 1280));
    settle(&mut h);
    let c = canvas_rect(&h).center();
    let shown = |h: &Harness<'static, GlitchApp>| {
        let s = &h.state().shell;
        s.renders[&s.tab().unwrap().uid].shown_generation
    };
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    for tool in [Tool::Dodge, Tool::Liquify, Tool::Move] {
        h.state_mut().shell.tool = tool;
        if tool == Tool::Move {
            let t = h.state_mut().shell.tab_mut().unwrap();
            t.background_to_layer("photo").expect("a layer");
            settle(&mut h);
        }
        h.event(Event::PointerMoved(c));
        h.run_steps(1);
        h.event(button(c, true));
        h.run_steps(1);
        let start = shown(&h);
        let mut fresh = 0;
        for i in 0..300 {
            let a = i as f32 * 0.2;
            h.event(Event::PointerMoved(c + vec2(a.cos(), a.sin()) * 60.0));
            let was = shown(&h);
            h.run_steps(1);
            fresh += (shown(&h) != was) as u32;
            if fresh == 2 {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(shown(&h) > start && fresh == 2, "{tool:?}: {fresh}");
        h.event(button(c, false));
        settle(&mut h);
        let t = h.state().shell.tab().unwrap();
        assert_eq!(shown(&h), t.generation, "{tool:?}: the last state");
    }
    // Soft half-transparent paint, a pause: the overlay gives way to the render.
    let s = &mut h.state_mut().shell;
    s.tool = Tool::Paint;
    (s.paint_brush.opacity, s.paint_brush.hardness) = (0.5, 0.0);
    h.event(Event::PointerMoved(c));
    h.run_steps(1);
    h.event(button(c, true));
    h.run_steps(1);
    h.event(Event::PointerMoved(c + vec2(80.0, 0.0)));
    h.run_steps(1);
    let tiles = |h: &mut Harness<'static, GlitchApp>| {
        let t = h.state_mut().shell.tab_mut().unwrap();
        t.paint_overlay_mut().expect("painting").tiles.len()
    };
    assert!(tiles(&mut h) > 0);
    settle(&mut h);
    assert_eq!(tiles(&mut h), 0, "the render has the paint");
    h.event(Event::PointerMoved(c + vec2(120.0, 0.0)));
    h.run_steps(1);
    assert!(tiles(&mut h) > 0, "the stroke goes on");
    h.event(button(c + vec2(120.0, 0.0), false));
    settle(&mut h);
    assert_eq!(
        h.state()
            .shell
            .tab()
            .unwrap()
            .history
            .labels()
            .last()
            .unwrap(),
        "Paint"
    );
}

/// Frames are rare on a heavy picture: everything the mouse did between two of them counts —
/// a whole click, a curve, the end of a stroke let go in the same frame.
#[test]
fn strokes_keep_what_happened_between_frames() {
    use egui::{Event, Modifiers, PointerButton, vec2};
    use gc_app::Tool;
    let mut h = harness();
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    let c = canvas_rect(&h).center();
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let steps =
        |h: &Harness<'static, GlitchApp>| h.state().shell.tab().unwrap().history.labels().len();
    let photo = |h: &Harness<'static, GlitchApp>| h.state().shell.tab().unwrap().doc.source.clone();
    h.state_mut().shell.tool = Tool::Dodge;
    h.state_mut().shell.tone.size = 30.0;
    h.event(Event::PointerMoved(c));
    h.run_steps(2);
    // A click in one frame.
    let (n, before) = (steps(&h), photo(&h));
    h.input_mut()
        .events
        .extend([button(c, true), button(c, false)]);
    h.run_steps(2);
    assert_eq!(steps(&h), n + 1);
    assert!(*photo(&h) != *before);
    // Round and out in one frame, let go at the end: the far end of the loop is painted.
    let z = h.state().shell.tab().unwrap().view.zoom;
    let r = {
        let t = h.state().shell.tab().unwrap();
        let size = vec2(t.doc.width as f32, t.doc.height as f32);
        t.view.image_rect(canvas_rect(&h), size)
    };
    let at = |p: egui::Pos2| {
        let q = (p - r.min) / z;
        (q.x as u32, q.y as u32)
    };
    let before = photo(&h);
    let far = [
        c + vec2(0.0, -120.0),
        c + vec2(150.0, -120.0),
        c + vec2(150.0, 0.0),
    ];
    let mut events = vec![button(c, true)];
    events.extend(far.map(Event::PointerMoved));
    events.push(button(far[2], false));
    h.input_mut().events.extend(events);
    h.run_steps(2);
    assert_eq!(steps(&h), n + 2);
    let after = photo(&h);
    for p in far {
        let (x, y) = at(p);
        assert_ne!(before.get_pixel(x, y), after.get_pixel(x, y), "{p:?}");
    }
    let (x, y) = at(c + vec2(75.0, -60.0));
    assert_eq!(before.get_pixel(x, y), after.get_pixel(x, y), "not across");
    // Held still, the picture is not rendered over and over.
    h.event(button(c, true));
    h.run_steps(1);
    settle(&mut h);
    let g = h.state().shell.tab().unwrap().generation;
    h.run_steps(5);
    assert_eq!(h.state().shell.tab().unwrap().generation, g);
    h.event(button(c, false));
    h.run_steps(2);
}

/// A big picture is resampled on another thread: the box never waits for it, and Enter, Esc and
/// a plain move are as exact as with a small one.
#[test]
fn free_transform_of_a_big_picture_does_not_hold_the_mouse() {
    use egui::{Event, Key, Modifiers, PointerButton, vec2};
    use gc_core::{ImageLayer, LayerKind};
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab_sized(1920, 1280));
    settle(&mut h);
    let t = h.state_mut().shell.tab_mut().unwrap();
    t.background_to_layer("photo").expect("a layer");
    t.view.zoom = 0.25;
    t.view.fitted_to = None;
    t.view.fit_pending = false;
    settle(&mut h);
    fn picture(h: &Harness<'static, GlitchApp>) -> ImageLayer {
        let t = h.state().shell.tab().unwrap();
        match &t.doc.layers[0].kind {
            LayerKind::Image(im) => im.clone(),
            _ => panic!("an image layer"),
        }
    }
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let photo = picture(&h);
    let steps = h.state().shell.tab().unwrap().history.position();

    // Moved inside the box, by a part of a pixel too: whole pixels, and the same ones.
    h.key_press_modifiers(Modifiers::COMMAND, Key::T);
    h.run_steps(2);
    let c = canvas_rect(&h).center();
    drag(&mut h, c, c + vec2(20.1, 10.3));
    h.key_press(Key::Enter);
    h.run_steps(2);
    let moved = picture(&h);
    assert!(gc_core::Shared::ptr_eq(&photo.image, &moved.image));
    assert!(moved.x > 60 && moved.y > 30, "{},{}", moved.x, moved.y);
    assert_eq!(h.state().shell.tab().unwrap().history.position(), steps + 1);

    // Turned: the box follows every move, whether or not the picture is ready.
    h.key_press_modifiers(Modifiers::COMMAND, Key::T);
    h.run_steps(2);
    let beside = doc_to_screen(&h, [2200.0, 300.0]);
    h.event(Event::PointerMoved(beside));
    h.event(button(beside, true));
    h.run_steps(1);
    let angle =
        |h: &Harness<'static, GlitchApp>| h.state().shell.xform.as_ref().unwrap().frame.angle;
    let mut last = angle(&h);
    for i in 1..=8 {
        h.event(Event::PointerMoved(beside + vec2(0.0, 12.0 * i as f32)));
        h.run_steps(1);
        assert!(angle(&h) > last, "the box stands still at move {i}");
        last = angle(&h);
    }
    // Without letting go the picture catches up.
    let t0 = std::time::Instant::now();
    while gc_core::Shared::ptr_eq(&picture(&h).image, &moved.image) {
        assert!(t0.elapsed().as_secs() < 30, "the picture never turned");
        std::thread::sleep(Duration::from_millis(5));
        h.run_steps(1);
    }
    h.event(button(beside + vec2(0.0, 96.0), false));
    h.run_steps(1);
    let x = h.state().shell.xform.as_ref().unwrap();
    let from = gc_core::free::Frame::from_corners(moved.corners());
    let mut layer = h.state().shell.tab().unwrap().doc.layers[0].clone();
    layer.kind = LayerKind::Image(moved.clone());
    let exact = gc_core::free::transform_layer(&layer, &from, &x.frame);
    // Enter at once: the last box, not the last one that happened to be ready.
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert!(h.state().shell.xform.is_none());
    let t = h.state().shell.tab().unwrap();
    assert!(t.doc.layers[0] == exact, "not what the box showed");
    assert_eq!(t.history.position(), steps + 2);

    // Esc while a picture is being computed: it stays away.
    let turned = picture(&h);
    h.key_press_modifiers(Modifiers::COMMAND, Key::T);
    h.run_steps(2);
    let beside = doc_to_screen(&h, [2300.0, 200.0]);
    drag(&mut h, beside, beside + vec2(0.0, 60.0));
    h.key_press(Key::Escape);
    h.run_steps(1);
    std::thread::sleep(Duration::from_millis(400));
    settle(&mut h);
    let now = picture(&h);
    assert!(gc_core::Shared::ptr_eq(&now.image, &turned.image));
    assert_eq!((now.x, now.y), (turned.x, turned.y));
    assert_eq!(h.state().shell.tab().unwrap().history.position(), steps + 2);
}

/// A document with one effect, selected.
fn effect_tab(algo: &str) -> DocTab {
    let mut t = sample_tab();
    t.selected = Some(t.add_effect(algo));
    t
}

/// Any number can be typed into an effect setting: below zero, between the steps of the
/// slider and past its ends; one history step each.
#[test]
fn effect_settings_take_any_typed_number() {
    use egui::{Event, Key, Modifiers};
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(effect_tab("hex-mosaic"));
    settle(&mut h);
    let at = |h: &Harness<'static, GlitchApp>, id: &str| {
        let t = h.state().shell.tab().unwrap();
        let gc_core::LayerKind::Effect(e) = &t.doc.find(t.selected.unwrap()).unwrap().kind else {
            panic!("effect")
        };
        e.params.num(id)
    };
    let inspector = egui::pos2(1300.0, 400.0);
    for (row, id, before, typed, want) in [
        ("Cell Size", "cellSize", 16.0, "250.5", 250.5),
        ("Cell Gap", "gap", 0.0, "-3,25", -3.25),
        ("Angle", "angle", 0.0, "-45", -45.0),
    ] {
        scroll_to(&mut h, row, inspector, 500.0);
        let steps = h.state().shell.tab().unwrap().history.position();
        spin(&h, row, before).click();
        h.run_steps(1);
        h.key_press_modifiers(Modifiers::COMMAND, Key::A);
        // Letter by letter, as typed by hand.
        for c in typed.chars() {
            h.event(Event::Text(c.to_string()));
            h.run_steps(1);
        }
        h.key_press(Key::Enter);
        settle(&mut h);
        assert_eq!(at(&h, id), want, "{row}");
        let now = h.state().shell.tab().unwrap().history.position();
        assert_eq!(now, steps + 1, "{row}: history steps");
        // It stays there while nobody touches it.
        h.run_steps(3);
        assert_eq!(at(&h, id), want, "{row}");
    }
    snap(&mut h, "99-typed-numbers");
}

/// Lists of palettes and of named colours show the colours next to the names.
#[test]
fn lists_show_their_colours() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(effect_tab("thermal"));
    settle(&mut h);
    let inspector = egui::pos2(1300.0, 400.0);
    scroll_to(&mut h, "Heat Palette", inspector, 500.0);
    h.get_by_label("Heat Palette");
    let list = |h: &Harness<'static, GlitchApp>, value: &str| {
        h.query_all_by_role(egui::accesskit::Role::ComboBox)
            .find(|n| {
                use egui_kittest::kittest::NodeT;
                n.accesskit_node().value().as_deref() == Some(value)
            })
            .unwrap_or_else(|| panic!("no list showing {value}"))
            .rect()
            .center()
    };
    let at = list(&h, "Iron");
    click(&mut h, at);
    h.run_steps(3);
    snap(&mut h, "100-named-colours");
    h.get_by_label("Rainbow").click();
    settle(&mut h);
    let t = h.state().shell.tab().unwrap();
    let gc_core::LayerKind::Effect(e) = &t.doc.find(t.selected.unwrap()).unwrap().kind else {
        panic!("effect")
    };
    assert_eq!(e.params.text("heat"), "rainbow");
    let name = e.palette.name.clone();

    // The palettes of an effect that uses one.
    h.state_mut().shell.add_tab(effect_tab("floyd-steinberg"));
    settle(&mut h);
    let at = list(&h, &name);
    click(&mut h, at);
    h.run_steps(3);
    snap(&mut h, "101-palette-list");
    let other = gc_palette::builtin()
        .iter()
        .find(|p| p.name != name)
        .unwrap();
    h.get_by_label(&other.name).click();
    settle(&mut h);
    let t = h.state().shell.tab().unwrap();
    let gc_core::LayerKind::Effect(e) = &t.doc.find(t.selected.unwrap()).unwrap().kind else {
        panic!("effect")
    };
    assert_eq!(e.palette.name, other.name);
}

/// A value between two keys has a long tail: the field shows it short, clear of the key
/// button, and a click into the field and out of it changes nothing.
#[test]
fn a_number_between_keys_fits_its_field() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    let mut t = effect_tab("embers");
    let id = t.selected.unwrap();
    if let gc_core::LayerKind::Effect(e) = &mut t.doc.find_mut(id).unwrap().kind {
        let keys = [(0.0, 60.0), (0.45, 420.0), (1.0, 60.0)];
        let keys = keys.iter().map(|k| gc_core::Key::new(k.0, k.1)).collect();
        e.motion.tracks.push(gc_core::Track::new("amount", keys));
    }
    let mut a = t.doc.anim;
    a.duration = 4.0;
    t.set_animation(a);
    t.changed();
    h.state_mut().shell.add_tab(t);
    h.state_mut().shell.with_tab(|t| {
        t.anim.pause();
        t.seek_anim(40);
    });
    settle(&mut h);
    let track = |h: &Harness<'static, GlitchApp>| {
        let t = h.state().shell.tab().unwrap();
        let gc_core::LayerKind::Effect(e) = &t.doc.find(id).unwrap().kind else {
            panic!("effect")
        };
        e.motion.tracks[0].clone()
    };
    let shown = track(&h).value(40.0 / 96.0).unwrap();
    assert!(
        (shown - 393.3333).abs() < 0.01 && shown.fract() != 0.0,
        "{shown}"
    );
    let row = h.get_by_label("Amount").rect();
    let field = h
        .query_all_by_role(egui::accesskit::Role::SpinButton)
        .map(|n| n.rect())
        .find(|r| (r.center().y - row.center().y).abs() < 6.0)
        .unwrap();
    let keys = h
        .get_all_by_label("Add a key on this frame (the parameter starts to animate)")
        .chain(h.query_all_by_label("Add a key on this frame"))
        .map(|n| n.rect())
        .find(|r| (r.center().y - row.center().y).abs() < 6.0)
        .expect("the key button of the row");
    assert!(field.right() <= keys.left(), "{field:?} {keys:?}");
    snap(&mut h, "102-number-between-keys");
    let (before, steps) = (track(&h), h.state().shell.tab().unwrap().history.position());
    click(&mut h, field.center());
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert_eq!(track(&h), before);
    assert_eq!(h.state().shell.tab().unwrap().history.position(), steps);
}
