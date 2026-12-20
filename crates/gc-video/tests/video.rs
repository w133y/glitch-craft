//! They need ffmpeg/ffprobe (GC_FFMPEG, the app folder or PATH); without them the tests are skipped.
use gc_core::{EffectInstance, Layer, LayerKind};
use gc_video::encode::Format;
use gc_video::export::ExportJob;
use gc_video::ffmpeg::quiet;
use gc_video::*;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

fn tools() -> Option<Tools> {
    let t = Tools::locate();
    if t.is_none() {
        eprintln!("ffmpeg not found — skipping");
    }
    t
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join("gc-video-tests");
    std::fs::create_dir_all(&d).unwrap();
    d.join(name)
}

/// 160×120, 10 fps, 3 s (30 frames) with a 440 Hz tone.
fn sample(t: &Tools, name: &str, audio: bool) -> PathBuf {
    let out = tmp(name);
    let mut c = quiet(&t.ffmpeg);
    c.args(["-y", "-v", "error", "-f", "lavfi"])
        .args(["-i", "testsrc=size=160x120:rate=10:duration=3"]);
    if audio {
        c.args(["-f", "lavfi", "-i", "sine=frequency=440:duration=3"]);
    }
    let codec = if t.has_encoder("libx264") {
        "libx264"
    } else {
        "mpeg4"
    };
    c.args(["-c:v", codec, "-pix_fmt", "yuv420p"]);
    if audio {
        c.args(["-c:a", "aac", "-shortest"]);
    }
    let st = c.arg(&out).status().unwrap();
    assert!(st.success());
    out
}

#[test]
fn probe_reports_size_rate_frames_and_audio() {
    let Some(t) = tools() else { return };
    let p = sample(&t, "probe.mp4", true);
    let i = probe(&t, &p).unwrap();
    assert_eq!((i.width, i.height), (160, 120));
    assert!((i.fps() - 10.0).abs() < 1e-6, "{i:?}");
    assert_eq!(i.frames, 30);
    assert!(i.has_audio);
    assert!((i.duration - 3.0).abs() < 0.1);
    assert!(probe(&t, Path::new("no-such-file.mp4")).is_err());
}

#[test]
fn reader_seeks_to_exact_frame() {
    let Some(t) = tools() else { return };
    let p = sample(&t, "seek.mp4", false);
    let i = probe(&t, &p).unwrap();
    // Sequential reading from 0 — the reference.
    let mut r = FrameReader::open(&t, &p, &i, 0).unwrap();
    let all: Vec<_> = std::iter::from_fn(|| r.next_frame()).collect();
    assert_eq!(all.len(), 30);
    assert_ne!(all[0], all[1], "testsrc changes every frame");
    for k in [1u64, 7, 15, 29] {
        let f = reader::read_frame(&t, &p, &i, k).unwrap();
        assert_eq!(f, all[k as usize], "frame {k}");
    }
    assert!(reader::read_frame(&t, &p, &i, 40).is_none());
    // Sequential reading after a seek: frames k, k+1, … without repeats or gaps
    // (a file with audio: there FFmpeg without `passthrough` duplicated the first frame).
    let p = sample(&t, "seek-audio.mp4", true);
    let i = probe(&t, &p).unwrap();
    let mut r = FrameReader::open(&t, &p, &i, 0).unwrap();
    let all: Vec<_> = std::iter::from_fn(|| r.next_frame()).collect();
    assert_eq!(all.len(), 30);
    for k in [1u64, 13] {
        let mut r = FrameReader::open(&t, &p, &i, k).unwrap();
        let rest: Vec<_> = std::iter::from_fn(|| r.next_frame()).collect();
        assert_eq!(rest.len(), 30 - k as usize, "from {k}");
        assert!(
            rest.iter().zip(&all[k as usize..]).all(|(a, b)| a == b),
            "from {k}"
        );
    }
}

