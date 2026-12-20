//! The "New document" window: templates by purpose, the size in pixels or in print units at
//! a resolution, orientation, background, name and animation timing.
use super::icons;
use crate::state::DocTab;
use crate::{Shell, theme};
use eframe::egui::{self, RichText};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Background {
    White,
    Black,
    Transparent,
    Color,
}

/// What width and height are typed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Unit {
    Px,
    Mm,
    Cm,
    In,
}

impl Unit {
    pub const ALL: [Unit; 4] = [Unit::Px, Unit::Mm, Unit::Cm, Unit::In];

    pub fn label(self) -> &'static str {
        match self {
            Unit::Px => "px",
            Unit::Mm => "mm",
            Unit::Cm => "cm",
            Unit::In => "in",
        }
    }

    /// How many of this unit make an inch.
    fn per_inch(self) -> f64 {
        match self {
            Unit::Px => 1.0,
            Unit::Mm => 25.4,
            Unit::Cm => 2.54,
            Unit::In => 1.0,
        }
    }

    /// Pixels in `v` units at `dpi`.
    pub fn to_px(self, v: f64, dpi: u32) -> u32 {
        let px = match self {
            Unit::Px => v,
            _ => v / self.per_inch() * dpi as f64,
        };
        (px.round() as u32).clamp(1, MAX_SIDE)
    }

    /// `px` pixels in this unit at `dpi`.
    pub fn from_px(self, px: u32, dpi: u32) -> f64 {
        match self {
            Unit::Px => px as f64,
            _ => px as f64 / dpi.max(1) as f64 * self.per_inch(),
        }
    }
}

pub const MAX_SIDE: u32 = 16384;

/// The size of a template.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Size {
    Px(u32, u32),
    /// Millimetres: pixels follow the resolution.
    Mm(f64, f64),
}

/// Templates by purpose: (group key, [(name key, size)]).
pub const GROUPS: [(&str, &[(&str, Size)]); 4] = [
    (
        "new-g-social",
        &[
            ("new-p-square", Size::Px(1080, 1080)),
            ("new-p-portrait", Size::Px(1080, 1350)),
            ("new-p-story", Size::Px(1080, 1920)),
            ("new-p-landscape-post", Size::Px(1200, 628)),
            ("new-p-cover", Size::Px(1500, 500)),
            ("new-p-thumbnail", Size::Px(1280, 720)),
            ("new-p-pin", Size::Px(1000, 1500)),
        ],
    ),
    (
        "new-g-screen",
        &[
            ("new-p-720", Size::Px(1280, 720)),
            ("new-p-hd", Size::Px(1920, 1080)),
            ("new-p-wallpaper", Size::Px(2560, 1440)),
            ("new-p-4k", Size::Px(3840, 2160)),
            ("new-p-ultrawide", Size::Px(3440, 1440)),
            ("new-p-phone", Size::Px(1080, 2400)),
        ],
    ),
    (
        "new-g-print",
        &[
            ("new-p-a5", Size::Mm(148.0, 210.0)),
            ("new-p-a4", Size::Mm(210.0, 297.0)),
            ("new-p-a3", Size::Mm(297.0, 420.0)),
            ("new-p-letter", Size::Mm(215.9, 279.4)),
            ("new-p-postcard", Size::Mm(101.6, 152.4)),
            ("new-p-square-print", Size::Mm(200.0, 200.0)),
            ("new-p-poster", Size::Mm(500.0, 700.0)),
        ],
    ),
    (
        "new-g-pixel",
        &[
            ("new-p-px16", Size::Px(16, 16)),
            ("new-p-px32", Size::Px(32, 32)),
            ("new-p-px64", Size::Px(64, 64)),
            ("new-p-px128", Size::Px(128, 128)),
            ("new-p-pixel", Size::Px(256, 256)),
            ("new-p-handheld", Size::Px(160, 144)),
            ("new-p-retro", Size::Px(320, 240)),
        ],
    ),
];

