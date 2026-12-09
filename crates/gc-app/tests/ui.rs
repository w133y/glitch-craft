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
    harness_dt(gpu, 0.25)
}

/// `step_dt` — скільки секунд «минає» за кадр (для подвійного кліку потрібен малий).
fn harness_dt(gpu: Option<Arc<gc_gpu::Gpu>>, step_dt: f32) -> Harness<'static, GlitchApp> {
    Harness::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .with_step_dt(step_dt)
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
    // Мініатюри: кадри запитують, потік рахує, наступні кадри завантажують текстури.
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

/// Прокручувати панель під `at`, доки вузол із підписом не стане видно (низ ≤ `max_y`).
fn scroll_to(h: &mut Harness<'static, GlitchApp>, label: &str, at: egui::Pos2, max_y: f32) {
    use egui_kittest::kittest::Queryable;
    for _ in 0..30 {
        if h.get_by_label(label).rect().bottom() <= max_y {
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

#[test]
fn effects_gallery_and_area_effect() {
    use gc_app::selection::{Selection, Shape};
    let mut h = harness();
    let mut tab = sample_tab();
    // Ефект лише в овальній області + активне прямокутне виділення («мурахи»).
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
    // Esc закриває шухляду. Кисть: червоним — де ефект прихований маскою.
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    assert!(!h.state().shell.library_open);
    h.state_mut().shell.tool = gc_app::Tool::Brush;
    h.run_steps(3);
    snap(&mut h, "07-mask-overlay");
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
    // Прямокутне виділення мишею → клік по ефекту створює шар з маскою.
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
    // Кисть: мазок поза виділенням відкриває ефект і там — один крок історії.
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
    // Кути кліками, один гладкий вузол перетягуванням, Backspace прибирає зайву точку.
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
    assert_eq!(h.state().shell.pen.as_ref().unwrap().nodes.len(), 4);
    // Delete з чернеткою прибирає точку, а не шар.
    let layers = h.state().shell.tab().unwrap().doc.layers.len();
    h.key_press(egui::Key::Delete);
    h.run_steps(1);
    assert_eq!(h.state().shell.pen.as_ref().unwrap().nodes.len(), 3);
    // Клік у перший вузол замикає контур у виділення.
    click(&mut h, c + egui::vec2(-120.0, 90.0));
    assert!(h.state().shell.pen.is_none());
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
    // Ефект лягає лише всередину контуру.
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

/// Тестове відео 320×240, 10 кадрів/с, 3 с, зі звуком (або `None` без FFmpeg).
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

/// Крутити кадри, доки умова не справдиться.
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

    // Кадр 10: джерело документа = 10-й кадр файлу, без позначки «змінено» від кадру.
    h.state_mut()
        .shell
        .with_tab(|t| t.video.as_mut().unwrap().seek(10));
    assert!(run_until(&mut h, 20, |a| video(a).frame == 10));
    let want = gc_video::reader::read_frame(&tools, &path, &info, 10).unwrap();
    assert!(h.state().shell.tab().unwrap().doc.source == want.into());

    // Клавіші: → +1, Shift+→ +10, I / O — обрізка.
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

    // Пробіл — відтворення; кадри йдуть у межах обрізки (з повтором).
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
    // Примірка ефекту під час відтворення відео не злітає з новими кадрами.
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

    // «Кешувати»: усі 30 кадрів обрізки потрапляють у кеш.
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

    // Пошук на готовий кадр показує його одразу, і це той самий результат, що й рендер.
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

    // Зміна ефектів — інший ключ: старі кадри не показуються.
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

    // Перезаписати джерело не можна.
    h.state_mut().shell.start_export(path);
    assert!(h.state().shell.export.running.is_none());
    assert!(h.state().shell.message.as_ref().unwrap().error);
}

/// Перетягування повзунка на великому документі й відпускання: показане покоління не
/// зменшується, а перший результат після відпускання — фінальне значення.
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
    // Зменшене прев'ю мало б інший візерунок дизерингу — показується лише повна роздільність.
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
    // Перша зміна після відпускання — одразу фінальне значення (або воно вже було показане).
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

    // Примірка: документ та історія без змін, рендер — з добавкою.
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

    // Esc — скасувати.
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    assert!(h.state().shell.try_on.is_none());
    assert_eq!(h.state().shell.tab().unwrap().doc.layers, layers0);

    // Знову примірка й Enter — новий шар над вибраним; перший ефект не замінено.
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

    // Будь-яка зміна документа знімає примірку.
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
    // Розділ Інспектора «Постобробка (1)» розгорнутий, бо одна картка ввімкнена.
    let x = h.get_by_label("Постобробка (1)").rect().center().x;
    scroll_to(&mut h, "Тонування", egui::pos2(x, 450.0), 860.0);
    // Увімкнути тонування карткою.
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

/// Кожен символ перекладів є в шрифтах egui (інакше — паніка під час малювання підказки).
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
    // Значки в рядкових літералах коду інтерфейсу (не в коментарях).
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
    // Кольори з зображення → нова власна палітра, відкрита в редакторі.
    h.state_mut().shell.palette_editor.extract_n = 6;
    h.get_by_label("Кольори з зображення").click();
    h.run_steps(2);
    let s = &h.state().shell;
    assert_eq!(s.palette_editor.sel, Sel::Custom(0));
    let p = s.palettes.custom[0].palette.clone();
    assert_eq!(p.colors.len(), 6);
    assert_eq!(p.name, "З «sample»");
    // Піпетка додає колір результату.
    h.get_by_label("Піпетка").click();
    h.run_steps(1);
    assert!(h.state().shell.palette_editor.eyedropper);
    h.state_mut().shell.eyedrop([10.0, 10.0]);
    assert_eq!(h.state().shell.palettes.custom[0].palette.colors.len(), 7);
    assert!(!h.state().shell.palette_editor.eyedropper);
    // Застосувати до вибраного ефекту — один крок історії.
    h.get_by_label("Застосувати до вибраного ефекту").click();
    h.run_steps(2);
    let t = h.state().shell.tab().unwrap();
    let gc_core::LayerKind::Effect(e) = &t.doc.find(t.selected.unwrap()).unwrap().kind else {
        panic!()
    };
    assert_eq!(e.palette.name, "З «sample»");
    assert_eq!(e.palette.colors.len(), 7);
    settle(&mut h);
    snap(&mut h, "13-palettes");
}

#[test]
fn workspace_layout_toggle_and_persist() {
    use gc_app::ui::{self, Panel};
    // Серіалізація у обидва боки; зіпсоване або без полотна — відкидається.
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
    // «Вікно» → сховати Історію, показати Таймлайн; полотно лишається.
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
    // Інша розкладка: шари окремою колонкою ліворуч від полотна.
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
    // Робочі простори: «Відео» — таймлайн; «Мінімальний» — лише полотно й Інспектор.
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
    // Хрестиків на вкладках панелей немає (закриття — меню «Вікно»).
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
    // Унікальні назви: «Atkinson» є ще й у галереї ефектів.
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
    // Більше місця для шарів: без Інспектора.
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

    // Клік, Ctrl+клік — два вибрані; Ctrl+G групує їх на місці верхнього.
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

    // Перетягування мишею B на середину рядка групи — всередину, нагору.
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

    // F2 — перейменування на місці; Enter зберігає.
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

    // Замок: Ctrl+/; видалення заблокованого — пояснення в рядку стану.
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

    // Контекстне меню групи → «Ungroup».
    h.get_by_label("Group").click_secondary();
    h.run_steps(2);
    h.get_by_label_contains("Ungroup").click();
    h.run_steps(2);
    assert_eq!(
        tab(&h).layers.iter().map(|l| l.id).collect::<Vec<_>>(),
        [a, c, b]
    );
    // Ctrl+E — об'єднати з нижнім (нижній заблокований — ні); після розблокування — так.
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
    // Ctrl+Shift+E — звести все.
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::E);
    h.run_steps(2);
    assert_eq!(tab(&h).layers.len(), 1);
    // Експорт відео тепер Ctrl+Alt+E, і для фото він нічого не відкриває.
    assert!(!h.state().shell.export.open);
}

#[test]
fn image_layer_place_move_and_nudge() {
    use egui::{Key, Modifiers};
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    // Зображення-наліпка 200×120 із прозорим кругом.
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

    // «Переміщення»: перетягування мишею — один крок історії.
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
    // Стрілки: 1 px, з Shift — 10 px.
    h.key_press(Key::ArrowRight);
    h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowDown);
    h.run_steps(2);
    assert_eq!(pos(&h), ("test-sticker".into(), x + 1, y + 10));
    settle(&mut h);
    snap(&mut h, "16-image-layer");

    // Перетягування файлу — ще один шар у той самий документ, без нової вкладки;
    // з Alt — окрема вкладка.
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
    h.run_steps(2);
    snap(&mut h, "17-image-export");
    let out = out_dir().join("test-image-export.jpg");
    let _ = std::fs::remove_file(&out);
    assert!(h.state_mut().shell.export_image(&out));
    let img = image::open(&out).unwrap();
    assert_eq!((img.width(), img.height()), (480, 320));
    std::fs::remove_file(&out).ok();
}

