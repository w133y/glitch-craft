//! Exporting the result as an image: PNG / JPEG / WebP / BMP / TIFF / GIF, with a scale.
use gc_core::Image;
use image::imageops::{FilterType, resize};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
}

impl Default for ImageOptions {
    fn default() -> Self {
        Self {
            format: ImageFormat::Png,
            quality: 92,
            scale: 1.0,
        }
    }
}

/// The size after scaling (at least 1 px).
pub fn scaled_size(w: u32, h: u32, scale: f32) -> (u32, u32) {
    let f = |v: u32| ((v as f32 * scale).round() as u32).max(1);
    (f(w), f(h))
}

/// Scale: upscaling — nearest neighbour (crisp dithering pixels), downscaling — smooth.
pub fn scale_image(img: &Image, scale: f32) -> Image {
    let (w, h) = scaled_size(img.width(), img.height(), scale);
    if (w, h) == img.dimensions() {
        return img.clone();
    }
    let filter = if scale > 1.0 {
        FilterType::Nearest
    } else {
        FilterType::Triangle
    };
    resize(img, w, h, filter)
}

/// Save the image to a file in the chosen format (JPEG — no alpha, on a white background).
pub fn save(img: &Image, path: &Path, opts: &ImageOptions) -> Result<(), String> {
    let img = scale_image(img, opts.scale);
    let f = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut w = std::io::BufWriter::new(f);
    let res = match opts.format {
        ImageFormat::Png => img.write_to(&mut w, image::ImageFormat::Png),
        ImageFormat::Tiff => img.write_to(&mut w, image::ImageFormat::Tiff),
        // BMP and GIF — no semi-transparency: transparent areas go on white (GIF — up to 256 colours).
        ImageFormat::Bmp => on_white(&img).write_to(&mut w, image::ImageFormat::Bmp),
        ImageFormat::Gif => image::DynamicImage::ImageRgb8(on_white(&img))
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
                .encode_image(&on_white(&img))
        }
    };
    res.map_err(|e| e.to_string())
}

/// RGB without alpha: transparent areas go on white.
fn on_white(img: &Image) -> image::RgbImage {
    image::RgbImage::from_fn(img.width(), img.height(), |x, y| {
        let p = img.get_pixel(x, y).0;
        let a = p[3] as u32;
        let c = |v: u8| ((v as u32 * a + 255 * (255 - a)) / 255) as u8;
        image::Rgb([c(p[0]), c(p[1]), c(p[2])])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
        // Upscaling — without blur: neighbouring pixels of a pair are equal.
        let up = scale_image(&img, 2.0);
        assert_eq!(up.get_pixel(0, 0), up.get_pixel(1, 1));
        std::fs::remove_dir_all(&dir).ok();
    }
}
