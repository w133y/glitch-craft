//! How strokes feel on a large photo: `cargo run --release -p gc-app --example stroke_bench`
//! (`-- 6000 4000 5 Paint Move` — the size, the strokes and, if not all, the tools; `None` is
//! free transform). For every tool: the time of a frame while the mouse moves,
//! how often the picture is refreshed during the stroke, and the memory the strokes leave.
use eframe::egui::{self, Event, Modifiers, PointerButton, pos2};
use egui_kittest::Harness;
use gc_app::state::DocTab;
use gc_app::{GlitchApp, Tool};
use gc_core::{Document, Image};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[global_allocator]
static ALLOC: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn button(pos: egui::Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

/// The generation of the document in the picture on the screen.
fn shown(h: &Harness<'static, GlitchApp>) -> u64 {
    let s = &h.state().shell;
    let uid = s.tab().expect("a document").uid;
    s.renders.get(&uid).map_or(0, |r| r.shown_generation)
}

fn rendered(h: &Harness<'static, GlitchApp>) -> u128 {
    let s = &h.state().shell;
    let uid = s.tab().expect("a document").uid;
    s.renders.get(&uid).map_or(0, |r| r.elapsed.as_millis())
}

fn ram() -> u64 {
    gc_app::memory::process_ram().unwrap_or(0) / 1_000_000
}

fn main() {
    let args: Vec<u32> = std::env::args().skip(1).flat_map(|a| a.parse()).collect();
    let (w, h) = (
        args.first().copied().unwrap_or(6000),
        args.get(1).copied().unwrap_or(4000),
    );
    let n = args.get(2).copied().unwrap_or(5);
    let gpu = gc_gpu::Gpu::new().map(Arc::new);
    println!("{w}x{h}, GPU: {}", gpu.is_some());
    let photo = Image::from_fn(w, h, |x, y| {
        let v = (x * 255 / w) as u8;
        image::Rgba([
            v,
            (y * 255 / h) as u8,
            ((x / 40 + y / 40) % 2 * 90) as u8,
            255,
        ])
    });
    let mut hs = Harness::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .with_step_dt(1.0 / 60.0)
        .wgpu()
        .with_accessibility_check(false)
        .with_context_setup(gc_app::theme::apply)
        .build_ui_state(
            |ui, app: &mut GlitchApp| app.frame(ui),
            GlitchApp::with_gpu(gpu, None),
        );
    let mut tab = DocTab::new(Document::new(photo), "bench");
    let dither = gc_app::presets::BUILTIN.first().expect("a preset");
    tab.doc.layers = (dither.layers)();
    hs.state_mut().shell.add_tab(tab);
    hs.run_steps(3);
    let ctx = hs.ctx.clone();
    hs.state_mut()
        .shell
        .wait_render(&ctx, Duration::from_secs(120));
    hs.run_steps(3);
    let area = hs
        .ctx
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::unique("canvas-rect")))
        .expect("canvas");
    let c = area.center();
    println!("at rest: {} MB", ram());
    // (then the photo as a layer: moved, and turned with free transform)
    let list = [
        Some(Tool::Dodge),
        Some(Tool::Liquify),
        Some(Tool::Paint),
        Some(Tool::Move),
        None,
    ];
    let only: Vec<String> = std::env::args()
        .skip(1)
        .filter(|a| a.parse::<u32>().is_err())
        .collect();
    for tool in list {
        let name = tool.map_or("None".into(), |t| format!("{t:?}"));
        if !only.is_empty() && !only.contains(&name) {
            continue;
        }
        let s = &mut hs.state_mut().shell;
        if tool == Some(Tool::Move) {
            let t = s.tab_mut().expect("a document");
            let id = t.background_to_layer("photo").expect("a layer");
            t.select_only(id);
        }
        s.tool = tool.unwrap_or(Tool::Move);
        if tool.is_none() {
            gc_app::ui::xform::begin(s);
        }
        s.tone.size = 600.0;
        s.warp.size = 900.0;
        s.paint_brush.size = 300.0;
        let (mut frames, mut fresh) = (Vec::new(), 0);
        let from = ram();
        for stroke in 0..n {
            let y = match tool {
                // Beside the picture: a drag turns it.
                None => area.top() + 6.0,
                _ => c.y - 100.0 + 40.0 * stroke as f32,
            };
            hs.event(Event::PointerMoved(pos2(c.x - 200.0, y)));
            hs.step();
            let mut last = shown(&hs);
            for i in 0..=60 {
                let p = pos2(c.x - 200.0 + 400.0 * i as f32 / 60.0, y);
                hs.event(Event::PointerMoved(p));
                if i == 0 {
                    hs.event(button(p, true));
                }
                let t0 = Instant::now();
                hs.step();
                let t = t0.elapsed();
                frames.push(t.as_secs_f64() * 1000.0);
                std::thread::sleep(Duration::from_micros(16_600).saturating_sub(t));
                let now = shown(&hs);
                fresh += (now != last) as u32;
                last = now;
            }
            hs.event(button(pos2(c.x + 200.0, y), false));
            hs.step();
            hs.state_mut()
                .shell
                .wait_render(&ctx, Duration::from_secs(120));
            hs.step();
        }
        frames.sort_by(f64::total_cmp);
        let at = |k: f64| frames[((frames.len() - 1) as f64 * k) as usize];
        println!(
            "{}: a frame {:.0} ms (median), {:.0} ms (95 %), {:.0} ms (worst); \
             picture refreshed {:.1} times a stroke (the last render {} ms); \
             {:+} MB after {n} strokes",
            tool.map_or("Free transform".into(), |t| format!("{t:?}")),
            at(0.5),
            at(0.95),
            at(1.0),
            fresh as f32 / n as f32,
            rendered(&hs),
            ram() as i64 - from as i64
        );
    }
}
