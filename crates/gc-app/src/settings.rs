//! App settings kept between runs (`settings.json` in the config folder): the UI language, the
//! tools panel, the interface, the canvas, autosave, performance and file defaults. Values
//! out of range (a hand-edited file) are brought back in by [`Settings::sane`].
use crate::image_export::ImageFormat;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The checkerboard under transparent parts of the picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Checker {
    #[default]
    Gray,
    Light,
    Dark,
    /// No checkerboard: the canvas colour.
    Plain,
}

impl Checker {
    pub const ALL: [Checker; 4] = [Checker::Gray, Checker::Light, Checker::Dark, Checker::Plain];

    /// Its two greys (`Plain` — none).
    pub fn grays(self) -> Option<(u8, u8)> {
        match self {
            Checker::Gray => Some((0x9c, 0x6c)),
            Checker::Light => Some((0xff, 0xcc)),
            Checker::Dark => Some((0x50, 0x3c)),
            Checker::Plain => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Language code (`en`, `uk`); empty — the default language.
    pub lang: String,
    /// The tools panel (`None` — the default one).
    pub toolbar: Option<crate::toolbar::Layout>,
    /// Where the tools, the options and the status bar are.
    pub bars: crate::ui::panels::Bars,

    // Interface.
    /// The size of the whole interface (1 — as designed).
    pub ui_scale: f32,
    /// Around the picture on the canvas.
    pub canvas_bg: [u8; 3],
    pub checker: Checker,
    /// A checkerboard cell, screen points.
    pub checker_cell: u32,
    /// Tips in the status bar.
    pub tips: bool,

    // Canvas and work.
    /// The mouse wheel zooms the canvas (otherwise it scrolls and Ctrl + wheel zooms).
    pub wheel_zooms: bool,
    /// How fast the wheel zooms (1 — as designed).
    pub zoom_speed: f32,
    /// The Move tool picks the layer under the pointer.
    pub auto_select: bool,
    /// Undo steps kept per document.
    pub undo_steps: usize,
    pub autosave: bool,
    pub autosave_secs: u32,

    // Performance.
    /// Render effects on the graphics card when there is one.
    pub gpu: bool,
    /// How large the quick preview while dragging is, megapixels.
    pub preview_mpx: f32,
    /// Threads for rendering (0 — as many as the processor has); after a restart.
    pub threads: usize,

    // Files.
    /// Where save and export dialogs open (`None` — where the system puts them).
    pub folder: Option<PathBuf>,
    pub export_format: ImageFormat,
    pub export_scale: f32,
    /// A new document's settings (`None` — the built-in ones).
    pub new_doc: Option<crate::recent_docs::Made>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            lang: String::new(),
            toolbar: None,
            bars: Default::default(),
            ui_scale: 1.0,
            canvas_bg: [0x28, 0x28, 0x28],
            checker: Checker::Gray,
            checker_cell: 8,
            tips: true,
            wheel_zooms: true,
            zoom_speed: 1.0,
            auto_select: true,
            undo_steps: crate::state::HISTORY_LIMIT,
            autosave: true,
            autosave_secs: 30,
            gpu: true,
            preview_mpx: 2.0,
            threads: 0,
            folder: None,
            export_format: ImageFormat::Png,
            export_scale: 1.0,
            new_doc: None,
        }
    }
}

pub const UI_SCALE: std::ops::RangeInclusive<f32> = 0.75..=2.0;
pub const CHECKER_CELL: std::ops::RangeInclusive<u32> = 4..=32;
pub const ZOOM_SPEED: std::ops::RangeInclusive<f32> = 0.25..=4.0;
pub const UNDO_STEPS: std::ops::RangeInclusive<usize> = 10..=1000;
pub const AUTOSAVE_SECS: std::ops::RangeInclusive<u32> = 15..=600;
pub const PREVIEW_MPX: std::ops::RangeInclusive<f32> = 0.5..=8.0;
pub const THREADS: std::ops::RangeInclusive<usize> = 0..=256;
pub const EXPORT_SCALE: std::ops::RangeInclusive<f32> = 0.05..=8.0;

