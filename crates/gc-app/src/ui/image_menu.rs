//! The "Image" menu and its windows: new document, image size, canvas size,
//! rotate by angle, trim borders. The actions are shared by the menu, the command palette and shortcuts.
use crate::state::DocTab;
use crate::{Shell, Tool, theme};
use eframe::egui::{self, RichText};
use gc_core::transform::{Fill, Resample, RotateFit, Transform};

/// The "Image size" window is open.
pub struct ResizeDialog {
    pub w: u32,
    pub h: u32,
    pub keep_ratio: bool,
    /// Show the size in % of the current one instead of pixels.
    pub percent: bool,
    pub filter: Resample,
}

impl ResizeDialog {
    pub fn new(w: u32, h: u32) -> Self {
        Self {
            w,
            h,
            keep_ratio: true,
            percent: false,
            filter: Resample::Lanczos,
        }
    }
}

/// What to fill the new canvas area with (chosen in the window).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FillKind {
    Transparent,
    Color,
    Edge,
}

/// The "Canvas size" window is open.
pub struct CanvasDialog {
    pub w: i64,
    pub h: i64,
    /// The values are an increment to the current size.
    pub relative: bool,
    /// The anchor of the old content: 0 — left / top, 1 — centre, 2 — right / bottom.
    pub anchor: (u8, u8),
    pub fill: FillKind,
    pub color: egui::Color32,
    /// Width and height change together, keeping the document's proportions.
    pub linked: bool,
}

impl CanvasDialog {
    pub fn new(w: u32, h: u32) -> Self {
        Self {
            w: w as i64,
            h: h as i64,
            relative: false,
            anchor: (1, 1),
            fill: FillKind::Transparent,
            color: egui::Color32::WHITE,
            linked: false,
        }
    }

    /// The transform for a `w0`×`h0` document (`None` — the size did not change).
    pub fn transform(&self, w0: u32, h0: u32) -> Option<Transform> {
        let (nw, nh) = if self.relative {
            (w0 as i64 + self.w, h0 as i64 + self.h)
        } else {
            (self.w, self.h)
        };
        let (nw, nh) = (nw.clamp(1, 16384) as u32, nh.clamp(1, 16384) as u32);
        if (nw, nh) == (w0, h0) {
            return None;
        }
        let off = |a: u8, n: u32, o: u32| (n as i64 - o as i64) * a as i64 / 2;
        let fill = match self.fill {
            FillKind::Transparent => Fill::Transparent,
            FillKind::Color => Fill::Color(self.color.to_srgba_unmultiplied()),
            FillKind::Edge => Fill::Edge,
        };
        Some(Transform::Canvas {
            w: nw,
            h: nh,
            x: off(self.anchor.0, nw, w0) as i32,
            y: off(self.anchor.1, nh, h0) as i32,
            fill,
        })
    }
}

/// The "Rotate by angle" window is open.
pub struct RotateDialog {
    pub deg: f32,
    pub crop: bool,
}

/// The new document's background.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Background {
    White,
    Black,
    Transparent,
    Color,
}

/// The "New document" window is open.
pub struct NewDialog {
    pub w: u32,
    pub h: u32,
    pub bg: Background,
    pub color: egui::Color32,
}

impl Default for NewDialog {
    fn default() -> Self {
        Self {
            w: 1080,
            h: 1080,
            bg: Background::White,
            color: egui::Color32::from_rgb(0x20, 0x20, 0x28),
        }
    }
}

/// New document templates: (translation key, width, height).
pub const NEW_PRESETS: [(&str, u32, u32); 8] = [
    ("new-p-square", 1080, 1080),
    ("new-p-portrait", 1080, 1350),
    ("new-p-story", 1080, 1920),
    ("new-p-hd", 1920, 1080),
    ("new-p-4k", 3840, 2160),
    ("new-p-a4", 2480, 3508),
    ("new-p-wallpaper", 2560, 1440),
    ("new-p-pixel", 256, 256),
];

impl NewDialog {
    /// The new document's background picture.
    pub fn image(&self) -> gc_core::Image {
        let c = match self.bg {
            Background::White => [255, 255, 255, 255],
            Background::Black => [0, 0, 0, 255],
            Background::Transparent => [0, 0, 0, 0],
            Background::Color => self.color.to_srgba_unmultiplied(),
        };
        gc_core::Image::from_pixel(self.w.max(1), self.h.max(1), image::Rgba(c))
    }
}