#[test]
fn image_export_picks_size_and_frame() {
    use gc_app::image_export::ImageFormat;
    // Анімоване фото: картинка з вибраного кадру відрізняється від іншого кадру.
    let mut h = harness();
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    h.state_mut().shell.with_tab(|t| {
        t.add_effect("confetti");
    });
    h.run_steps(2);
    // Кадр у вікні — активний зараз; перемотали таймлайн — кадр іде за ним.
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
    h.run_steps(2);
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

    // Відео: кадр картинкою — саме той кадр файлу, а не показаний.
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
    // Без документа — новий документ; з документом — шар у нього.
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
    // Ручка шторки тягнеться мишею.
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
    // Повторний клік вимикає.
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
    // «🎲 Random» на панелі параметрів — новий крок історії для вибраного ефекту.
    // Кілька разів: випадкові значення не повинні давати зайвий крок «Edit» від
    // округлення слайдерів (1.7 → 1.7000000000000002).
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
    // «Випадковий стиль» у пресетах — примірка; повторний клік — інша.
    h.state_mut()
        .shell
        .open_library(gc_app::ui::library::LibTab::Presets);
    h.run_steps(2);
    h.get_by_label("🎲 Random style").click();
    h.run_steps(2);
    let first = h.state().shell.try_on.as_ref().map(|t| t.key.clone());
    assert!(first.as_deref().is_some_and(|k| k.starts_with("random/")));
    std::thread::sleep(Duration::from_millis(2));
    h.get_by_label("🎲 Random style").click();
    h.run_steps(2);
    let second = h.state().shell.try_on.as_ref().map(|t| t.key.clone());
    assert_ne!(first, second);
    settle(&mut h);
    snap(&mut h, "19-random-style");
    // Застосувати (Enter): шухляда закривається, група вибрана; в Інспекторі —
    // «Сила» і «🎲 Варіація».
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
    // «Сила» — і в контекстній панелі.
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
    // Зниклий файл — прибирається зі списку з повідомленням про помилку.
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
    // Зразок: новий документ і відкриті «Пресети».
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
    // F1 — вікно гарячих клавіш; ще раз — закрити.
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
    // Годинник harness між кадрами йде швидше за 0.3 с подвійного кліку — розширюємо вікно.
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
    // Клік — нова точка (один крок).
    let click = |h: &mut Harness<'static, GlitchApp>, p: egui::Pos2| clicks(h, p, 1);
    let s0 = steps(&h);
    click(&mut h, at(0.5, 0.75));
    h.run_steps(3);
    let c = master(&h).master;
    assert_eq!(c.0.len(), 3, "{c:?}");
    assert!((c.0[1][0] - 0.5).abs() < 0.02 && (c.0[1][1] - 0.75).abs() < 0.02);
    assert_eq!(steps(&h), s0 + 1);
    // Перетягування точки — ще один крок.
    drag(&mut h, at(0.5, 0.75), at(0.4, 0.9));
    h.run_steps(3);
    let c = master(&h).master;
    assert_eq!(c.0.len(), 3);
    assert!(
        (c.0[1][0] - 0.4).abs() < 0.02 && (c.0[1][1] - 0.9).abs() < 0.02,
        "{c:?}"
    );
    assert_eq!(steps(&h), s0 + 2);
    // Подвійний клік по точці — видалити.
    clicks(&mut h, at(0.4, 0.9), 2);
    h.run_steps(3);
    assert!(master(&h).master.is_identity(), "{:?}", master(&h).master);
    assert_eq!(steps(&h), s0 + 3);
    // Заготовка.
    h.get_by_label("Presets").click();
    h.run_steps(2);
    h.get_by_label("Cross-process").click();
    h.run_steps(3);
    assert_eq!(
        master(&h),
        gc_core::Curves::preset(gc_core::CurvePreset::CrossProcess)
    );
    assert_eq!(steps(&h), s0 + 4);
    // Канал R: видно його криву, клік додає точку саме в R.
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
    // Шар ⏵ Лінза й світло ⏵ Віньєтка — один крок, шар вибрано, розподіл є.
    // «Layer» — і меню, і розділ Інспектора; меню — найвище.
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
    // Екранні координати точки документа.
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
    // Центр: тягнемо ручку — центр зсувається, один крок «Falloff».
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
    // Ручка розміру (кут 0 — праворуч від центру): ближче — менший розмір, і кут.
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
    // Undo повертає попередній розмір.
    h.state_mut().shell.tab_mut().unwrap().undo();
    assert_eq!(falloff(&h).radius, f1.radius);
    h.state_mut().shell.tab_mut().unwrap().redo();
    settle(&mut h);
    snap(&mut h, "24-falloff-handles");
    // Кольоровий градієнт — шар із кольором за відстанню, розділ «Розподіл» відкритий.
    // «Layer» — і меню, і розділ Інспектора; меню — найвище.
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
    // Прокрутити Властивості до розділу «Розподіл» (він розгорнутий для нового шару).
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
    // Текстове поле фрази й кнопка експорту — у властивостях шару.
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
    // Фраза лягає на світлі клітинки по черзі (з пропусками).
    let letters: String = t.chars().filter(|c| !c.is_whitespace()).take(10).collect();
    assert_eq!(letters, "ГЛІТЧКРАФТ");
    let html_s = std::fs::read_to_string(&html).unwrap();
    assert!(html_s.starts_with("<!DOCTYPE html>") && html_s.contains("<span style=\"color:#"));
    std::fs::remove_file(&txt).ok();
    std::fs::remove_file(&html).ok();
    // Інший шар вибрано — експорт недоступний.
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
    // Категорії з лічильниками; «Друк» лишає лише його плитки.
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
    // Пошук: нічого не знайдено.
    h.state_mut().shell.presets_filter = "zzzz".into();
    h.run_steps(2);
    h.get_by_label("Нічого не знайдено.");
    h.state_mut().shell.presets_filter.clear();
    h.state_mut().shell.presets_cat = None;

    // Застосувати «Нуар» → «Сила» в контекстній панелі; повзунок — один крок історії.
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
    // Повзунок непрозорості в контекстній панелі — найвищий на екрані.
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
    h.get_by_label("+ Add ⏷").click();
    h.run_steps(2);
    h.get_by_label("Effect…").click();
    h.run_steps(2);
    let s = &h.state().shell;
    assert!(s.library_open);
    assert_eq!(s.library_tab, gc_app::ui::library::LibTab::Effects);
    // Вкладка «Лінзи»: клік по плитці — шар корекції з розподілом, шухляда закрита.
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
    // Ctrl+K, «noir», Enter — примірка пресета.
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
    // Esc закриває палітру й нічого не робить.
    h.key_press(Key::Escape);
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::K);
    h.run_steps(2);
    h.event(egui::Event::Text("dupl".into()));
    h.run_steps(2);
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert!(h.state().shell.command.is_none());
    // Дія меню: «Duplicate» додає шар.
    let n = h.state().shell.tab().unwrap().doc.layers.len();
    h.key_press_modifiers(Modifiers::COMMAND, Key::K);
    h.run_steps(2);
    h.event(egui::Event::Text("duplicate".into()));
    h.run_steps(2);
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert_eq!(h.state().shell.tab().unwrap().doc.layers.len(), n + 1);
}