impl Settings {
    pub fn default_file() -> Option<PathBuf> {
        crate::palettes::config_dir().map(|d| d.join("settings.json"))
    }

    pub fn load(file: Option<&Path>) -> Self {
        file.and_then(|f| std::fs::read_to_string(f).ok())
            .and_then(|j| serde_json::from_str::<Settings>(&j).ok())
            .unwrap_or_default()
            .sane()
    }

    /// Every value within its range (a non-number — the default).
    pub fn sane(mut self) -> Self {
        let d = Settings::default();
        let f = |v: f32, r: std::ops::RangeInclusive<f32>, def: f32| {
            if v.is_finite() {
                v.clamp(*r.start(), *r.end())
            } else {
                def
            }
        };
        self.ui_scale = f(self.ui_scale, UI_SCALE, d.ui_scale);
        self.zoom_speed = f(self.zoom_speed, ZOOM_SPEED, d.zoom_speed);
        self.preview_mpx = f(self.preview_mpx, PREVIEW_MPX, d.preview_mpx);
        self.export_scale = f(self.export_scale, EXPORT_SCALE, d.export_scale);
        self.checker_cell = self
            .checker_cell
            .clamp(*CHECKER_CELL.start(), *CHECKER_CELL.end());
        self.undo_steps = self
            .undo_steps
            .clamp(*UNDO_STEPS.start(), *UNDO_STEPS.end());
        self.autosave_secs = self
            .autosave_secs
            .clamp(*AUTOSAVE_SECS.start(), *AUTOSAVE_SECS.end());
        self.threads = self.threads.min(*THREADS.end());
        self.bars = self.bars.sane();
        self.toolbar = self.toolbar.map(crate::toolbar::Layout::normalized);
        self
    }

    /// Everything back to the defaults but the language.
    pub fn reset(&mut self) {
        *self = Settings {
            lang: std::mem::take(&mut self.lang),
            ..Settings::default()
        };
    }

    /// Write the settings; `None` — nowhere (tests).
    pub fn save(&self, file: Option<&Path>) {
        let Some(f) = file else { return };
        if let Some(d) = f.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(f, serde_json::to_string_pretty(self).unwrap_or_default());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_tolerates_missing_file() {
        let dir = std::env::temp_dir().join(format!("gc-settings-{}", std::process::id()));
        let f = dir.join("settings.json");
        assert_eq!(Settings::load(Some(&f)), Settings::default());
        let mut s = Settings {
            lang: "uk".into(),
            ui_scale: 1.25,
            checker: Checker::Dark,
            wheel_zooms: false,
            folder: Some(dir.join("out")),
            export_format: ImageFormat::WebP,
            ..Default::default()
        };
        let mut l = crate::toolbar::Layout::default();
        l.group_with(crate::Tool::Pencil, crate::Tool::Paint);
        s.toolbar = Some(l);
        s.save(Some(&f));
        assert_eq!(Settings::load(Some(&f)), s);
        Settings::default().save(None);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A file from an older version (the language only) or edited by hand: the rest are the
    /// defaults, values out of range come back in, the language survives a reset.
    #[test]
    fn old_and_odd_files_read_well() {
        let old: Settings = serde_json::from_str(r#"{"lang":"uk"}"#).unwrap();
        assert_eq!(
            old,
            Settings {
                lang: "uk".into(),
                ..Default::default()
            }
        );
        let odd: Settings = serde_json::from_str(
            r#"{"ui_scale": 9, "undo_steps": 0, "autosave_secs": 1, "checker_cell": 1000,
                "preview_mpx": -3, "export_scale": 100}"#,
        )
        .unwrap();
        let s = odd.sane();
        assert_eq!(s.ui_scale, 2.0);
        assert_eq!(s.undo_steps, 10);
        assert_eq!(s.autosave_secs, 15);
        assert_eq!(s.checker_cell, 32);
        assert_eq!(s.preview_mpx, 0.5);
        assert_eq!(s.export_scale, 8.0);
        let mut s = s;
        s.reset();
        assert_eq!(s, Settings::default());
        let mut uk = old;
        uk.tips = false;
        uk.reset();
        assert_eq!(uk.lang, "uk");
        assert!(uk.tips);
    }
}