/// "Image" menu actions (and "File ⏵ New").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImgAct {
    New,
    ImageSize,
    CanvasSize,
    RotateAngle,
    Trim,
    CropTool,
    CropSelection,
    FreeTransform,
}

impl ImgAct {
    pub fn key(self) -> &'static str {
        match self {
            ImgAct::New => "file-new",
            ImgAct::ImageSize => "image-resize",
            ImgAct::CanvasSize => "image-canvas",
            ImgAct::RotateAngle => "image-rotate-angle",
            ImgAct::Trim => "image-trim",
            ImgAct::CropTool => "image-crop-tool",
            ImgAct::CropSelection => "image-crop",
            ImgAct::FreeTransform => "image-free-transform",
        }
    }

    pub fn shortcut(self) -> &'static str {
        match self {
            ImgAct::New => "Ctrl+N",
            ImgAct::ImageSize => "Ctrl+Alt+I",
            ImgAct::CanvasSize => "Ctrl+Alt+C",
            ImgAct::CropTool => "C",
            ImgAct::FreeTransform => "Ctrl+T",
            _ => "",
        }
    }

    /// Whether the action is available now.
    pub fn enabled(self, s: &Shell) -> bool {
        let still = s.tab().is_some_and(|t| t.video.is_none());
        match self {
            ImgAct::New => true,
            ImgAct::CropSelection => still && s.tab().is_some_and(|t| t.selection.is_some()),
            // Video layers can be transformed too; the video itself cannot.
            ImgAct::FreeTransform => s
                .tab()
                .is_some_and(|t| t.video.is_none() || super::xform::target_layer(t).is_some()),
            _ => still,
        }
    }
}

/// Run an "Image" menu action.
pub fn run(s: &mut Shell, a: ImgAct) {
    if !a.enabled(s) {
        return;
    }
    let dims = s.tab().map(|t| (t.doc.width, t.doc.height));
    match (a, dims) {
        (ImgAct::New, _) => s.new_dialog = Some(NewDialog::default()),
        (ImgAct::ImageSize, Some((w, h))) => s.resize_dialog = Some(ResizeDialog::new(w, h)),
        (ImgAct::CanvasSize, Some((w, h))) => s.canvas_dialog = Some(CanvasDialog::new(w, h)),
        (ImgAct::RotateAngle, Some(_)) => {
            s.rotate_dialog = Some(RotateDialog {
                deg: 0.0,
                crop: false,
            })
        }
        (ImgAct::Trim, Some(_)) => {
            let b = s
                .tab()
                .and_then(|t| gc_core::transform::trim_bounds(&t.doc.source, 8));
            match b {
                Some((x, y, w, h)) => s.with_tab(|t| {
                    t.transform(Transform::Crop { x, y, w, h }, "Trim");
                }),
                None => {
                    let m = s.tr("msg-trim-none");
                    s.notify(m, false);
                }
            }
        }
        (ImgAct::CropTool, Some(_)) => s.tool = Tool::Crop,
        (ImgAct::CropSelection, Some(_)) => {
            if let Some((x, y, w, h)) = s.tab().and_then(|t| t.selection_bounds()) {
                s.with_tab(|t| {
                    t.transform(Transform::Crop { x, y, w, h }, "Crop");
                });
            }
        }
        (ImgAct::FreeTransform, Some(_)) => super::xform::begin(s),
        _ => {}
    }
}

fn item(ui: &mut egui::Ui, s: &Shell, a: ImgAct) -> bool {
    ui.add_enabled(
        a.enabled(s),
        egui::Button::new(s.tr(a.key())).shortcut_text(super::widgets::keys(a.shortcut())),
    )
    .clicked()
}

fn plain(ui: &mut egui::Ui, text: String, enabled: bool) -> bool {
    ui.add_enabled(enabled, egui::Button::new(text)).clicked()
}