fn dither() -> Vec<Layer> {
    let fx = EffectInstance::new("bayer-matrix");
    vec![Layer::new(1, "fx", LayerKind::Effect(Box::new(fx)))]
}

fn run(t: &Tools, src: &Path, opts: &ExportOptions, range: (u64, u64), out: &str) -> PathBuf {
    let info = probe(t, src).unwrap();
    let out = tmp(out);
    let progress = Progress::default();
    let layers = dither();
    let job = ExportJob {
        source: src,
        info: &info,
        range,
        layers: &layers,
        opts,
        out: &out,
        cache: None,
    };
    export_video(t, &job, None, &progress, &AtomicBool::new(false)).unwrap();
    let n = range.1 - range.0;
    assert_eq!(progress.done.load(std::sync::atomic::Ordering::Relaxed), n);
    out
}

#[test]
fn export_mp4_trims_and_keeps_audio() {
    let Some(t) = tools() else { return };
    let src = sample(&t, "src.mp4", true);
    let out = run(&t, &src, &ExportOptions::default(), (5, 25), "out.mp4");
    let i = probe(&t, &out).unwrap();
    assert_eq!((i.width, i.height), (160, 120));
    assert_eq!(i.frames, 20);
    assert!(i.has_audio);
    assert!((i.duration - 2.0).abs() < 0.15, "{i:?}");
}

#[test]
fn export_webm_double_speed_and_half_scale() {
    let Some(t) = tools() else { return };
    if !t.has_encoder("libvpx-vp9") {
        return;
    }
    let src = sample(&t, "src2.mp4", true);
    let opts = ExportOptions {
        format: Format::WebM,
        scale: 0.5,
        speed: 2.0,
        ..Default::default()
    };
    let out = run(&t, &src, &opts, (0, 30), "out.webm");
    let i = probe(&t, &out).unwrap();
    assert_eq!((i.width, i.height), (80, 60));
    assert!((i.fps() - 20.0).abs() < 0.01, "{i:?}");
    assert!((i.duration - 1.5).abs() < 0.15, "{i:?}");
    assert!(i.has_audio);
}

#[test]
fn export_gif_without_audio_and_odd_size() {
    let Some(t) = tools() else { return };
    let src = sample(&t, "src3.mp4", false);
    let opts = ExportOptions {
        format: Format::Gif,
        scale: 0.33,
        gif_fps: 5.0,
        ..Default::default()
    };
    let out = run(&t, &src, &opts, (0, 10), "out.gif");
    let i = probe(&t, &out).unwrap();
    assert_eq!((i.width, i.height), (52, 39));
    assert!(!i.has_audio);
    assert!((4..=6).contains(&i.frames), "{i:?}");
}

#[test]
fn odd_mp4_is_padded_to_even() {
    let Some(t) = tools() else { return };
    let src = sample(&t, "src4.mp4", false);
    let opts = ExportOptions {
        scale: 0.33,
        ..Default::default()
    };
    let out = run(&t, &src, &opts, (0, 3), "odd.mp4");
    let i = probe(&t, &out).unwrap();
    assert_eq!((i.width, i.height), (52, 40));
}

#[test]
fn cancel_removes_partial_file() {
    let Some(t) = tools() else { return };
    let src = sample(&t, "src5.mp4", false);
    let info = probe(&t, &src).unwrap();
    let out = tmp("cancel.mp4");
    let layers = dither();
    let job = ExportJob {
        source: &src,
        info: &info,
        range: (0, 30),
        layers: &layers,
        opts: &ExportOptions::default(),
        out: &out,
        cache: None,
    };
    let r = export_video(&t, &job, None, &Progress::default(), &AtomicBool::new(true));
    assert!(r.is_err());
    assert!(!out.exists());
}

#[test]
fn video_extensions() {
    assert!(is_video_path(Path::new("a/b.MP4")));
    assert!(is_video_path(Path::new("x.gif")));
    assert!(!is_video_path(Path::new("x.png")));
}