/// The "Recent" tab (after the template groups): documents made lately.
pub const RECENT: usize = GROUPS.len();

/// The "New document" window is open.
pub struct NewDialog {
    /// The document name (empty — "Untitled N").
    pub name: String,
    pub w: u32,
    pub h: u32,
    pub unit: Unit,
    /// Pixels per inch: the print size and the sizes typed in print units.
    pub dpi: u32,
    /// Width and height change together.
    pub lock: bool,
    pub group: usize,
    pub bg: Background,
    pub color: [u8; 3],
    /// The animation timing the document starts with.
    pub duration: f32,
    pub fps: u32,
}

impl Default for NewDialog {
    fn default() -> Self {
        Self {
            name: String::new(),
            w: 1080,
            h: 1080,
            unit: Unit::Px,
            dpi: 72,
            lock: false,
            group: 0,
            bg: Background::White,
            color: [0x20, 0x20, 0x28],
            duration: gc_core::Animation::default().duration,
            fps: gc_core::Animation::default().fps,
        }
    }
}

impl NewDialog {
    /// The window as it opens: on "Recent" when documents were made before.
    /// The fields start from `defaults` (the settings' "New document") when there are some.
    pub fn opened(made_before: bool, defaults: Option<&crate::recent_docs::Made>) -> Self {
        let mut d = Self {
            group: if made_before { RECENT } else { 0 },
            ..Default::default()
        };
        if let Some(m) = defaults {
            d.take(m);
        }
        d
    }

    /// Settings of a document made before (its name aside: the new one is a new document).
    pub fn take(&mut self, m: &crate::recent_docs::Made) {
        (self.w, self.h) = (m.w.clamp(1, MAX_SIDE), m.h.clamp(1, MAX_SIDE));
        self.unit = m.unit;
        self.dpi = m.dpi.clamp(36, 1200);
        self.bg = m.bg;
        self.color = m.color;
        self.duration = m.duration;
        self.fps = m.fps;
    }

    /// The new document's background picture.
    pub fn image(&self) -> gc_core::Image {
        let c = match self.bg {
            Background::White => [255, 255, 255, 255],
            Background::Black => [0, 0, 0, 255],
            Background::Transparent => [0, 0, 0, 0],
            Background::Color => [self.color[0], self.color[1], self.color[2], 255],
        };
        gc_core::Image::from_pixel(self.w.max(1), self.h.max(1), image::Rgba(c))
    }

    /// The document, its animation timing set.
    pub fn document(&self) -> gc_core::Document {
        let mut d = gc_core::Document::new(self.image());
        d.anim.duration = self.duration.clamp(0.5, 60.0);
        d.anim.fps = self.fps.clamp(1, 60);
        d
    }

    /// Take a template: print sizes are counted at the resolution (at least 300 dpi) and
    /// typed in millimetres; screen sizes in pixels.
    pub fn pick(&mut self, size: Size) {
        match size {
            Size::Px(w, h) => {
                (self.w, self.h) = (w, h);
                if self.unit != Unit::Px {
                    self.unit = Unit::Px;
                    self.dpi = 72;
                }
            }
            Size::Mm(w, h) => {
                if self.dpi < 300 {
                    self.dpi = 300;
                }
                if self.unit == Unit::Px {
                    self.unit = Unit::Mm;
                }
                self.w = Unit::Mm.to_px(w, self.dpi);
                self.h = Unit::Mm.to_px(h, self.dpi);
            }
        }
    }

    /// Whether the size is that of the template (either way round).
    pub fn is(&self, size: Size) -> bool {
        let (w, h) = match size {
            Size::Px(w, h) => (w, h),
            Size::Mm(w, h) => (Unit::Mm.to_px(w, self.dpi), Unit::Mm.to_px(h, self.dpi)),
        };
        (self.w, self.h) == (w, h) || (self.h, self.w) == (w, h)
    }