pub fn menu(ui: &mut egui::Ui, s: &mut Shell) {
    let Some(t) = s.tab() else {
        ui.label(RichText::new(s.tr("image-no-doc")).color(theme::TEXT_DIM));
        return;
    };
    let (w, h) = (t.doc.width, t.doc.height);
    let video = t.video.is_some();
    ui.label(
        RichText::new(
            s.i18n
                .tr_args("image-size", &[("w", w.into()), ("h", h.into())]),
        )
        .color(theme::TEXT_DIM),
    );
    if video {
        ui.label(
            RichText::new(s.tr("image-video-note"))
                .color(theme::TEXT_DIM)
                .small(),
        );
    }
    ui.separator();
    for a in [ImgAct::ImageSize, ImgAct::CanvasSize] {
        if item(ui, s, a) {
            run(s, a);
        }
    }
    ui.separator();
    for a in [
        ImgAct::CropTool,
        ImgAct::CropSelection,
        ImgAct::Trim,
        ImgAct::FreeTransform,
    ] {
        if item(ui, s, a) {
            run(s, a);
        }
    }
    ui.separator();
    let on = !video;
    let quick = |s: &mut Shell, t: Transform, label: &str| {
        s.with_tab(|tab| {
            tab.transform(t, label);
        });
    };
    if plain(ui, s.tr("image-rot-cw"), on) {
        quick(s, Transform::Rot90, "Rotate");
    }
    if plain(ui, s.tr("image-rot-ccw"), on) {
        quick(s, Transform::Rot270, "Rotate");
    }
    if plain(ui, s.tr("image-rot-180"), on) {
        quick(s, Transform::Rot180, "Rotate");
    }
    if item(ui, s, ImgAct::RotateAngle) {
        run(s, ImgAct::RotateAngle);
    }
    ui.separator();
    if plain(ui, s.tr("image-flip-h"), on) {
        quick(s, Transform::FlipH, "Flip");
    }
    if plain(ui, s.tr("image-flip-v"), on) {
        quick(s, Transform::FlipV, "Flip");
    }
}

/// The "Apply" / "Cancel" buttons at the bottom of the window.
fn buttons(ui: &mut egui::Ui, ok: String, cancel: String) -> (bool, bool) {
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        (
            ui.button(RichText::new(ok).strong()).clicked(),
            ui.button(cancel).clicked(),
        )
    })
    .inner
}

fn dialog(title: String) -> egui::Window<'static> {
    egui::Window::new(title)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
}

/// Enter — apply, Esc — cancel (when the window is not typing into a field).
fn keys(ctx: &egui::Context) -> (bool, bool) {
    ctx.input(|i| {
        (
            i.key_pressed(egui::Key::Enter),
            i.key_pressed(egui::Key::Escape),
        )
    })
}

pub fn windows(ctx: &egui::Context, s: &mut Shell) {
    resize_window(ctx, s);
    canvas_window(ctx, s);
    rotate_window(ctx, s);
    new_window(ctx, s);
}

fn px(v: &mut u32) -> egui::DragValue<'_> {
    egui::DragValue::new(v).range(1..=16384).suffix(" px")
}