/// Таблиця відповідності: усе, що було в старих панелях, досяжне в новому каркасі.
#[test]
fn old_features_are_reachable() {
    use egui_kittest::kittest::Queryable;
    use gc_app::ui::Panel;
    use gc_app::ui::library::LibTab;
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);
    // Властивості й постобробка — розділи Інспектора.
    for label in ["Algorithm", "Palette", "Parameters", "Post-processing (1)"] {
        assert!(h.query_by_label(label).is_some(), "Inspector: {label}");
    }
    // Шари, Історія — у доку; Таймлайн і Бібліотека — у меню «Вікно».
    let open = &h.state().shell.open_panels;
    assert!(open.contains(&Panel::Layers) && open.contains(&Panel::History));
    // Ефекти й пресети — вкладки Бібліотеки; примірка й Esc скасовує її.
    h.state_mut().shell.open_library(LibTab::Effects);
    settle(&mut h);
    // Плитка має бути видимою: клік іде в центр її прямокутника.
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
    // «Opacity» Інспектора — нижче за підпис у контекстній панелі.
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
    h.get_by_label("+ Add ⏷").click();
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
    // «Деформація ⏵ По колу»: радіус підбирається під ширину тексту.
    scroll_to(&mut h, "Warp", egui::pos2(1240.0, 400.0), 530.0);
    h.get_by_label("Warp").click();
    h.run_steps(2);
    scroll_to(&mut h, "Type", egui::pos2(1240.0, 400.0), 530.0);
    // Комбо типу — найнижчий список Інспектора.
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
    // Клік по порожньому — новий текст у точці й поле вводу з виділеним текстом.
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
    // Esc — сеанс завершено одним кроком історії.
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
    // Кутова ручка — більший кегль (один крок).
    let tx = text(&h).unwrap();
    let c = gc_algos::typeset::corners(&tx);
    let from = canvas_screen(&h, c[2]);
    let to = canvas_screen(&h, [c[2][0] + (c[2][0] - tx.x), c[2][1] + (c[2][1] - tx.y)]);
    let s2 = steps(&h);
    drag(&mut h, from, to);
    let big = text(&h).unwrap();
    assert!(big.size > tx.size * 1.6, "{} -> {}", tx.size, big.size);
    assert_eq!(steps(&h), s2 + 1);
    // Ручка повороту: тягнемо вправо від центру — поворот ≈ 90°.
    let c = gc_algos::typeset::corners(&big);
    let top = [(c[0][0] + c[1][0]) / 2.0, (c[0][1] + c[1][1]) / 2.0];
    let rot = canvas_screen(&h, top) + egui::vec2(0.0, -22.0);
    let right = canvas_screen(&h, [big.x + 300.0, big.y]);
    drag(&mut h, rot, right);
    let r = text(&h).unwrap().rotation;
    assert!((r - 90.0).abs() < 8.0, "rotation {r}");
    settle(&mut h);
    snap(&mut h, "35-text-handles");
    // Клік по тексту відкриває його для редагування.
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
    // Текст, над ним — корекція «Інверсія».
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
    h.get_by_label("⤵ Clip").click();
    h.run_steps(2);
    assert!(clip(&h));
    assert_eq!(last(&h), "Clipping mask");
    settle(&mut h);
    snap(&mut h, "36-clipping-mask");
    // Ctrl+Alt+G — знову без обтравки.
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::ALT, Key::G);
    h.run_steps(2);
    assert!(!clip(&h));
    // Alt+клік по нижній межі рядка «Clip me».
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
    // Клік по назві — складник увімкнено, видно одразу.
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
    // Обведення + ОК — один крок історії, «fx» у рядку шару.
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
    // Вимкнено (тести) → увімкнути: міст слухає, файл моста в теці налаштувань.
    h.get_by_label("Allow AI to control the app").click();
    h.run_steps(3);
    assert!(h.state().shell.ai.bridge.is_some());
    assert!(dir.join("ai-bridge.json").is_file());

    // Фіктивний MCP-сервер: виклик виконується в кадрі програми одним кроком «ШІ: …».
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
    h.get_by_label("◎ AI");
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