    /// Set the width (`true`) or the height in pixels; with the lock the other side follows.
    pub fn set_side(&mut self, width: bool, px: u32) {
        let px = px.clamp(1, MAX_SIDE);
        let (old, other) = if width {
            (self.w, self.h)
        } else {
            (self.h, self.w)
        };
        let follow = if self.lock && old > 0 {
            ((other as f64 * px as f64 / old as f64).round() as u32).clamp(1, MAX_SIDE)
        } else {
            other
        };
        if width {
            (self.w, self.h) = (px, follow);
        } else {
            (self.h, self.w) = (px, follow);
        }
    }

    /// "4:5", "16:9", "1.91:1".
    pub fn ratio(&self) -> String {
        fn gcd(a: u32, b: u32) -> u32 {
            if b == 0 { a } else { gcd(b, a % b) }
        }
        let g = gcd(self.w, self.h).max(1);
        let (a, b) = (self.w / g, self.h / g);
        if a <= 32 && b <= 32 {
            format!("{a}:{b}")
        } else if self.w >= self.h {
            format!("{:.2}:1", self.w as f64 / self.h.max(1) as f64)
        } else {
            format!("1:{:.2}", self.h as f64 / self.w.max(1) as f64)
        }
    }
}

/// A small rectangle with the template's proportions.
fn aspect_icon(ui: &mut egui::Ui, w: f64, h: f64, on: bool) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(22.0, 18.0), egui::Sense::hover());
    let k = 16.0 / w.max(h) as f32;
    let r = egui::Rect::from_center_size(
        rect.center(),
        egui::vec2((w as f32 * k).max(3.0), (h as f32 * k).max(3.0)),
    );
    let c = if on { theme::ACCENT } else { theme::TEXT_DIM };
    ui.painter()
        .rect_stroke(r, 1.0, egui::Stroke::new(1.2, c), egui::StrokeKind::Inside);
}

