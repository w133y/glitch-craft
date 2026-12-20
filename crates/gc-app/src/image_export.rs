//! Exporting the result as an image: PNG / JPEG / WebP / BMP / TIFF / GIF, with a scale.
use gc_core::{Document, Image};
use image::imageops::{FilterType, resize};
use std::io::{Seek, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

/// How a picture is enlarged for export (a smaller one is always reduced smoothly).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Upscale {
    /// Nearest neighbour: every pixel becomes a crisp square (pixel art, dithering).
    Pixel,
    /// The finished picture enlarged smoothly.
    Smooth,
    /// Rendered again at the export size: the source enlarged, effect sizes adapted —
    /// the same look with sharp details.
    #[default]
    Detailed,
}

impl Upscale {
    pub const ALL: [Upscale; 3] = [Upscale::Detailed, Upscale::Smooth, Upscale::Pixel];

    pub fn label_key(self) -> &'static str {
        match self {
            Upscale::Pixel => "exp-up-pixel",
            Upscale::Smooth => "exp-up-smooth",
            Upscale::Detailed => "exp-up-detailed",
        }
    }

    pub fn hint_key(self) -> &'static str {
        match self {
            Upscale::Pixel => "exp-up-pixel-hint",
            Upscale::Smooth => "exp-up-smooth-hint",
            Upscale::Detailed => "exp-up-detailed-hint",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ImageFormat {
    Png,
    Jpeg,
    WebP,
    Bmp,
    Tiff,
    Gif,
}

impl ImageFormat {
    pub const ALL: [ImageFormat; 6] = [
        ImageFormat::Png,
        ImageFormat::Jpeg,
        ImageFormat::WebP,
        ImageFormat::Bmp,
        ImageFormat::Tiff,
        ImageFormat::Gif,
    ];

    pub fn extension(self) -> &'static str {
        match self {
            ImageFormat::Png => "png",
            ImageFormat::Jpeg => "jpg",
            ImageFormat::WebP => "webp",
            ImageFormat::Bmp => "bmp",
            ImageFormat::Tiff => "tif",
            ImageFormat::Gif => "gif",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ImageFormat::Png => "PNG",
            ImageFormat::Jpeg => "JPEG",
            ImageFormat::WebP => "WebP",
            ImageFormat::Bmp => "BMP",
            ImageFormat::Tiff => "TIFF",
            ImageFormat::Gif => "GIF",
        }
    }

    /// Whether the format keeps transparency (otherwise the picture goes on a background).
    pub fn alpha(self) -> bool {
        matches!(
            self,
            ImageFormat::Png | ImageFormat::WebP | ImageFormat::Tiff
        )
    }

    /// The short description key under the format name.
    pub fn sub_key(self) -> &'static str {
        match self {
            ImageFormat::Png => "exp-sub-png",
            ImageFormat::Jpeg => "exp-sub-jpeg",
            ImageFormat::WebP => "exp-sub-webp",
            ImageFormat::Bmp => "exp-sub-bmp",
            ImageFormat::Tiff => "exp-sub-tiff",
            ImageFormat::Gif => "exp-sub-gif",
        }
    }

    /// The hint key in the export window.
    pub fn hint_key(self) -> &'static str {
        match self {
            ImageFormat::Png => "exp-hint-png",
            ImageFormat::Jpeg => "exp-hint-jpeg",
            ImageFormat::WebP => "exp-hint-webp",
            ImageFormat::Bmp => "exp-hint-bmp",
            ImageFormat::Tiff => "exp-hint-tiff",
            ImageFormat::Gif => "exp-hint-gif",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ImageOptions {
    pub format: ImageFormat,
    /// JPEG quality, 1–100.
    pub quality: u8,
    /// 0.05–8 (file size = document size × scale).
    pub scale: f32,
    /// How to enlarge when `scale` > 1.
    pub upscale: Upscale,
    /// What transparent areas go on in formats without transparency.
    pub background: [u8; 3],
}

impl Default for ImageOptions {
    fn default() -> Self {
        Self {
            format: ImageFormat::Png,
            quality: 92,
            scale: 1.0,
            upscale: Upscale::default(),
            background: [255; 3],
        }
    }
}

/// The largest export scale (the size field and presets stop there).
pub const MAX_SCALE: f32 = 8.0;

/// The scale at which the shorter side becomes `side` px (the "1080p" and "4K" presets).
pub fn short_side_scale(w: u32, h: u32, side: u32) -> f32 {
    (side as f32 / w.min(h).max(1) as f32).min(MAX_SCALE)
}

/// The size after scaling (at least 1 px).
pub fn scaled_size(w: u32, h: u32, scale: f32) -> (u32, u32) {
    let f = |v: u32| ((v as f32 * scale).round() as u32).max(1);
    (f(w), f(h))
}

/// Scale a finished picture: reducing — smooth, enlarging — by `up` (a finished picture
/// cannot be re-rendered, so `Detailed` enlarges smoothly here).
pub fn scale_image(img: &Image, scale: f32, up: Upscale) -> Image {
    let (w, h) = scaled_size(img.width(), img.height(), scale);
    if (w, h) == img.dimensions() {
        return img.clone();
    }
    let filter = match up {
        _ if scale <= 1.0 => FilterType::Triangle,
        Upscale::Pixel => FilterType::Nearest,
        Upscale::Smooth | Upscale::Detailed => FilterType::Lanczos3,
    };
    resize(img, w, h, filter)
}

/// The picture of `doc` at the export size. `Detailed` enlarging renders the enlarged
/// document again; otherwise the 1× render is scaled.
pub fn render(
    doc: &Document,
    opts: &ImageOptions,
    accel: Option<Arc<dyn gc_algos::Accel>>,
) -> gc_algos::Rendered {
    render_cancellable(doc, opts, accel, &AtomicBool::new(false)).expect("not cancelled")
}

/// [`render`] that stops (`None`) when `cancel` is set (checked between layers).
pub fn render_cancellable(
    doc: &Document,
    opts: &ImageOptions,
    accel: Option<Arc<dyn gc_algos::Accel>>,
    cancel: &AtomicBool,
) -> Option<gc_algos::Rendered> {
    let (w, h) = scaled_size(doc.width, doc.height, opts.scale);
    let mut r = gc_algos::Renderer::new(512 << 20);
    r.set_accel(accel);
    if opts.scale > 1.0 && opts.upscale == Upscale::Detailed && (w, h) != (doc.width, doc.height) {
        let big = crate::preview::enlarge_document(doc, w, h);
        r.set_res_scale(crate::preview::enlarged_scale(doc, w) as f32);
        return r.render_cancellable(&big, cancel);
    }
    let out = r.render_cancellable(doc, cancel)?;
    Some(gc_algos::Rendered {
        image: Arc::new(scale_image(&out.image, opts.scale, opts.upscale)),
        errors: out.errors,
    })
}

/// Save the image to a file in the chosen format, scaled by `opts.scale` (formats without
/// transparency — on `opts.background`).
pub fn save(img: &Image, path: &Path, opts: &ImageOptions) -> Result<(), String> {
    encode(&scale_image(img, opts.scale, opts.upscale), path, opts)
}

/// Write the picture as it is (already at the export size) in the chosen format.
pub fn encode(img: &Image, path: &Path, opts: &ImageOptions) -> Result<(), String> {
    let f = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut w = std::io::BufWriter::new(f);
    encode_to(&mut w, img, opts)?;
    w.flush().map_err(|e| e.to_string())
}

/// Where several pictures go at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Batch {
    /// Each its own file in a folder.
    Folder,
    /// All in one ZIP archive.
    Zip,
}