/// Ctrl+C / Ctrl+X / Ctrl+V приходять від egui-winit подіями Copy / Cut / Paste, а не Key;
/// решта гарячих клавіш працює й після кліку по рядку шару (фокус на кнопці).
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

    // Вирізати B і вставити над C.
    h.get_by_label("Layer B").click();
    h.run_steps(2);
    step(&mut h, Event::Cut);
    assert_eq!(names(&h), ["Layer A", "Layer C"]);
    h.get_by_label("Layer C").click();
    h.run_steps(2);
    let mark = h.state().shell.layer_clip.as_ref().unwrap().0.clone();
    step(&mut h, Event::Paste(mark));
    assert_eq!(names(&h), ["Layer A", "Layer C", "Layer B"]);

    // Space / Enter не «натискають» рядок шару, на якому залишився фокус.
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

    // Інструменти.
    for (k, tool) in [
        (Key::B, Tool::Brush),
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

    // Масштаб полотна, а не інтерфейсу.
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

    // Перший рухомий ефект: таймлайн відкривається, цикл грає сам.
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
    // Під навантаженням (паралельні тести) кадри йдуть повільніше — чекаємо до 15 с.
    run_until(&mut h, 15, |a| {
        seen.insert(a.shell.tab().unwrap().anim.frame);
        seen.len() >= 3
    });
    assert!(seen.len() >= 3, "{seen:?}");

    // Пробіл — пауза; → / Shift+→ — кадри.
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

    // Розділ «Рух» в інспекторі: коливання параметра.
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
    // Друга галочка «Авто» — кеш кадрів: вимкнути авто → фіксовані 512 МБ.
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
    // Рендер іде з проксі: результат у розмірі проксі, документ — повний.
    let tab = h.state().shell.tab().unwrap();
    assert_eq!((tab.doc.width, tab.doc.height), (2560, 1440));
    h.state_mut()
        .shell
        .with_tab(|t| t.video.as_mut().unwrap().pause());
    // Після паузи — поточний кадр у повній роздільності.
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

/// Перетягування з затиснутими модифікаторами (Shift / Alt).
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
    // Ліва половина червона, права — синя.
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
    // Alt — відняти шматок першого прямокутника.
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

    // Чарівна паличка: клік по червоному виділяє всю ліву половину.
    h.state_mut().shell.tool = gc_app::Tool::MagicWand;
    click(&mut h, at(150.0, 300.0));
    let t = h.state().shell.tab().unwrap();
    assert!(matches!(
        t.selection.as_ref().unwrap().shape,
        Shape::Pixels(_)
    ));
    let m = mask(&h).unwrap();
    assert_eq!((m.get(0, 0), m.get(299, 399), m.get(300, 0)), (255, 255, 0));

    // По результату: зелений квадрат на шарі над фото виділяється окремо від червоного.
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
    // Вимкнено — за початковим фото: квадрат не заважає, виділяється вся ліва половина.
    h.state_mut().shell.wand_result = false;
    click(&mut h, at(100.0, 100.0));
    let m = mask(&h).unwrap();
    assert_eq!(
        (m.get(60, 60), m.get(200, 300), m.get(300, 0)),
        (255, 255, 0)
    );

    // Кисть маски з виділенням: мазок через межу фарбує лише ліву половину.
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
    // Трикутник із гладкою вершиною, замкнений кліком у перший вузол.
    click(&mut h, c + egui::vec2(-120.0, 90.0));
    click(&mut h, c + egui::vec2(120.0, 90.0));
    drag(
        &mut h,
        c + egui::vec2(0.0, -110.0),
        c + egui::vec2(-60.0, -110.0),
    );
    click(&mut h, c + egui::vec2(-120.0, 90.0));
    assert!(h.state().shell.tab().unwrap().selection.is_some());
    // Ручку замкненого контуру можна тягнути.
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

    // Шар-контур: з'являється, рендериться, виділення знімається.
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

    // Вузол шару тягнеться пером; Ctrl — увесь контур. Кожне — один крок історії.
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

    // Орнамент по контуру: новий шар з напрямною «Контур».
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
    // Тести не мають файла «тур пройдено» — тур запускаємо самі.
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
    // Порада в рядку стану: клік — наступна.
    let tip = |h: &Harness<'static, GlitchApp>| {
        let s = &h.state().shell;
        (1..=gc_app::ui::TIPS)
            .map(|k| format!("💡 {}", s.tr(&format!("tip-{k}"))))
            .find(|t| h.query_by_label(t).is_some())
    };
    let first = tip(&h).expect("a tip is shown");
    h.get_by_label(&first).click();
    h.run_steps(2);
    let second = tip(&h).expect("still a tip");
    assert_ne!(first, second);
}