pub fn window(ctx: &egui::Context, s: &mut Shell) {
    if s.new_dialog.is_none() {
        return;
    }
    let tr = |k: &str| s.i18n.tr(k);
    let groups: Vec<(String, Vec<(String, Size)>)> = GROUPS
        .iter()
        .map(|(g, items)| (tr(g), items.iter().map(|(k, z)| (tr(k), *z)).collect()))
        .collect();
    let bgs = [
        (Background::White, tr("bg-white")),
        (Background::Black, tr("bg-black")),
        (Background::Transparent, tr("bg-transparent")),
        (Background::Color, tr("fill-color")),
    ];
    let (tname, tw, th, tunit, tdpi, tlock, tswap) = (
        tr("new-name"),
        tr("resize-width"),
        tr("resize-height"),
        tr("new-unit"),
        tr("new-dpi"),
        tr("new-lock"),
        tr("new-swap"),
    );
    let (tport, tland, tbg, tanim, tsec, tfps, tdpi_tip, tanim_tip) = (
        tr("new-portrait"),
        tr("new-landscape"),
        tr("new-bg"),
        tr("new-anim"),
        tr("new-seconds"),
        tr("new-fps"),
        tr("new-dpi-tip"),
        tr("new-anim-tip"),
    );
    let untitled = format!("{} {}", tr("new-untitled"), s.untitled + 1);
    let (trecent, tnone, tnoname) = (
        tr("new-g-recent"),
        tr("new-recent-none"),
        tr("new-untitled"),
    );
    let made: Vec<crate::recent_docs::Made> = s.recent_docs.items().to_vec();
    let (tok, tcancel, title) = (tr("new-create"), tr("exp-cancel"), tr("new-title"));
    // Enter in a number field only ends typing there (the field lets go of the keys in the
    // same frame, so this is asked before the window is drawn).
    let was_typing = ctx.egui_wants_keyboard_input();
    let d = s.new_dialog.as_mut().expect("open");
    let mut open = true;
    let (mut apply, mut cancel, mut named) = (false, false, false);
    egui::Window::new(title)
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            let mut lines = Vec::new();
            let row = ui.horizontal_top(|ui| {
                // Purposes.
                ui.vertical(|ui| {
                    ui.set_width(130.0);
                    if ui.selectable_label(d.group == RECENT, &trecent).clicked() {
                        d.group = RECENT;
                    }
                    for (i, (g, _)) in groups.iter().enumerate() {
                        if ui.selectable_label(d.group == i, g).clicked() {
                            d.group = i;
                        }
                    }
                });
                lines.push(column_gap(ui));
                // Templates of the chosen purpose.
                ui.vertical(|ui| {
                    ui.set_width(250.0);
                    if d.group == RECENT {
                        recent_list(ui, d, &made, &bgs, &tnoname, &tnone);
                        return;
                    }
                    let print = matches!(groups[d.group].1.first(), Some((_, Size::Mm(..))));
                    for (name, size) in &groups[d.group].1 {
                        let on = d.is(*size);
                        let (w, h, dims) = match *size {
                            Size::Px(w, h) => (w as f64, h as f64, format!("{w}×{h}")),
                            Size::Mm(w, h) => (w, h, format!("{w:.0}×{h:.0} mm")),
                        };
                        let r = ui
                            .horizontal(|ui| {
                                aspect_icon(ui, w, h, on);
                                let r = ui.selectable_label(on, name);
                                ui.label(RichText::new(dims).small().color(theme::TEXT_DIM));
                                r
                            })
                            .inner;
                        if r.clicked() {
                            d.pick(*size);
                        }
                    }
                    if print {
                        ui.label(
                            RichText::new(tdpi_tip.clone())
                                .small()
                                .color(theme::TEXT_DIM),
                        );
                    }
                });
                lines.push(column_gap(ui));
                // The document.
                ui.vertical(|ui| {
                    egui::Grid::new("new-grid")
                        .num_columns(2)
                        .spacing([10.0, 8.0])
                        .show(ui, |ui| {
                            ui.label(tname);
                            let r = ui.add(
                                egui::TextEdit::singleline(&mut d.name)
                                    .hint_text(untitled.clone())
                                    .desired_width(170.0),
                            );
                            // Enter in the name creates the document too.
                            named = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            ui.end_row();
                            ui.label(tunit);
                            ui.horizontal(|ui| {
                                for u in Unit::ALL {
                                    ui.selectable_value(&mut d.unit, u, u.label());
                                }
                            });
                            ui.end_row();
                            for width in [true, false] {
                                ui.label(if width { tw.clone() } else { th.clone() });
                                ui.horizontal(|ui| {
                                    let px = if width { d.w } else { d.h };
                                    let mut v = d.unit.from_px(px, d.dpi);
                                    let dv = if d.unit == Unit::Px {
                                        egui::DragValue::new(&mut v)
                                            .range(1.0..=MAX_SIDE as f64)
                                            .speed(1.0)
                                            .max_decimals(0)
                                    } else {
                                        egui::DragValue::new(&mut v)
                                            .range(0.1..=10_000.0)
                                            .speed(0.5)
                                            .max_decimals(1)
                                    };
                                    if ui.add(dv.suffix(format!(" {}", d.unit.label()))).changed() {
                                        d.set_side(width, d.unit.to_px(v, d.dpi));
                                    }
                                    if width {
                                        ui.toggle_value(&mut d.lock, icons::LOCK)
                                            .on_hover_text(&tlock);
                                    } else if ui
                                        .small_button(icons::SWAP)
                                        .on_hover_text(&tswap)
                                        .clicked()
                                    {
                                        (d.w, d.h) = (d.h, d.w);
                                    }
                                });
                                ui.end_row();
                            }
                            ui.label("");
                            ui.horizontal(|ui| {
                                let portrait = d.h > d.w;
                                if ui.selectable_label(portrait, &tport).clicked() && !portrait {
                                    (d.w, d.h) = (d.h, d.w);
                                }
                                let land = d.w > d.h;
                                if ui.selectable_label(land, &tland).clicked() && !land {
                                    (d.w, d.h) = (d.h, d.w);
                                }
                            });
                            ui.end_row();
                            ui.label(tdpi).on_hover_text(&tdpi_tip);
                            ui.horizontal(|ui| {
                                // Typed in print units, the print size stays and pixels follow.
                                let before = d.dpi;
                                ui.add(
                                    egui::DragValue::new(&mut d.dpi)
                                        .range(36..=1200)
                                        .suffix(" dpi"),
                                );
                                for v in [72, 150, 300] {
                                    ui.selectable_value(&mut d.dpi, v, v.to_string());
                                }
                                if d.dpi != before && d.unit != Unit::Px {
                                    let f = d.dpi as f64 / before.max(1) as f64;
                                    d.w = ((d.w as f64 * f).round() as u32).clamp(1, MAX_SIDE);
                                    d.h = ((d.h as f64 * f).round() as u32).clamp(1, MAX_SIDE);
                                }
                            });
                            ui.end_row();
                            ui.label(tbg);
                            ui.vertical(|ui| {
                                for pair in bgs.chunks(2) {
                                    ui.horizontal(|ui| {
                                        for (k, n) in pair {
                                            ui.selectable_value(&mut d.bg, *k, n);
                                        }
                                        if pair.iter().any(|(k, _)| *k == Background::Color)
                                            && d.bg == Background::Color
                                        {
                                            super::color_picker::edit_srgb(ui, &mut d.color);
                                        }
                                    });
                                }
                            });
                            ui.end_row();
                            ui.label(tanim).on_hover_text(&tanim_tip);
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::DragValue::new(&mut d.duration)
                                        .range(0.5..=60.0)
                                        .speed(0.1)
                                        .max_decimals(1)
                                        .suffix(format!(" {tsec}")),
                                );
                                ui.add(
                                    egui::DragValue::new(&mut d.fps)
                                        .range(1..=60)
                                        .suffix(format!(" {tfps}")),
                                );
                            });
                            ui.end_row();
                        });
                    ui.add_space(6.0);
                    // What will be made.
                    let mb = d.w as f64 * d.h as f64 * 4.0 / 1024.0 / 1024.0;
                    let cm = |px: u32| px as f64 / d.dpi as f64 * 2.54;
                    let line = s.i18n.tr_args(
                        "new-summary",
                        &[
                            ("w", d.w.into()),
                            ("h", d.h.into()),
                            ("ratio", d.ratio().into()),
                            (
                                "print",
                                format!("{:.1} × {:.1} cm", cm(d.w), cm(d.h)).into(),
                            ),
                            ("dpi", d.dpi.into()),
                            ("mb", format!("{mb:.1}").into()),
                        ],
                    );
                    ui.label(RichText::new(line).small().color(theme::TEXT_DIM));
                });
            });
            // Lines between the columns, as tall as they are: a separator in a row takes all
            // the height there is, and the window grew to the whole screen.
            let stroke = ui.visuals().widgets.noninteractive.bg_stroke;
            for x in lines {
                ui.painter().vline(x, row.response.rect.y_range(), stroke);
            }
            ui.separator();
            ui.horizontal(|ui| {
                apply = ui
                    .add(egui::Button::new(RichText::new(&tok).strong()))
                    .clicked();
                cancel = ui.button(&tcancel).clicked();
            });
        });
    let typing = was_typing || ctx.egui_wants_keyboard_input();
    let (enter, esc) = ctx.input(|i| {
        (
            i.key_pressed(egui::Key::Enter),
            i.key_pressed(egui::Key::Escape),
        )
    });
    if apply || named || (enter && !typing) {
        let doc = d.document();
        let name = d.name.trim().to_string();
        s.recent_docs.push(crate::recent_docs::Made::of(d, &name));
        s.new_dialog = None;
        s.untitled += 1;
        let title = if name.is_empty() {
            format!("{} {}.png", s.tr("new-untitled"), s.untitled)
        } else {
            format!("{name}.png")
        };
        s.add_tab(DocTab::new(doc, &title));
    } else if !open || cancel || (esc && !typing) {
        s.new_dialog = None;
    }
}