/// File names for pictures titled `titles`: `<name>-glitch.<ext>`, made unique with -2, -3…
/// `taken` — names that must not be used (files already in the folder).
pub fn batch_names(titles: &[String], ext: &str, taken: impl Fn(&str) -> bool) -> Vec<String> {
    let mut used = std::collections::HashSet::new();
    titles
        .iter()
        .map(|t| {
            let stem = Path::new(t)
                .file_stem()
                .map_or_else(|| "image".into(), |s| s.to_string_lossy().to_string());
            let mut name = format!("{stem}-glitch.{ext}");
            let mut k = 2;
            while used.contains(&name.to_lowercase()) || taken(&name) {
                name = format!("{stem}-glitch-{k}.{ext}");
                k += 1;
            }
            used.insert(name.to_lowercase());
            name
        })
        .collect()
}

/// Write finished files (name, bytes) into the folder `dest` (an existing file is never
/// replaced: the names avoid them) or into a new ZIP archive at `dest`. Returns the names.
pub fn write_batch(
    titles: &[String],
    files: &[Vec<u8>],
    ext: &str,
    dest: &Path,
    to: Batch,
) -> Result<Vec<String>, String> {
    let err = |e: &dyn std::fmt::Display| e.to_string();
    match to {
        Batch::Folder => {
            let names = batch_names(titles, ext, |n| dest.join(n).exists());
            for (n, b) in names.iter().zip(files) {
                std::fs::write(dest.join(n), b).map_err(|e| err(&e))?;
            }
            Ok(names)
        }
        Batch::Zip => {
            let names = batch_names(titles, ext, |_| false);
            let f = std::fs::File::create(dest).map_err(|e| err(&e))?;
            let mut z = zip::ZipWriter::new(std::io::BufWriter::new(f));
            // Pictures are compressed already (except BMP and TIFF: those get deflated).
            let method = if matches!(ext, "bmp" | "tif" | "tiff") {
                zip::CompressionMethod::Deflated
            } else {
                zip::CompressionMethod::Stored
            };
            let opts = zip::write::SimpleFileOptions::default().compression_method(method);
            for (n, b) in names.iter().zip(files) {
                z.start_file(n.as_str(), opts).map_err(|e| err(&e))?;
                z.write_all(b).map_err(|e| err(&e))?;
            }
            z.finish()
                .map_err(|e| err(&e))?
                .flush()
                .map_err(|e| err(&e))?;
            Ok(names)
        }
    }
}