#[test]
fn photo_animation_exports_every_frame() {
    let Some(t) = tools() else { return };
    let img = image::RgbaImage::from_fn(96, 64, |x, y| {
        image::Rgba([(x * 2) as u8, (y * 3) as u8, 120, 255])
    });
    let mut doc = gc_core::Document::new(img);
    doc.anim = gc_core::Animation {
        duration: 1.0,
        fps: 8,
    };
    doc.layers.push(Layer::new(
        1,
        "rain",
        LayerKind::Effect(Box::new(EffectInstance::new("digital-rain"))),
    ));
    for (format, name) in [(Format::Mp4, "anim.mp4"), (Format::Gif, "anim.gif")] {
        let out = tmp(name);
        let opts = ExportOptions {
            format,
            ..Default::default()
        };
        let job = gc_video::export::AnimJob {
            doc: &doc,
            repeat: 2,
            opts: &opts,
            out: &out,
            fps: None,
            pingpong: false,
        };
        let p = Progress::default();
        export_animation(&t, &job, None, &p, &AtomicBool::new(false)).unwrap();
        assert_eq!(p.done.load(std::sync::atomic::Ordering::Relaxed), 16);
        if format == Format::Mp4 {
            let info = probe(&t, &out).unwrap();
            assert_eq!((info.width, info.height, info.frames), (96, 64, 16));
        } else {
            assert!(std::fs::metadata(&out).unwrap().len() > 1000);
        }
    }
}

#[test]
fn precache_fills_cache_and_export_reuses_it() {
    let Some(t) = tools() else { return };
    let src = sample(&t, "cache.mp4", false);
    let info = probe(&t, &src).unwrap();
    let layers = dither();
    let doc = gc_core::Document {
        width: info.width,
        height: info.height,
        source: gc_core::Image::new(1, 1).into(),
        layers: layers.clone(),
        next_id: 2,
        anim: Default::default(),
    };
    let fx = fx_key(&doc);
    let cache = FrameCache::new(64 << 20);
    let p = Progress::default();
    let job = PrecacheJob {
        source: &src,
        info: &info,
        range: (5, 25),
        layers: &layers,
        cache: (&cache, fx),
    };
    assert!(precache(&t, &job, None, &p, &AtomicBool::new(false)));
    let got: Vec<u64> = cache.frames(&fx).iter().map(|f| f.0).collect();
    assert_eq!(got, (5..25).collect::<Vec<_>>());
    // A frame from the cache is the same as a fresh render.
    let mut r = gc_algos::Renderer::new(0);
    let mut d = doc.clone();
    d.source = reader::read_frame(&t, &src, &info, 12).unwrap().into();
    assert_eq!(cache.get(&fx, 12, true).unwrap().0, *r.render(&d).image);
    // Preparing again computes nothing; the export takes the ready frames and adds the rest.
    assert!(precache(&t, &job, None, &p, &AtomicBool::new(false)));
    let opts = ExportOptions::default();
    let (a, b) = (tmp("cached.mp4"), tmp("plain.mp4"));
    for (out, c) in [(&a, Some((&cache, fx))), (&b, None)] {
        let job = ExportJob {
            source: &src,
            info: &info,
            range: (0, 30),
            layers: &layers,
            opts: &opts,
            out,
            cache: c,
        };
        export_video(
            &t,
            &job,
            None,
            &Progress::default(),
            &AtomicBool::new(false),
        )
        .unwrap();
    }
    assert_eq!(cache.frames(&fx).len(), 30);
    let frames = |p: &Path| {
        let i = probe(&t, p).unwrap();
        let mut r = FrameReader::open(&t, p, &i, 0).unwrap();
        std::iter::from_fn(|| r.next_frame()).collect::<Vec<_>>()
    };
    assert_eq!(frames(&a), frames(&b), "cached export matches plain export");
}