/// The "Recent" tab: documents made lately, a click takes their settings.
fn recent_list(
    ui: &mut egui::Ui,
    d: &mut NewDialog,
    made: &[crate::recent_docs::Made],
    bgs: &[(Background, String)],
    untitled: &str,
    none: &str,
) {
    if made.is_empty() {
        ui.label(RichText::new(none).small().color(theme::TEXT_DIM));
        return;
    }
    let now = crate::recent_docs::Made::of(d, "");
    for m in made {
        let on = now.same(m);
        let name = if m.name.is_empty() { untitled } else { &m.name };
        let size = match m.unit {
            Unit::Px => format!("{}×{}", m.w, m.h),
            u => format!(
                "{:.0}×{:.0} {}",
                u.from_px(m.w, m.dpi),
                u.from_px(m.h, m.dpi),
                u.label()
            ),
        };
        let bg = bgs
            .iter()
            .find(|(b, _)| *b == m.bg)
            .map_or("", |(_, n)| n.as_str());
        let r = ui
            .horizontal(|ui| {
                aspect_icon(ui, m.w as f64, m.h as f64, on);
                let r = ui.selectable_label(on, name);
                ui.label(
                    RichText::new(format!("{size} · {bg}"))
                        .small()
                        .color(theme::TEXT_DIM),
                );
                r
            })
            .inner;
        if r.clicked() {
            d.take(m);
        }
    }
}