/// How many bytes the file of `img` takes in the chosen format.
pub fn encoded_size(img: &Image, opts: &ImageOptions) -> Result<u64, String> {
    Ok(encoded(img, opts)?.len() as u64)
}

/// The file of `img` in the chosen format, in memory.
pub fn encoded(img: &Image, opts: &ImageOptions) -> Result<Vec<u8>, String> {
    let mut c = std::io::Cursor::new(Vec::new());
    encode_to(&mut c, img, opts)?;
    Ok(c.into_inner())
}

/// What the file looks like when opened: `img` encoded and read back. Lossless formats with
/// transparency keep the picture as it is (`None`).
pub fn as_saved(img: &Image, opts: &ImageOptions) -> Option<Result<(Vec<u8>, Image), String>> {
    if matches!(
        opts.format,
        ImageFormat::Png | ImageFormat::Tiff | ImageFormat::WebP
    ) {
        return None;
    }
    Some(encoded(img, opts).and_then(|b| {
        let back = image::load_from_memory(&b).map_err(|e| e.to_string())?;
        Ok((b, back.to_rgba8()))
    }))
}

/// Encode into any writer (a file, memory).
pub fn encode_to<W: Write + Seek>(
    mut w: W,
    img: &Image,
    opts: &ImageOptions,
) -> Result<(), String> {
    let bg = opts.background;
    let res = match opts.format {
        ImageFormat::Png => img.write_to(&mut w, image::ImageFormat::Png),
        ImageFormat::Tiff => img.write_to(&mut w, image::ImageFormat::Tiff),
        // BMP and GIF — no semi-transparency: transparent areas go on the background (GIF — up
        // to 256 colours).
        ImageFormat::Bmp => flatten(img, bg).write_to(&mut w, image::ImageFormat::Bmp),
        ImageFormat::Gif => image::DynamicImage::ImageRgb8(flatten(img, bg))
            .to_rgba8()
            .write_to(&mut w, image::ImageFormat::Gif),
        ImageFormat::WebP => image::codecs::webp::WebPEncoder::new_lossless(&mut w).encode(
            img.as_raw(),
            img.width(),
            img.height(),
            image::ExtendedColorType::Rgba8,
        ),
        ImageFormat::Jpeg => {
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut w, opts.quality.clamp(1, 100))
                .encode_image(&flatten(img, bg))
        }
    };
    res.map_err(|e| e.to_string())
}

