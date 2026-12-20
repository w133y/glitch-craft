//! Printing: the picture laid out on a page (paper, orientation, fit, margins) and handed to
//! the system's printing. Windows opens its own print window for the printer and copies;
//! macOS and Linux send the page to a printer through CUPS (`lp`). Nothing leaves the
//! computer except to the printer the person chose.
use gc_core::Image;
use image::imageops::{FilterType, overlay, resize};
use std::path::PathBuf;

/// The page is rasterised at this resolution.
pub const PAGE_DPI: u32 = 300;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paper {
    A5,
    A4,
    A3,
    Letter,
    Legal,
    Photo10x15,
    Photo13x18,
}

impl Paper {
    pub const ALL: [Paper; 7] = [
        Paper::A4,
        Paper::A5,
        Paper::A3,
        Paper::Letter,
        Paper::Legal,
        Paper::Photo10x15,
        Paper::Photo13x18,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Paper::A5 => "A5 · 148 × 210 mm",
            Paper::A4 => "A4 · 210 × 297 mm",
            Paper::A3 => "A3 · 297 × 420 mm",
            Paper::Letter => "Letter · 8.5 × 11 in",
            Paper::Legal => "Legal · 8.5 × 14 in",
            Paper::Photo10x15 => "10 × 15 cm (4 × 6 in)",
            Paper::Photo13x18 => "13 × 18 cm (5 × 7 in)",
        }
    }

    /// Width and height in portrait, millimetres.
    pub fn mm(self) -> (f32, f32) {
        match self {
            Paper::A5 => (148.0, 210.0),
            Paper::A4 => (210.0, 297.0),
            Paper::A3 => (297.0, 420.0),
            Paper::Letter => (215.9, 279.4),
            Paper::Legal => (215.9, 355.6),
            Paper::Photo10x15 => (101.6, 152.4),
            Paper::Photo13x18 => (127.0, 177.8),
        }
    }

    /// The CUPS media name.
    #[cfg_attr(windows, allow(dead_code))]
    fn media(self) -> &'static str {
        match self {
            Paper::A5 => "A5",
            Paper::A4 => "A4",
            Paper::A3 => "A3",
            Paper::Letter => "Letter",
            Paper::Legal => "Legal",
            Paper::Photo10x15 => "4x6",
            Paper::Photo13x18 => "5x7",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Orient {
    /// As the picture: landscape for a wide one.
    Auto,
    Portrait,
    Landscape,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    /// All of the picture inside the margins.
    Fit,
    /// The area inside the margins covered; the picture's edges may be cut.
    Fill,
    /// At the picture's resolution (`dpi`): its real print size, centred.
    Actual,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PrintOptions {
    pub paper: Paper,
    pub orient: Orient,
    pub fit: Fit,
    /// Margins on every side, millimetres.
    pub margin_mm: f32,
    /// The picture's pixels per inch for `Fit::Actual`.
    pub dpi: u32,
    pub copies: u32,
    /// The printer (CUPS); `None` — the default one.
    pub printer: Option<String>,
}

impl Default for PrintOptions {
    fn default() -> Self {
        Self {
            paper: Paper::A4,
            orient: Orient::Auto,
            fit: Fit::Fit,
            margin_mm: 10.0,
            dpi: 300,
            copies: 1,
            printer: None,
        }
    }
}

/// Where the picture goes on the page, in page pixels at [`PAGE_DPI`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub page: (u32, u32),
    /// The picture's rectangle (x, y, w, h); with `Fill` it can reach past the page.
    pub rect: (i64, i64, u32, u32),
    /// The printable area inside the margins (x, y, w, h).
    pub area: (u32, u32, u32, u32),
}

fn mm_px(mm: f32) -> f64 {
    mm as f64 / 25.4 * PAGE_DPI as f64
}

/// Lay out a `w`×`h` picture.
pub fn layout(w: u32, h: u32, o: &PrintOptions) -> Layout {
    let (pw, ph) = o.paper.mm();
    let land = match o.orient {
        Orient::Auto => w > h,
        Orient::Portrait => false,
        Orient::Landscape => true,
    };
    let (pw, ph) = if land { (ph, pw) } else { (pw, ph) };
    let page = (mm_px(pw).round() as u32, mm_px(ph).round() as u32);
    let m = mm_px(o.margin_mm.clamp(0.0, pw.min(ph) / 2.0 - 5.0)).round() as u32;
    let area = (m, m, page.0 - 2 * m, page.1 - 2 * m);
    let (w, h) = (w.max(1) as f64, h.max(1) as f64);
    let k = match o.fit {
        Fit::Fit => (area.2 as f64 / w).min(area.3 as f64 / h),
        Fit::Fill => (area.2 as f64 / w).max(area.3 as f64 / h),
        Fit::Actual => PAGE_DPI as f64 / o.dpi.max(1) as f64,
    };
    let (rw, rh) = (
        ((w * k).round() as u32).max(1),
        ((h * k).round() as u32).max(1),
    );
    let x = area.0 as i64 + (area.2 as i64 - rw as i64) / 2;
    let y = area.1 as i64 + (area.3 as i64 - rh as i64) / 2;
    Layout {
        page,
        rect: (x, y, rw, rh),
        area,
    }
}

/// The page: white paper with the picture on it (transparency over the paper), cut to the
/// margins. An enlarged picture keeps crisp pixels, a reduced one is smoothed.
pub fn page(img: &Image, o: &PrintOptions) -> Image {
    let l = layout(img.width(), img.height(), o);
    let mut page = Image::from_pixel(l.page.0, l.page.1, image::Rgba([255; 4]));
    let (x, y, w, h) = l.rect;
    let filter = if w >= img.width() * 2 {
        FilterType::Nearest
    } else if w >= img.width() {
        FilterType::CatmullRom
    } else {
        FilterType::Lanczos3
    };
    let pic = resize(img, w, h, filter);
    // Only the area inside the margins gets the picture.
    let mut inner = Image::from_pixel(l.area.2, l.area.3, image::Rgba([255; 4]));
    overlay(&mut inner, &pic, x - l.area.0 as i64, y - l.area.1 as i64);
    image::imageops::replace(&mut page, &inner, l.area.0 as i64, l.area.1 as i64);
    page
}

/// The printers CUPS knows (macOS, Linux); empty elsewhere or without CUPS.
pub fn printers() -> Vec<String> {
    if cfg!(windows) {
        return Vec::new();
    }
    let Ok(out) = std::process::Command::new("lpstat").arg("-e").output() else {
        return Vec::new();
    };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect()
}

/// The page file handed to the system (one at a time; the next print replaces it).
fn page_file() -> PathBuf {
    std::env::temp_dir().join(format!("glitch-craft-print-{}.png", std::process::id()))
}

/// Print `page` (made by [`page`]).
pub fn send(page: &Image, o: &PrintOptions) -> Result<(), String> {
    let path = page_file();
    page.save(&path).map_err(|e| e.to_string())?;
    run(&path, o)
}

#[cfg(windows)]
fn run(path: &std::path::Path, _o: &PrintOptions) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    // The picture's "Print" action: Windows asks for the printer, paper and copies.
    let p = path.display().to_string().replace('\'', "''");
    std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &format!("Start-Process -FilePath '{p}' -Verb Print"),
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(not(windows))]
fn run(path: &std::path::Path, o: &PrintOptions) -> Result<(), String> {
    let mut c = std::process::Command::new("lp");
    if let Some(p) = &o.printer {
        c.args(["-d", p]);
    }
    c.args(["-n", &o.copies.clamp(1, 99).to_string()])
        .args(["-o", &format!("media={}", o.paper.media())])
        .args(["-o", "fit-to-page"])
        .arg(path);
    let out = c.output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_fit_fill_and_actual_size() {
        let o = PrintOptions::default();
        // A4 portrait at 300 dpi: 2480 × 3508, 10 mm margins = 118 px.
        let l = layout(1000, 1000, &o);
        assert_eq!(l.page, (2480, 3508));
        assert_eq!(l.area, (118, 118, 2244, 3272));
        // A square fits the width and is centred.
        assert_eq!(l.rect.2, 2244);
        assert_eq!(l.rect.0, 118);
        assert_eq!(l.rect.1, 118 + (3272 - 2244) / 2);
        // A wide picture turns the page.
        let wide = layout(1600, 900, &o);
        assert_eq!(wide.page, (3508, 2480));
        // Fill covers the area; the picture reaches past it.
        let fill = layout(
            1000,
            1000,
            &PrintOptions {
                fit: Fit::Fill,
                ..o.clone()
            },
        );
        assert_eq!(fill.rect.3, 3272);
        assert!(fill.rect.0 < 118);
        // Actual size: 600 px at 300 dpi = 2 inches = 600 page pixels.
        let actual = layout(
            600,
            300,
            &PrintOptions {
                fit: Fit::Actual,
                orient: Orient::Portrait,
                ..o.clone()
            },
        );
        assert_eq!((actual.rect.2, actual.rect.3), (600, 300));
    }

    #[test]
    fn page_is_white_paper_with_the_picture_inside_the_margins() {
        let img = Image::from_pixel(40, 20, image::Rgba([200, 0, 0, 255]));
        let o = PrintOptions {
            paper: Paper::Photo10x15,
            fit: Fit::Fill,
            ..Default::default()
        };
        let p = page(&img, &o);
        let l = layout(40, 20, &o);
        assert_eq!(p.dimensions(), l.page);
        // The margin stays paper, the area is all picture (cut at the sides).
        assert_eq!(p.get_pixel(5, 5).0, [255; 4]);
        let (cx, cy) = (l.area.0 + 1, l.area.1 + 1);
        assert_eq!(p.get_pixel(cx, cy).0, [200, 0, 0, 255]);
        assert_eq!(p.get_pixel(l.page.0 - 5, l.page.1 - 5).0, [255; 4]);
    }
}