/// Room for a line between two columns of a row; its x.
fn column_gap(ui: &mut egui::Ui) -> f32 {
    let gap = ui.spacing().item_spacing.x;
    ui.add_space(gap);
    let x = ui.cursor().left();
    ui.add_space(gap);
    x
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backgrounds_and_timing() {
        let mut d = NewDialog {
            w: 4,
            h: 3,
            ..Default::default()
        };
        assert_eq!(d.image().get_pixel(0, 0).0, [255; 4]);
        d.bg = Background::Transparent;
        assert_eq!(d.image().get_pixel(3, 2).0[3], 0);
        assert_eq!(d.image().dimensions(), (4, 3));
        d.bg = Background::Color;
        d.color = [1, 2, 3];
        assert_eq!(d.image().get_pixel(0, 0).0, [1, 2, 3, 255]);
        (d.duration, d.fps) = (2.5, 12);
        let doc = d.document();
        assert_eq!((doc.anim.duration, doc.anim.fps), (2.5, 12));
    }

    #[test]
    fn print_sizes_follow_the_resolution() {
        let mut d = NewDialog::default();
        // A4 at 300 dpi.
        d.pick(Size::Mm(210.0, 297.0));
        assert_eq!((d.w, d.h, d.dpi, d.unit), (2480, 3508, 300, Unit::Mm));
        assert!(d.is(Size::Mm(297.0, 210.0)));
        assert!((Unit::Mm.from_px(d.w, d.dpi) - 210.0).abs() < 0.1);
        assert_eq!(Unit::In.to_px(2.0, 150), 300);
        assert_eq!(Unit::Cm.to_px(2.54, 300), 300);
        // A screen template goes back to pixels.
        d.pick(Size::Px(1920, 1080));
        assert_eq!((d.w, d.h, d.unit), (1920, 1080, Unit::Px));
        assert_eq!(d.ratio(), "16:9");
        // Locked: the height follows the width.
        d.lock = true;
        d.set_side(true, 960);
        assert_eq!((d.w, d.h), (960, 540));
        d.set_side(false, 1080);
        assert_eq!((d.w, d.h), (1920, 1080));
        d.pick(Size::Px(1200, 628));
        assert_eq!(d.ratio(), "1.91:1");
    }
}