/// RGB without alpha: transparent areas go on the `bg` colour.
pub fn flatten(img: &Image, bg: [u8; 3]) -> image::RgbImage {
    image::RgbImage::from_fn(img.width(), img.height(), |x, y| {
        let p = img.get_pixel(x, y).0;
        let a = p[3] as u32;
        let c = |v: u8, b: u8| ((v as u32 * a + b as u32 * (255 - a)) / 255) as u8;
        image::Rgb([c(p[0], bg[0]), c(p[1], bg[1]), c(p[2], bg[2])])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_pictures_go_to_a_folder_or_an_archive() {
        let dir = std::env::temp_dir().join(format!("gc-batch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let titles: Vec<String> = ["cat.png", "cat.jpg", "a.gcraft"].map(String::from).into();
        let opts = ImageOptions::default();
        let files: Vec<Vec<u8>> = (0..3u8)
            .map(|k| encoded(&Image::from_pixel(4, 3, image::Rgba([k, 0, 0, 255])), &opts).unwrap())
            .collect();
        // Same names get numbers; a file already there is kept.
        std::fs::write(dir.join("a-glitch.png"), b"mine").unwrap();
        let names = write_batch(&titles, &files, "png", &dir, Batch::Folder).unwrap();
        assert_eq!(
            names,
            ["cat-glitch.png", "cat-glitch-2.png", "a-glitch-2.png"]
        );
        assert_eq!(std::fs::read(dir.join("a-glitch.png")).unwrap(), b"mine");
        let back = image::open(dir.join("cat-glitch-2.png"))
            .unwrap()
            .to_rgba8();
        assert_eq!(back.get_pixel(0, 0).0, [1, 0, 0, 255]);
        // An archive holds all three.
        let zip_path = dir.join("all.zip");
        write_batch(&titles, &files, "png", &zip_path, Batch::Zip).unwrap();
        let mut z = zip::ZipArchive::new(std::fs::File::open(&zip_path).unwrap()).unwrap();
        assert_eq!(z.len(), 3);
        let mut b = Vec::new();
        std::io::Read::read_to_end(&mut z.by_name("a-glitch.png").unwrap(), &mut b).unwrap();
        assert_eq!(b, files[2]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn saves_every_format_with_scale() {
        let dir = std::env::temp_dir().join(format!("gc-img-export-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let img = Image::from_fn(10, 6, |x, y| {
            image::Rgba([
                (x * 25) as u8,
                (y * 40) as u8,
                7,
                if x < 5 { 255 } else { 0 },
            ])
        });
        for (format, scale, size) in [
            (ImageFormat::Png, 1.0, (10, 6)),
            (ImageFormat::Jpeg, 2.0, (20, 12)),
            (ImageFormat::WebP, 0.5, (5, 3)),
            (ImageFormat::Bmp, 1.0, (10, 6)),
            (ImageFormat::Tiff, 3.0, (30, 18)),
            (ImageFormat::Gif, 1.0, (10, 6)),
        ] {
            let path = dir.join(format!("out.{}", format.extension()));
            let opts = ImageOptions {
                format,
                scale,
                ..Default::default()
            };
            save(&img, &path, &opts).unwrap();
            let back = image::open(&path).unwrap();
            assert_eq!((back.width(), back.height()), size, "{format:?}");
            assert_eq!(
                image::ImageFormat::from_path(&path).unwrap(),
                image::guess_format(&std::fs::read(&path).unwrap()).unwrap()
            );
        }
        // PNG keeps alpha; JPEG — transparent becomes white.
        let png = image::open(dir.join("out.png")).unwrap().to_rgba8();
        assert_eq!(png.get_pixel(9, 0).0[3], 0);
        let jpg = image::open(dir.join("out.jpg")).unwrap().to_rgb8();
        assert!(jpg.get_pixel(19, 0).0.iter().all(|&v| v > 240));
        // Pixel enlarging — without blur: neighbouring pixels of a pair are equal.
        let up = scale_image(&img, 2.0, Upscale::Pixel);
        assert_eq!(up.get_pixel(0, 0), up.get_pixel(1, 1));
        let smooth = scale_image(&img, 2.0, Upscale::Smooth);
        assert_eq!(smooth.dimensions(), (20, 12));
        assert_ne!(smooth.get_pixel(9, 0), smooth.get_pixel(10, 0));
        std::fs::remove_dir_all(&dir).ok();
    }
}
