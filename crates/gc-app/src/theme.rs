//! A dark Photoshop-style theme.
use eframe::egui::{self, Color32, CornerRadius, Stroke, Visuals};

pub const PANEL: Color32 = Color32::from_rgb(0x32, 0x32, 0x32);
pub const CANVAS: Color32 = Color32::from_rgb(0x28, 0x28, 0x28);
pub const ACCENT: Color32 = Color32::from_rgb(0x2d, 0x8c, 0xeb);
pub const BORDER: Color32 = Color32::from_rgb(0x1e, 0x1e, 0x1e);
pub const TEXT: Color32 = Color32::from_rgb(0xd6, 0xd6, 0xd6);
pub const TEXT_DIM: Color32 = Color32::from_rgb(0x9a, 0x9a, 0x9a);
pub const WARN: Color32 = Color32::from_rgb(0xe8, 0xa3, 0x3d);
/// Snapping guides (smart guides).
pub const SNAP: Color32 = Color32::from_rgb(0xff, 0x3d, 0xc8);

pub fn apply(ctx: &egui::Context) {
    // Interface icons (`ui::icons`): the Phosphor icon font after the text fonts.
    let icons = egui::FontData::from_static(include_bytes!("../assets/fonts/Phosphor.ttf")).tweak(
        egui::FontTweak {
            y_offset_factor: 0.08,
            ..Default::default()
        },
    );
    ctx.add_font(egui::epaint::text::FontInsert::new(
        "phosphor",
        icons,
        [egui::FontFamily::Proportional, egui::FontFamily::Monospace]
            .into_iter()
            .map(|family| egui::epaint::text::InsertFontFamily {
                family,
                priority: egui::epaint::text::FontPriority::Lowest,
            })
            .collect(),
    ));
    // Ctrl+plus / minus / 0 zoom the canvas, not the whole UI.
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
    let mut v = Visuals::dark();
    v.panel_fill = PANEL;
    v.window_fill = PANEL;
    v.extreme_bg_color = Color32::from_rgb(0x22, 0x22, 0x22);
    v.faint_bg_color = Color32::from_rgb(0x38, 0x38, 0x38);
    v.override_text_color = Some(TEXT);
    v.selection.bg_fill = ACCENT;
    v.selection.stroke = Stroke::new(1.0, Color32::WHITE);
    v.hyperlink_color = ACCENT;
    v.window_stroke = Stroke::new(1.0, BORDER);
    let r = CornerRadius::same(2);
    v.window_corner_radius = r;
    v.menu_corner_radius = r;
    for (w, bg) in [
        (
            &mut v.widgets.noninteractive,
            Color32::from_rgb(0x32, 0x32, 0x32),
        ),
        (&mut v.widgets.inactive, Color32::from_rgb(0x45, 0x45, 0x45)),
        (&mut v.widgets.hovered, Color32::from_rgb(0x52, 0x52, 0x52)),
        (&mut v.widgets.active, Color32::from_rgb(0x5c, 0x5c, 0x5c)),
        (&mut v.widgets.open, Color32::from_rgb(0x45, 0x45, 0x45)),
    ] {
        w.bg_fill = bg;
        w.weak_bg_fill = bg;
        w.corner_radius = r;
    }
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(0x6a, 0x6a, 0x6a));
    v.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(6.0, 4.0);
        s.spacing.button_padding = egui::vec2(6.0, 2.0);
        s.spacing.interact_size.y = 22.0;
        s.spacing.slider_width = 150.0;
        // More readable text: body 13.5, small ≥ 11 (previously 12.5 / 9).
        use egui::{FontFamily, FontId, TextStyle};
        s.text_styles = [
            (
                TextStyle::Heading,
                FontId::new(18.0, FontFamily::Proportional),
            ),
            (TextStyle::Body, FontId::new(13.5, FontFamily::Proportional)),
            (
                TextStyle::Button,
                FontId::new(13.5, FontFamily::Proportional),
            ),
            (
                TextStyle::Small,
                FontId::new(11.0, FontFamily::Proportional),
            ),
            (
                TextStyle::Monospace,
                FontId::new(13.0, FontFamily::Monospace),
            ),
        ]
        .into();
    });
}