pub fn resize_window(ctx: &egui::Context, s: &mut Shell) {
    let Some((w0, h0)) = s.tab().map(|t| (t.doc.width, t.doc.height)) else {
        s.resize_dialog = None;
        return;
    };
    if s.resize_dialog.is_none() {
        return;
    }
    let tr = |k: &str| s.i18n.tr(k);
    let (tw, th, tk, tm, tok, tcancel, tsize) = (
        tr("resize-width"),
        tr("resize-height"),
        tr("resize-keep"),
        tr("resize-method"),
        tr("resize-apply"),
        tr("exp-cancel"),
        tr("exp-size"),
    );
    let names = Resample::ALL.map(|f| tr(resample_key(f)));
    let title = tr("image-resize-title");
    let d = s.resize_dialog.as_mut().expect("open");
    let mut open = true;
    let (mut apply, mut cancel) = (false, false);
    dialog(title).open(&mut open).show(ctx, |ui| {
        let ratio = w0 as f64 / h0 as f64;
        egui::Grid::new("resize-grid")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.label(tsize);
                ui.horizontal(|ui| {
                    let labels = super::widgets::SizeLabels {
                        width: &tw,
                        height: &th,
                        link: &tk,
                    };
                    if d.percent {
                        let (mut pw, mut ph) = (
                            d.w as f64 * 100.0 / w0 as f64,
                            d.h as f64 * 100.0 / h0 as f64,
                        );
                        let r = super::widgets::linked_size(
                            ui,
                            &mut pw,
                            &mut ph,
                            &mut d.keep_ratio,
                            1.0,
                            0.1..=1000.0,
                            " %",
                            1,
                            &labels,
                        );
                        if r {
                            d.w = ((w0 as f64 * pw / 100.0).round() as u32).clamp(1, 16384);
                            d.h = ((h0 as f64 * ph / 100.0).round() as u32).clamp(1, 16384);
                        }
                    } else {
                        let (mut fw, mut fh) = (d.w as f64, d.h as f64);
                        let r = super::widgets::linked_size(
                            ui,
                            &mut fw,
                            &mut fh,
                            &mut d.keep_ratio,
                            ratio,
                            1.0..=16384.0,
                            " px",
                            0,
                            &labels,
                        );
                        if r {
                            (d.w, d.h) = (fw as u32, fh as u32);
                        }
                    }
                    ui.selectable_value(&mut d.percent, false, "px");
                    ui.selectable_value(&mut d.percent, true, "%");
                });
                ui.end_row();
                ui.label(tm);
                let i = Resample::ALL
                    .iter()
                    .position(|&f| f == d.filter)
                    .unwrap_or(0);
                egui::ComboBox::from_id_salt("resize-method")
                    .selected_text(&names[i])
                    .show_ui(ui, |ui| {
                        for (f, n) in Resample::ALL.iter().zip(&names) {
                            ui.selectable_value(&mut d.filter, *f, n);
                        }
                    });
                ui.end_row();
            });
        ui.horizontal(|ui| {
            for pct in [10u32, 25, 50, 75, 150, 200, 400] {
                if ui.small_button(format!("{pct}%")).clicked() {
                    d.w = (w0 * pct / 100).max(1);
                    d.h = (h0 * pct / 100).max(1);
                }
            }
        });
        (apply, cancel) = buttons(ui, tok, tcancel);
    });
    let (enter, esc) = keys(ctx);
    if apply || enter {
        let (w, h, filter) = (d.w, d.h, d.filter);
        s.resize_dialog = None;
        if (w, h) != (w0, h0) {
            s.with_tab(|t| {
                t.transform(Transform::Resize { w, h, filter }, "Image size");
            });
        }
    } else if !open || cancel || esc {
        s.resize_dialog = None;
    }
}

pub fn resample_key(f: Resample) -> &'static str {
    match f {
        Resample::Lanczos => "resample-lanczos",
        Resample::Bilinear => "resample-bilinear",
        Resample::Nearest => "resample-nearest",
    }
}

/// A 3×3 anchor grid: the selected cell is a dot, the rest are arrows away from it.
fn anchor_grid(ui: &mut egui::Ui, anchor: &mut (u8, u8)) {
    const ARROWS: [[&str; 3]; 3] = [["↖", "⬆", "↗"], ["⬅", "", "➡"], ["↙", "⬇", "↘"]];
    egui::Grid::new("anchor-grid")
        .spacing([2.0, 2.0])
        .show(ui, |ui| {
            for y in 0..3u8 {
                for x in 0..3u8 {
                    let (dx, dy) = (x as i32 - anchor.0 as i32, y as i32 - anchor.1 as i32);
                    let text = if (dx, dy) == (0, 0) {
                        "▣"
                    } else if dx.abs() <= 1 && dy.abs() <= 1 {
                        ARROWS[(dy + 1) as usize][(dx + 1) as usize]
                    } else {
                        ""
                    };
                    let b = egui::Button::new(text)
                        .selected((x, y) == *anchor)
                        .min_size(egui::vec2(24.0, 22.0));
                    if ui.add(b).clicked() {
                        *anchor = (x, y);
                    }
                }
                ui.end_row();
            }
        });
}