/// Екранна точка пікселя документа на полотні.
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
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    h.run_steps(1);
    // Ctrl+N — вікно «Новий документ», Enter — квадрат 1080 з білим тлом.
    h.key_press_modifiers(Modifiers::COMMAND, Key::N);
    h.run_steps(2);
    assert!(h.state().shell.new_dialog.is_some());
    snap(&mut h, "40-new-document");
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert_eq!(doc_size(&h), (1080, 1080));
    assert_eq!(h.state().shell.tab().unwrap().title, "Untitled 1.png");
    h.state_mut().shell.close_tab(0);
    h.state_mut().shell.add_tab(sample_tab());
    settle(&mut h);

    // Ctrl+Alt+C — розмір полотна, краї продовжено.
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

    // C — кадрування: тягнемо правий нижній кут усередину, Enter.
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

    // Нахил: рамка зменшується, у результаті немає прозорих кутів.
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
    // Правий нижній кут (580, 380) → (680, 440): пропорційно ×1,5 від лівого верхнього.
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
    // Ще раз: поворот поза рамкою, Esc — усе як було, без кроку історії.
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
    // Ctrl+' — сітка (типово 4×4), Ctrl+R — лінійки.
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
    // У рамці кадрування — золотий перетин.
    h.state_mut().shell.guides.crop = Overlay::Golden;
    h.key_press(Key::C);
    h.run_steps(2);
    snap(&mut h, "47-crop-golden");
}

#[test]
fn zoom_below_100_shows_exact_size_copy() {
    let mut h = harness();
    h.state_mut().shell.set_lang(Lang::En);
    // Дрібна деталь: шахівниця 1 px і тонкі лінії — розмиття тут видно одразу.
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
    // 100 % і більше — копія не потрібна.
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
    // Примірка ефекту під час відтворення: кадри йдуть, примірка лишається.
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
    // Застосувати — ефект стає шаром.
    let n = h.state().shell.tab().unwrap().doc.layers.len();
    h.state_mut().shell.apply_try_on();
    assert_eq!(h.state().shell.tab().unwrap().doc.layers.len(), n + 1);
    // Правка документа під час відтворення примірку скасовує.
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
    // Вибір у налаштуваннях перемикає мову (у тестах файл налаштувань не пишеться).
    assert!(h.state().shell.settings_file.is_none());
    h.state_mut().shell.choose_lang(Lang::Uk);
    h.run_steps(2);
    assert_eq!(h.state().shell.i18n.lang(), Lang::Uk);
    h.get_by_label("Налаштування");
}
