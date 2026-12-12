//! Memory probe: `cargo run --release -p gc-app --example mem_probe -- <photo>`.
//! A 4K document with a mask, 60 edits (history steps + render), then 120 frames of 1080p "video".
use gc_app::worker::{Mode, RenderWorker};
use gc_core::{Document, EffectInstance, Image, Layer, LayerKind, Mask};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[global_allocator]
static ALLOC: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[repr(C)]
#[derive(Default)]
struct Counters {
    cb: u32,
    page_faults: u32,
    peak_ws: usize,
    ws: usize,
    quota_peak_paged: usize,
    quota_paged: usize,
    quota_peak_nonpaged: usize,
    quota_nonpaged: usize,
    private: usize,
    peak_private: usize,
}

#[cfg(windows)]
unsafe extern "system" {
    fn GetCurrentProcess() -> isize;
    fn K32GetProcessMemoryInfo(h: isize, c: *mut Counters, cb: u32) -> i32;
}

fn mem() -> Counters {
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut c = Counters {
        cb: size_of::<Counters>() as u32,
        ..Default::default()
    };
    #[cfg(windows)]
    // SAFETY: the struct has the size and layout of PROCESS_MEMORY_COUNTERS.
    unsafe {
        K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb);
    }
    c
}

fn report(stage: &str, t0: Instant) {
    let m = mem();
    let mb = |v: usize| v as f64 / (1 << 20) as f64;
    println!(
        "{stage:<10} ws {:7.0} MB  peak ws {:7.0} MB  private {:7.0} MB  peak private {:7.0} MB  {:.1}s",
        mb(m.ws),
        mb(m.peak_ws),
        mb(m.private),
        mb(m.peak_private),
        t0.elapsed().as_secs_f32()
    );
}

fn wait(w: &mut RenderWorker) {
    let t0 = Instant::now();
    loop {
        if w.poll().is_some() && !w.busy() {
            return;
        }
        assert!(t0.elapsed() < Duration::from_secs(120), "render timeout");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn main() {
    let t0 = Instant::now();
    let path = std::env::args().nth(1).expect("photo path");
    let photo = image::open(path).expect("open").to_rgba8();
    let src = image::imageops::resize(&photo, 3840, 2160, image::imageops::FilterType::Triangle);
    report("start", t0);

    let mut tab = gc_app::state::DocTab::new(Document::new(src), "probe");
    let id = tab.doc.alloc_id();
    let mut layer = Layer::new(
        id,
        "atkinson",
        LayerKind::Effect(Box::new(EffectInstance::new("atkinson"))),
    );
    layer.mask = Some(Mask::filled(3840, 2160, 255));
    tab.push(Box::new(gc_core::history::AddLayer::new(None, 0, layer)));
    let mut w = RenderWorker::new(None, None);
    let mut ticket = 0;
    for i in 0..60 {
        let mut l = tab.doc.find(id).expect("layer").clone();
        l.opacity = 0.5 + (i % 10) as f32 * 0.05;
        tab.push(Box::new(gc_core::history::ReplaceLayer::new(l, "edit")));
        ticket += 1;
        w.request(Arc::new(tab.doc.clone()), ticket, Mode::Full);
        wait(&mut w);
    }
    report("edits", t0);

    let mut vid = gc_app::state::DocTab::new(
        Document::new(image::imageops::resize(
            &photo,
            1920,
            1080,
            image::imageops::FilterType::Triangle,
        )),
        "video",
    );
    let vid_layer = vid.doc.alloc_id();
    vid.push(Box::new(gc_core::history::AddLayer::new(
        None,
        0,
        Layer::new(
            vid_layer,
            "atkinson",
            LayerKind::Effect(Box::new(EffectInstance::new("atkinson"))),
        ),
    )));
    let base = vid.doc.source.clone();
    for k in 0..120u32 {
        let frame = Image::from_fn(1920, 1080, |x, y| *base.get_pixel((x + k * 7) % 1920, y));
        vid.set_source(frame);
        ticket += 1;
        w.request_with(Arc::new(vid.doc.clone()), ticket, Mode::Full, true);
        wait(&mut w);
    }
    report("video", t0);
    drop(tab);
    drop(vid);
    drop(w);
    report("closed", t0);
    // The app keeps living: small allocations each frame (like the UI), ~1 s.
    for _ in 0..100 {
        std::thread::sleep(Duration::from_millis(10));
        let v: Vec<Vec<u8>> = (0..64).map(|i| vec![i as u8; 4096]).collect();
        std::hint::black_box(v);
    }
    report("idle 1s", t0);
}