fn canvas_window(ctx: &egui::Context, s: &mut Shell) {
    let Some((w0, h0)) = s.tab().map(|t| (t.doc.width, t.doc.height)) else {
        s.canvas_dialog = None;
        return;
    };
    if s.canvas_dialog.is_none() {
        return;
    }
    let tr = |k: &str| s.i18n.tr(k);
    let current = s
        .i18n
        .tr_args("canvas-current", &[("w", w0.into()), ("h", h0.into())]);
    let (tw, th, trel, tanc, tfill, tsize, tlink) = (
        tr("resize-width"),
        tr("resize-height"),
        tr("canvas-relative"),
        tr("canvas-anchor"),
        tr("canvas-fill"),
        tr("exp-size"),
        tr("resize-keep"),
    );
    let fills = [
        (FillKind::Transparent, tr("fill-transparent")),
        (FillKind::Color, tr("fill-color")),
        (FillKind::Edge, tr("fill-edge")),
    ];
    let (tok, tcancel, title) = (tr("resize-apply"), tr("exp-cancel"), tr("canvas-title"));
    let d = s.canvas_dialog.as_mut().expect("open");
    let mut open = true;
    let (mut apply, mut cancel) = (false, false);
    dialog(title).open(&mut open).show(ctx, |ui| {
        ui.label(RichText::new(current).color(theme::TEXT_DIM));
        ui.add_space(4.0);
        egui::Grid::new("canvas-grid")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                let lo = if d.relative { -16384.0 } else { 1.0 };
                ui.label(tsize);
                let (mut fw, mut fh) = (d.w as f64, d.h as f64);
                let labels = super::widgets::SizeLabels {
                    width: &tw,
                    height: &th,
                    link: &tlink,
                };
                if super::widgets::linked_size(
                    ui,
                    &mut fw,
                    &mut fh,
                    &mut d.linked,
                    w0 as f64 / h0 as f64,
                    lo..=16384.0,
                    " px",
                    0,
                    &labels,
                ) {
                    (d.w, d.h) = (fw as i64, fh as i64);
                }
                ui.end_row();
                ui.label("");
                if ui.checkbox(&mut d.relative, trel).changed() {
                    // Switch the values so the resulting size does not change.
                    let k = if d.relative { -1 } else { 1 };
                    d.w += k * w0 as i64;
                    d.h += k * h0 as i64;
                }
                ui.end_row();
                ui.label(tanc);
                anchor_grid(ui, &mut d.anchor);
                ui.end_row();
                ui.label(tfill);
                ui.vertical(|ui| {
                    for (k, n) in &fills {
                        ui.radio_value(&mut d.fill, *k, n);
                    }
                    if d.fill == FillKind::Color {
                        ui.color_edit_button_srgba(&mut d.color);
                    }
                });
                ui.end_row();
            });
        (apply, cancel) = buttons(ui, tok, tcancel);
    });
    let (enter, esc) = keys(ctx);
    if apply || enter {
        let t = d.transform(w0, h0);
        s.canvas_dialog = None;
        if let Some(t) = t {
            s.with_tab(|tab| {
                tab.transform(t, "Canvas size");
            });
        }
    } else if !open || cancel || esc {
        s.canvas_dialog = None;
    }
}

fn rotate_window(ctx: &egui::Context, s: &mut Shell) {
    if s.tab().is_none() {
        s.rotate_dialog = None;
        return;
    }
    if s.rotate_dialog.is_none() {
        return;
    }
    let tr = |k: &str| s.i18n.tr(k);
    let (tang, texp, tcrop, thint, tok, tcancel, title) = (
        tr("rotate-angle"),
        tr("rotate-expand"),
        tr("rotate-crop"),
        tr("rotate-hint"),
        tr("resize-apply"),
        tr("exp-cancel"),
        tr("rotate-title"),
    );
    let d = s.rotate_dialog.as_mut().expect("open");
    let mut open = true;
    let (mut apply, mut cancel) = (false, false);
    dialog(title).open(&mut open).show(ctx, |ui| {
        ui.horizontal(|ui| {
            ui.label(tang);
            ui.add(
                egui::DragValue::new(&mut d.deg)
                    .range(-180.0..=180.0)
                    .speed(0.1)
                    .fixed_decimals(2)
                    .suffix("°"),
            );
            for v in [-45.0, -15.0, 15.0, 45.0] {
                if ui.small_button(format!("{v:+}°")).clicked() {
                    d.deg = v;
                }
            }
        });
        ui.radio_value(&mut d.crop, false, texp);
        ui.radio_value(&mut d.crop, true, tcrop);
        ui.label(RichText::new(thint).small().color(theme::TEXT_DIM));
        (apply, cancel) = buttons(ui, tok, tcancel);
    });
    let (enter, esc) = keys(ctx);
    if apply || enter {
        let centi = (d.deg * 100.0).round() as i32;
        let fit = if d.crop {
            RotateFit::Crop
        } else {
            RotateFit::Expand
        };
        s.rotate_dialog = None;
        if centi != 0 {
            s.with_tab(|t| {
                t.transform(Transform::Rotate { centi, fit }, "Rotate");
            });
        }
    } else if !open || cancel || esc {
        s.rotate_dialog = None;
    }
}

fn new_window(ctx: &egui::Context, s: &mut Shell) {
    if s.new_dialog.is_none() {
        return;
    }
    let tr = |k: &str| s.i18n.tr(k);
    let presets: Vec<(String, u32, u32)> = NEW_PRESETS
        .iter()
        .map(|&(k, w, h)| (format!("{} — {w}×{h}", tr(k)), w, h))
        .collect();
    let bgs = [
        (Background::White, tr("bg-white")),
        (Background::Black, tr("bg-black")),
        (Background::Transparent, tr("bg-transparent")),
        (Background::Color, tr("fill-color")),
    ];
    let (tw, th, tpreset, tbg, tswap, tcustom) = (
        tr("resize-width"),
        tr("resize-height"),
        tr("new-preset"),
        tr("new-bg"),
        tr("new-swap"),
        tr("new-custom"),
    );
    let (tok, tcancel, title) = (tr("new-create"), tr("exp-cancel"), tr("new-title"));
    let d = s.new_dialog.as_mut().expect("open");
    let mut open = true;
    let (mut apply, mut cancel) = (false, false);
    dialog(title).open(&mut open).show(ctx, |ui| {
        egui::Grid::new("new-grid")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.label(tpreset);
                let cur = presets
                    .iter()
                    .find(|p| (p.1, p.2) == (d.w, d.h) || (p.2, p.1) == (d.w, d.h))
                    .map_or(tcustom, |p| p.0.clone());
                egui::ComboBox::from_id_salt("new-preset")
                    .width(240.0)
                    .selected_text(cur)
                    .show_ui(ui, |ui| {
                        for (n, w, h) in &presets {
                            if ui.selectable_label((d.w, d.h) == (*w, *h), n).clicked() {
                                (d.w, d.h) = (*w, *h);
                            }
                        }
                    });
                ui.end_row();
                ui.label(tw);
                ui.horizontal(|ui| {
                    ui.add(px(&mut d.w));
                    if ui.small_button("🔃").on_hover_text(tswap).clicked() {
                        (d.w, d.h) = (d.h, d.w);
                    }
                });
                ui.end_row();
                ui.label(th);
                ui.add(px(&mut d.h));
                ui.end_row();
                ui.label(tbg);
                ui.vertical(|ui| {
                    for (k, n) in &bgs {
                        ui.radio_value(&mut d.bg, *k, n);
                    }
                    if d.bg == Background::Color {
                        ui.color_edit_button_srgba(&mut d.color);
                    }
                });
                ui.end_row();
            });
        (apply, cancel) = buttons(ui, tok, tcancel);
    });
    let (enter, esc) = keys(ctx);
    if apply || enter {
        let img = d.image();
        s.new_dialog = None;
        s.untitled += 1;
        let title = format!("{} {}.png", s.tr("new-untitled"), s.untitled);
        s.add_tab(DocTab::new(gc_core::Document::new(img), &title));
    } else if !open || cancel || esc {
        s.new_dialog = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canvas_dialog_anchors_and_relative() {
        let mut d = CanvasDialog::new(100, 50);
        assert_eq!(d.transform(100, 50), None);
        d.w = 200;
        d.h = 80;
        let Some(Transform::Canvas { w, h, x, y, .. }) = d.transform(100, 50) else {
            panic!()
        };
        assert_eq!((w, h, x, y), (200, 80, 50, 15));
        d.anchor = (2, 0);
        let Some(Transform::Canvas { x, y, .. }) = d.transform(100, 50) else {
            panic!()
        };
        assert_eq!((x, y), (100, 0));
        // Relative: −20 in width anchored left — cropping on the right.
        d.relative = true;
        d.anchor = (0, 1);
        (d.w, d.h) = (-20, 0);
        let Some(Transform::Canvas { w, h, x, y, .. }) = d.transform(100, 50) else {
            panic!()
        };
        assert_eq!((w, h, x, y), (80, 50, 0, 0));
    }

    #[test]
    fn new_dialog_backgrounds() {
        let mut d = NewDialog {
            w: 4,
            h: 3,
            ..Default::default()
        };
        assert_eq!(d.image().get_pixel(0, 0).0, [255; 4]);
        d.bg = Background::Transparent;
        assert_eq!(d.image().get_pixel(3, 2).0[3], 0);
        assert_eq!(d.image().dimensions(), (4, 3));
    }
}
