//! Shared panel elements: translation keys, "name — control" rows.
use crate::i18n::I18n;
use eframe::egui;
use gc_algos::Category;
use gc_core::{Adjustments, BlendMode};
use gc_palette::Rgb;

/// Categories in the order they are shown, section by section (see [`SECTIONS`]).
pub const CATEGORIES: [Category; 17] = [
    Category::Motion,
    Category::Basic,
    Category::Dither,
    Category::Patterned,
    Category::Halftone,
    Category::Glitch,
    Category::Special,
    Category::Polygon,
    Category::Text,
    Category::Print,
    Category::Geometry,
    Category::Film,
    Category::Glass,
    Category::Matter,
    Category::Generate,
    Category::Growth,
    Category::Grime,
];

/// Sections of the effect list: the heading's key and the section's first category.
pub const SECTIONS: [(&str, Category); 6] = [
    ("sec-motion", Category::Motion),
    ("sec-dither", Category::Basic),
    ("sec-glitch", Category::Glitch),
    ("sec-graphic", Category::Polygon),
    ("sec-photo", Category::Film),
    ("sec-generative", Category::Generate),
];

/// The heading key of the section that starts with category `c`.
pub fn section_starting(c: Category) -> Option<&'static str> {
    SECTIONS.iter().find(|s| s.1 == c).map(|s| s.0)
}

/// The effects of a category, by name.
pub fn effects_in(c: Category) -> Vec<&'static gc_algos::EffectMeta> {
    let mut v: Vec<_> = gc_algos::all()
        .iter()
        .map(|e| e.meta())
        .filter(|m| m.category == c)
        .collect();
    v.sort_by_cached_key(|m| m.name.to_lowercase());
    v
}

pub fn category_key(c: Category) -> &'static str {
    match c {
        Category::Basic => "cat-basic",
        Category::Dither => "cat-dither",
        Category::Patterned => "cat-patterned",
        Category::Polygon => "cat-polygon",
        Category::Glitch => "cat-glitch",
        Category::Special => "cat-special",
        Category::Halftone => "cat-halftone",
        Category::Text => "cat-text",
        Category::Motion => "cat-motion",
        Category::Film => "cat-film",
        Category::Generate => "cat-generate",
        Category::Print => "cat-print",
        Category::Glass => "cat-glass",
        Category::Matter => "cat-matter",
        Category::Growth => "cat-growth",
        Category::Geometry => "cat-geometry",
        Category::Grime => "cat-grime",
    }
}

/// A shortcut as the system names its keys: on macOS Ctrl becomes Cmd and Alt becomes
/// Option (egui reads the Cmd key wherever the app asks for Ctrl).
pub fn keys(s: &str) -> String {
    keys_for(s, cfg!(target_os = "macos"))
}

fn keys_for(s: &str, mac: bool) -> String {
    if mac {
        s.replace("Ctrl+", "Cmd+").replace("Alt+", "Option+")
    } else {
        s.to_string()
    }
}

/// The translation key of a control label: "Error Reduction" → "ctl-error-reduction".
pub fn ctl_key(label: &str) -> String {
    let mut s = String::from("ctl-");
    let mut dash = false;
    for ch in label.chars() {
        if ch.is_ascii_alphanumeric() {
            if dash && !s.ends_with('-') {
                s.push('-');
            }
            dash = false;
            s.push(ch.to_ascii_lowercase());
        } else {
            dash = true;
        }
    }
    s
}

/// What a setting does, for the less obvious ones: `does-<effect>-<label>` for one effect,
/// else `does-<label>` (the label as in [`ctl_key`]); `None` when there is no such text.
pub fn ctl_help(t: &I18n, effect: &str, label: &str) -> Option<String> {
    let k = ctl_key(label);
    let name = &k["ctl-".len()..];
    [format!("does-{effect}-{name}"), format!("does-{name}")]
        .into_iter()
        .map(|key| (t.tr(&key), key))
        .find(|(v, key)| v != key)
        .map(|(v, _)| v)
}

/// Help for the label of the next slider drawn in this frame (it is taken by that slider).
pub fn next_slider_help(ui: &egui::Ui, help: Option<String>) {
    let id = egui::Id::unique(SLIDER_HELP);
    ui.ctx().data_mut(|m| match help {
        Some(h) => {
            m.insert_temp(id, h);
        }
        None => {
            m.remove::<String>(id);
        }
    });
}

const SLIDER_HELP: &str = "slider-help";

/// The translated control label (or the original if there is no key).
pub fn ctl_label(t: &I18n, label: &str) -> String {
    let k = ctl_key(label);
    let v = t.tr(&k);
    if v == k { label.to_string() } else { v }
}

/// A translated list option: "blocks" → `val-blocks` (or the option itself if there is no key).
pub fn opt_label(t: &I18n, o: &str) -> String {
    // An own SVG shape is shown by its file name.
    if let Some(stem) = o.strip_prefix(gc_algos::motion::shapes::USER_PREFIX) {
        return stem.to_string();
    }
    let k = format!("val-{o}");
    let v = t.tr(&k);
    if v == k { o.to_string() } else { v }
}

/// The translated effect description.
pub fn fx_description(t: &I18n, m: &gc_algos::EffectMeta) -> String {
    let k = format!("fxd-{}", m.id);
    let v = t.tr(&k);
    if v == k { m.description.to_string() } else { v }
}

/// "ColorDodge" → "blend-color-dodge".
pub fn blend_key(b: BlendMode) -> String {
    let mut s = String::from("blend");
    for ch in format!("{b:?}").chars() {
        if ch.is_uppercase() {
            s.push('-');
        }
        s.push(ch.to_ascii_lowercase());
    }
    s
}

pub fn blend_combo(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    t: &I18n,
    v: &mut BlendMode,
) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(t.tr(&blend_key(*v)))
        .width(ui.available_width())
        .show_ui(ui, |ui| {
            for (i, b) in BlendMode::ALL.into_iter().enumerate() {
                // Groups: normal · blending · difference · component.
                if matches!(i, 1 | 10 | 12) {
                    ui.separator();
                }
                ui.selectable_value(v, b, t.tr(&blend_key(b)));
            }
        });
}

/// A "name — control" grid with full-width sliders.
pub fn grid(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    add: impl FnOnce(&mut egui::Ui),
) {
    egui::Grid::new(id)
        .num_columns(2)
        .spacing([8.0, 4.0])
        .min_col_width(70.0)
        .show(ui, add);
}

fn slider_width(ui: &mut egui::Ui) {
    ui.spacing_mut().slider_width = (ui.available_width() - 64.0).max(60.0);
}

/// A slider without a default value (reset is unavailable).
pub fn slider(
    ui: &mut egui::Ui,
    label: &str,
    v: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    step: f64,
) {
    let mut x = *v as f64;
    let r = *range.start() as f64..=*range.end() as f64;
    if slider_core(ui, label, &mut x, r, step, "", None) {
        *v = x as f32;
    }
}

/// A slider with a default value: double-clicking it or its label resets it,
/// dragging the label changes it (Shift — fine).
pub fn slider_d(
    ui: &mut egui::Ui,
    label: &str,
    v: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    step: f64,
    default: f32,
) {
    let mut x = *v as f64;
    let r = *range.start() as f64..=*range.end() as f64;
    if slider_core(ui, label, &mut x, r, step, "", Some(default as f64)) {
        *v = x as f32;
    }
}

pub fn slider_f64(
    ui: &mut egui::Ui,
    label: &str,
    v: &mut f64,
    range: std::ops::RangeInclusive<f64>,
    step: f64,
    suffix: &str,
) {
    slider_core(ui, label, v, range, step, suffix, None);
}

pub fn slider_f64_d(
    ui: &mut egui::Ui,
    label: &str,
    v: &mut f64,
    range: std::ops::RangeInclusive<f64>,
    step: f64,
    suffix: &str,
    default: f64,
) {
    slider_core(ui, label, v, range, step, suffix, Some(default));
}

/// A slider row whose typed or scrubbed value may leave the slider range, up to `limits`
/// (as in motion graphics apps: the slider covers the usual values, the number goes further).
/// The grid row is left open for one more cell (the key button).
#[allow(clippy::too_many_arguments)]
pub fn slider_wide(
    ui: &mut egui::Ui,
    label: &str,
    v: &mut f64,
    range: std::ops::RangeInclusive<f64>,
    limits: (f64, f64),
    step: f64,
    suffix: &str,
    default: f64,
    trailing: impl FnOnce(&mut egui::Ui),
) -> bool {
    slider_limits(
        ui,
        label,
        v,
        range,
        limits,
        step,
        suffix,
        Some(default),
        true,
        Some(Box::new(trailing)),
    )
}

/// A "label — slider" grid row. Returns whether the value changed.
fn slider_core(
    ui: &mut egui::Ui,
    label: &str,
    v: &mut f64,
    range: std::ops::RangeInclusive<f64>,
    step: f64,
    suffix: &str,
    default: Option<f64>,
) -> bool {
    let limits = (*range.start(), *range.end());
    slider_limits(
        ui, label, v, range, limits, step, suffix, default, false, None,
    )
}

/// Like [`slider_d`], and the number may be typed past the slider ends, up to `limits`.
pub fn slider_to(
    ui: &mut egui::Ui,
    label: &str,
    v: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    step: f64,
    default: f32,
    limits: (f32, f32),
) {
    let mut x = *v as f64;
    let r = *range.start() as f64..=*range.end() as f64;
    let l = (limits.0 as f64, limits.1 as f64);
    let d = Some(default as f64);
    if slider_limits(ui, label, &mut x, r, l, step, "", d, true, None) {
        *v = x as f32;
    }
}

/// Widgets drawn after a slider, in its grid cell.
type Trailing<'a> = Box<dyn FnOnce(&mut egui::Ui) + 'a>;

/// `v` without the tail an `f32` or a chain of steps leaves (0.30000001192 → 0.3).
fn tidy(v: f64) -> f64 {
    (v * 1e6).round() / 1e6
}

/// A number as typed by hand: spaces, a decimal comma, a unit after it and a long minus are fine.
fn parse_number(s: &str) -> Option<f64> {
    let s: String = s
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c {
            ',' => '.',
            '−' | '–' => '-',
            c => c,
        })
        .collect();
    let s = s.trim_end_matches(|c: char| !c.is_ascii_digit() && c != '.');
    s.parse().ok().filter(|v: &f64| v.is_finite())
}

/// `exact` — a typed number is taken as it is (within `limits`), not on the slider's steps.
#[allow(clippy::too_many_arguments)]
fn slider_limits(
    ui: &mut egui::Ui,
    label: &str,
    v: &mut f64,
    range: std::ops::RangeInclusive<f64>,
    limits: (f64, f64),
    step: f64,
    suffix: &str,
    default: Option<f64>,
    exact: bool,
    trailing: Option<Trailing<'_>>,
) -> bool {
    let start = *range.start();
    let wide = limits.0 < start || limits.1 > *range.end();
    let (lo, hi) = (limits.0.min(start), limits.1.max(*range.end()));
    let soft = (*range.end() - start).max(1e-9);
    let on_step = |x: f64| {
        if step > 0.0 {
            start + ((x - start) / step).round() * step
        } else {
            x
        }
    };
    let snap = |x: f64| tidy(on_step(x).clamp(lo, hi));
    let was = tidy(*v);
    let mut x = was;
    let help = ui.ctx().data_mut(|m| {
        let id = egui::Id::unique(SLIDER_HELP);
        let h = m.get_temp::<String>(id);
        m.remove::<String>(id);
        h
    });
    let lab = ui.add(egui::Label::new(label).sense(if default.is_some() {
        egui::Sense::click_and_drag()
    } else {
        egui::Sense::hover()
    }));
    let lab = match (&help, default) {
        (Some(h), None) => lab.on_hover_text(h),
        _ => lab,
    };
    if let Some(d) = default {
        let how = ui.ctx().data(|m| {
            m.get_temp::<String>(egui::Id::unique(SLIDER_TIP))
                .unwrap_or_default()
        });
        let lab = lab
            .on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
            .on_hover_ui(|ui| {
                ui.set_max_width(320.0);
                if let Some(h) = &help {
                    ui.label(h);
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(&how)
                            .small()
                            .color(crate::theme::TEXT_DIM),
                    );
                } else {
                    ui.label(&how);
                }
            });
        if lab.dragged() {
            let fine = ui.input(|i| i.modifiers.shift);
            let k = soft / if fine { 2000.0 } else { 200.0 };
            // Accumulate the fractional part so slow movement changes the value too.
            let id = lab.id.with("scrub");
            let acc: f64 = ui.data(|m| m.get_temp(id)).unwrap_or(x);
            let next = (acc + lab.drag_delta().x as f64 * k).clamp(lo, hi);
            ui.data_mut(|m| m.insert_temp(id, next));
            x = snap(next);
        } else if lab.drag_stopped() {
            ui.data_mut(|m| m.remove::<f64>(lab.id.with("scrub")));
        }
        if lab.double_clicked() {
            x = d;
        }
    }
    slider_width(ui);
    let row = |ui: &mut egui::Ui, x: &mut f64| {
        let shift = ui.input(|i| i.modifiers.shift);
        let mut at = *x;
        let mut s = egui::Slider::new(&mut at, range)
            .show_value(false)
            .clamping(egui::SliderClamping::Never);
        if step > 0.0 {
            s = s.step_by(step);
        }
        let bar = ui.add(s);
        // The slider puts its value on a step every frame, also when nobody touches it: only a
        // real move counts, so a number typed between the steps stays.
        let held = bar.dragged() || bar.clicked() || bar.is_pointer_button_down_on();
        if held || (bar.changed() && (at - on_step(*x)).abs() > 1e-9) {
            *x = snap(at);
        }
        let mut n = *x;
        let number = ui.add(
            egui::DragValue::new(&mut n)
                .range(lo..=hi)
                .speed(if step > 0.0 { step } else { soft / 200.0 })
                .suffix(suffix)
                .custom_formatter(|v, _| fmt_num(v))
                .custom_parser(parse_number),
        );
        // A click into the field and out of it gives back the number as shown, maybe rounded:
        // that is not a change.
        if n != *x && Some(n) != parse_number(&fmt_num(*x)) {
            // Dragged by its steps, with Shift — freely; typed — as it is.
            let free = exact && (shift || !number.dragged());
            *x = if free { n.clamp(lo, hi) } else { snap(n) };
        }
        (bar, number)
    };
    let (bar, number) = ui
        .horizontal(|ui| match trailing {
            // In the same grid cell: a third column would start past the widest row.
            Some(f) => {
                let w = &mut ui.spacing_mut().slider_width;
                *w = (*w - 24.0).max(60.0);
                let r = row(ui, &mut x);
                // Flush right, so the buttons line up whatever the width of the number.
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), f);
                r
            }
            None => row(ui, &mut x),
        })
        .inner;
    if wide && (bar.hovered() || number.hovered()) {
        let tip = ui.ctx().data(|m| {
            m.get_temp::<String>(egui::Id::unique(WIDE_TIP))
                .unwrap_or_default()
        });
        if !tip.is_empty() {
            (bar.clone() | number.clone()).on_hover_text(format!(
                "{tip} {}…{}",
                fmt_num(lo),
                fmt_num(hi)
            ));
        }
    }
    if let Some(d) = default
        && bar.double_clicked()
    {
        x = d;
    }
    ui.end_row();
    // Write back only a real change: anything else would be an extra history step.
    if x != was {
        *v = x;
        true
    } else {
        false
    }
}

/// The egui temp data key with the translated tooltip for slider labels
/// ("Drag to change, double-click to reset"); `ui::show` sets it every frame.
pub const SLIDER_TIP: &str = "slider-tip";

/// The egui temp data key with the translated tooltip for sliders whose number may go past
/// the slider ("Type a value from"); `ui::show` sets it every frame.
pub const WIDE_TIP: &str = "slider-wide-tip";

/// A number for a field next to a slider: six digits are enough to see, and a longer one
/// (a value between two keys: 393.333334) would run over the key button.
fn fmt_num(v: f64) -> String {
    let whole = v.abs().max(1.0).log10() as i32 + 1;
    // Under 0.1 the zeros after the point do not count.
    let places = if v.abs() < 0.1 { 6 } else { (6 - whole).max(1) };
    let k = 10f64.powi(places);
    // `+ 0.0`: no "-0".
    format!("{}", (v * k).round() / k + 0.0)
}

/// Labels for [`linked_size`]: width, height and the chain button tooltip.
pub struct SizeLabels<'a> {
    pub width: &'a str,
    pub height: &'a str,
    pub link: &'a str,
}

/// Width and height with a chain button between them, as in photo editors. While linked,
/// changing one side sets the other by `ratio` (width / height). Returns whether a value changed.
#[allow(clippy::too_many_arguments)]
pub fn linked_size(
    ui: &mut egui::Ui,
    w: &mut f64,
    h: &mut f64,
    linked: &mut bool,
    ratio: f64,
    range: std::ops::RangeInclusive<f64>,
    suffix: &str,
    decimals: usize,
    labels: &SizeLabels,
) -> bool {
    fn field<'a>(
        v: &'a mut f64,
        range: &std::ops::RangeInclusive<f64>,
        suffix: &str,
        decimals: usize,
    ) -> egui::DragValue<'a> {
        egui::DragValue::new(v)
            .range(range.clone())
            .suffix(suffix)
            .fixed_decimals(decimals)
            .speed(if decimals > 0 { 0.5 } else { 1.0 })
    }
    let round = |v: f64| {
        let k = 10f64.powi(decimals as i32);
        ((v * k).round() / k).clamp(*range.start(), *range.end())
    };
    let mut changed = false;
    ui.horizontal(|ui| {
        let rw = ui
            .add(field(w, &range, suffix, decimals))
            .on_hover_text(labels.width);
        if chain_button(ui, *linked, labels.link).clicked() {
            *linked = !*linked;
            if *linked {
                *h = round(*w / ratio);
                changed = true;
            }
        }
        let rh = ui
            .add(field(h, &range, suffix, decimals))
            .on_hover_text(labels.height);
        if rw.changed() {
            if *linked {
                *h = round(*w / ratio);
            }
            changed = true;
        } else if rh.changed() {
            if *linked {
                *w = round(*h * ratio);
            }
            changed = true;
        }
    });
    changed
}

/// A chain icon button: two links joined (linked) or apart (not linked).
fn chain_button(ui: &mut egui::Ui, linked: bool, tip: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(22.0, 20.0), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, linked, tip));
    let v = ui.style().interact_selectable(&resp, linked);
    ui.painter().rect(
        rect,
        3.0,
        v.weak_bg_fill,
        v.bg_stroke,
        egui::StrokeKind::Inside,
    );
    let c = rect.center();
    let stroke = egui::Stroke::new(1.6, v.fg_stroke.color);
    // Each link is a stadium (a capsule) at 45°; apart, they are pulled away from each other.
    let dir = egui::vec2(1.0, -1.0).normalized();
    let side = egui::vec2(dir.y, -dir.x);
    let (half, r) = (2.6, 2.3);
    let gap = if linked { 3.0 } else { 4.6 };
    for k in [-1.0f32, 1.0] {
        let o = c + dir * (k * gap);
        let mut pts = Vec::with_capacity(20);
        for (end, from) in [(1.0f32, -1.0f32), (-1.0, 1.0)] {
            let e = o + dir * (end * half);
            for i in 0..=8 {
                let a = std::f32::consts::PI * i as f32 / 8.0;
                let (sn, cs) = a.sin_cos();
                pts.push(e + side * (from * r * cs) + dir * (end * r * sn));
            }
        }
        ui.painter().add(egui::Shape::closed_line(pts, stroke));
    }
    resp.on_hover_text(tip)
}

/// An ℹ icon with an explanation on hover (instead of small text under the field).
pub fn info(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(
        egui::Label::new(egui::RichText::new(super::icons::INFO).color(crate::theme::TEXT_DIM))
            .sense(egui::Sense::hover()),
    )
    .on_hover_text(text)
}

/// An Inspector section: the heading (with ℹ and "⟲ reset" if given), the expanded state
/// is remembered by `id`. Returns `true` if "⟲" was pressed.
pub fn section(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    title: &str,
    default_open: bool,
    tip: Option<&str>,
    reset_tip: Option<&str>,
    body: impl FnOnce(&mut egui::Ui),
) -> bool {
    section_with(ui, id, title, default_open, tip, reset_tip, |_| {}, body)
}

/// Like [`section`], but with extra buttons in the heading (on the right, left of "⟲").
#[allow(clippy::too_many_arguments)]
pub fn section_with(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    title: &str,
    default_open: bool,
    tip: Option<&str>,
    reset_tip: Option<&str>,
    actions: impl FnOnce(&mut egui::Ui),
    body: impl FnOnce(&mut egui::Ui),
) -> bool {
    let id = ui.make_persistent_id(id);
    let mut reset = false;
    let mut title_clicked = false;
    let mut header = egui::collapsing_header::CollapsingState::load_with_default_open(
        ui.ctx(),
        id,
        default_open,
    )
    .show_header(ui, |ui| {
        // A click on the name also expands / collapses the section.
        title_clicked = ui
            .add(egui::Label::new(egui::RichText::new(title).strong()).sense(egui::Sense::click()))
            .clicked();
        if let Some(t) = tip {
            info(ui, t);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if let Some(rt) = reset_tip {
                reset = ui
                    .add(egui::Button::new(super::icons::RESET).frame(false))
                    .on_hover_text(rt)
                    .clicked();
            }
            actions(ui);
        });
    });
    if title_clicked {
        header.toggle();
    }
    header.body(body);
    reset
}

pub fn check(ui: &mut egui::Ui, label: &str, v: &mut bool) {
    check_help(ui, label, v, None);
}

/// A checkbox row with what it does on hover.
pub fn check_help(ui: &mut egui::Ui, label: &str, v: &mut bool, help: Option<&str>) {
    ui.label("");
    let r = ui.checkbox(v, label);
    if let Some(h) = help {
        r.on_hover_text(h);
    }
    ui.end_row();
}

pub fn color(ui: &mut egui::Ui, label: &str, c: &mut Rgb) {
    ui.label(label);
    let mut a = [c.0, c.1, c.2];
    if super::color_picker::edit_srgb(ui, &mut a).changed() {
        *c = Rgb(a[0], a[1], a[2]);
    }
    ui.end_row();
}

/// Adjustment controls (adjustment layer, Pre-adjust, Post-adjust).
pub fn adjustments(ui: &mut egui::Ui, id: &str, t: &I18n, a: &mut Adjustments) {
    grid(ui, id, |ui| {
        check(ui, &t.tr("adj-enabled"), &mut a.enabled);
    });
    ui.add_enabled_ui(a.enabled, |ui| adjustment_values(ui, id, t, a));
}

/// Adjustment sliders without the "Enabled" switch.
pub fn adjustment_values(ui: &mut egui::Ui, id: &str, t: &I18n, a: &mut Adjustments) {
    use gc_core::fx::reach;
    let d = Adjustments::default();
    {
        grid(ui, (id, "values"), |ui| {
            slider_to(
                ui,
                &t.tr("adj-brightness"),
                &mut a.brightness,
                0.0..=200.0,
                1.0,
                d.brightness,
                reach::PERCENT,
            );
            slider_to(
                ui,
                &t.tr("adj-contrast"),
                &mut a.contrast,
                0.0..=200.0,
                1.0,
                d.contrast,
                reach::PERCENT,
            );
            slider_to(
                ui,
                &t.tr("adj-saturation"),
                &mut a.saturation,
                0.0..=200.0,
                1.0,
                d.saturation,
                reach::PERCENT,
            );
            slider_to(
                ui,
                &t.tr("adj-hue"),
                &mut a.hue,
                0.0..=360.0,
                1.0,
                d.hue,
                reach::ANGLE,
            );
            slider_to(
                ui,
                &t.tr("adj-gamma"),
                &mut a.gamma,
                10.0..=300.0,
                1.0,
                d.gamma,
                reach::GAMMA,
            );
            slider_to(
                ui,
                &t.tr("adj-shadows"),
                &mut a.shadows,
                0.0..=100.0,
                1.0,
                d.shadows,
                reach::PERCENT,
            );
            slider_to(
                ui,
                &t.tr("adj-midtones"),
                &mut a.midtones,
                0.0..=100.0,
                1.0,
                d.midtones,
                reach::PERCENT,
            );
            slider_to(
                ui,
                &t.tr("adj-highlights"),
                &mut a.highlights,
                0.0..=100.0,
                1.0,
                d.highlights,
                reach::PERCENT,
            );
            slider_to(
                ui,
                &t.tr("adj-blur"),
                &mut a.blur,
                0.0..=200.0,
                1.0,
                d.blur,
                reach::BLUR,
            );
            slider_to(
                ui,
                &t.tr("adj-sharpen"),
                &mut a.sharpen,
                0.0..=100.0,
                1.0,
                d.sharpen,
                reach::PERCENT,
            );
            slider_to(
                ui,
                &t.tr("adj-denoise"),
                &mut a.denoise,
                0.0..=100.0,
                1.0,
                d.denoise,
                reach::SHARE,
            );
            check(ui, &t.tr("adj-invert"), &mut a.invert);
            check(ui, &t.tr("adj-grayscale"), &mut a.grayscale);
            check(ui, &t.tr("adj-threshold"), &mut a.threshold);
            if a.threshold {
                slider_to(
                    ui,
                    &t.tr("adj-threshold-level"),
                    &mut a.threshold_level,
                    0.0..=100.0,
                    1.0,
                    d.threshold_level,
                    reach::PERCENT,
                );
                slider_to(
                    ui,
                    &t.tr("adj-threshold-smoothing"),
                    &mut a.threshold_smoothing,
                    0.0..=100.0,
                    1.0,
                    d.threshold_smoothing,
                    reach::SOFT,
                );
            }
        });
    }
    egui::CollapsingHeader::new(egui::RichText::new(t.tr("curves-title")).strong())
        .id_salt((id, "curves"))
        .default_open(!a.curves.is_identity())
        .show(ui, |ui| super::curves::editor(ui, id, t, &mut a.curves));
}

/// The palette colour strip.
pub fn swatches(ui: &mut egui::Ui, colors: &[Rgb]) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, 12.0), egui::Sense::hover());
    strip(ui.painter(), rect, colors, false);
}

/// Colours side by side over `rect`; `smooth` — running into one another.
pub fn strip(painter: &egui::Painter, rect: egui::Rect, colors: &[Rgb], smooth: bool) {
    let n = colors.len();
    if n == 0 || !painter.clip_rect().intersects(rect) {
        return;
    }
    let col = |i: usize| egui::Color32::from_rgb(colors[i].0, colors[i].1, colors[i].2);
    let smooth = smooth && n > 1;
    let parts = if smooth { n - 1 } else { n };
    let mut m = egui::Mesh::default();
    for i in 0..parts {
        let x = |k: usize| rect.left() + rect.width() * k as f32 / parts as f32;
        let (a, b) = (col(i), col(if smooth { i + 1 } else { i }));
        let v = m.vertices.len() as u32;
        m.colored_vertex(egui::pos2(x(i), rect.top()), a);
        m.colored_vertex(egui::pos2(x(i + 1), rect.top()), b);
        m.colored_vertex(egui::pos2(x(i + 1), rect.bottom()), b);
        m.colored_vertex(egui::pos2(x(i), rect.bottom()), a);
        m.add_triangle(v, v + 1, v + 2);
        m.add_triangle(v, v + 2, v + 3);
    }
    painter.add(egui::Shape::mesh(m));
}

/// The width of the colours in a list row.
const ROW_STRIP: f32 = 84.0;

/// A list row with the colours it stands for before its name. `colors` empty — an equal gap,
/// so the names line up.
pub fn color_row(
    ui: &mut egui::Ui,
    on: bool,
    name: &str,
    colors: &[Rgb],
    smooth: bool,
) -> egui::Response {
    let pad = ui.spacing().button_padding;
    let galley = ui.painter().layout_no_wrap(
        name.to_owned(),
        egui::TextStyle::Button.resolve(ui.style()),
        egui::Color32::PLACEHOLDER,
    );
    let gap = 8.0;
    let need = pad.x * 2.0 + ROW_STRIP + gap + galley.size().x;
    let h = (galley.size().y + pad.y * 2.0).max(ui.spacing().interact_size.y);
    let size = egui::vec2(ui.available_width().max(need), h);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let enabled = ui.is_enabled();
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, on, name));
    if ui.is_rect_visible(rect) {
        let vis = ui.style().interact_selectable(&resp, on);
        if on || resp.hovered() || resp.has_focus() {
            ui.painter()
                .rect_filled(rect, vis.corner_radius, vis.weak_bg_fill);
        }
        let bar = egui::Rect::from_min_size(
            egui::pos2(rect.left() + pad.x, rect.center().y - 5.0),
            egui::vec2(ROW_STRIP, 10.0),
        );
        strip(ui.painter(), bar, colors, smooth);
        let at = egui::pos2(bar.right() + gap, rect.center().y - galley.size().y / 2.0);
        ui.painter().galley(at, galley, vis.text_color());
    }
    resp
}

/// The colours of the choice inside a closed list, before its arrow.
pub fn combo_strip(ui: &egui::Ui, combo: egui::Rect, colors: &[Rgb], smooth: bool) {
    let arrow = ui.spacing().icon_width + ui.spacing().button_padding.x * 2.0;
    let w = (combo.width() * 0.3).min(56.0);
    let bar = egui::Rect::from_min_size(
        egui::pos2(combo.right() - arrow - w, combo.center().y - 4.0),
        egui::vec2(w, 8.0),
    );
    strip(ui.painter(), bar, colors, smooth);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_next_to_sliders_are_short_and_typed_ones_whole() {
        for (v, text) in [
            (393.333334, "393.333"),
            (359.999993, "360"),
            (-0.0000001, "0"),
            (0.30000001192, "0.3"),
            (1.0 / 3.0, "0.33333"),
            (0.0375, "0.0375"),
            (0.000125, "0.000125"),
            (-3.25, "-3.25"),
            (250.5, "250.5"),
            (-1234.56, "-1234.56"),
            (123456.5, "123456.5"),
            (1000.0, "1000"),
            (0.0, "0"),
        ] {
            assert_eq!(fmt_num(v), text);
        }
    }

    #[test]
    fn every_setting_help_belongs_to_a_setting() {
        let names: std::collections::HashSet<String> = gc_algos::all()
            .iter()
            .flat_map(|e| {
                e.meta().controls.iter().flat_map(move |c| {
                    let k = ctl_key(c.label)["ctl-".len()..].to_string();
                    [k.clone(), format!("{}-{k}", e.meta().id)]
                })
            })
            .collect();
        let en = include_str!("../../locales/en.ftl");
        let keys: Vec<&str> = en
            .lines()
            .filter_map(|l| l.strip_prefix("does-")?.split_once(" = ").map(|x| x.0))
            .collect();
        assert!(keys.len() > 40);
        for k in keys {
            assert!(names.contains(k), "does-{k} is for no setting");
        }
        let t = I18n::new(crate::i18n::Lang::En);
        assert!(ctl_help(&t, "floyd-steinberg", "Serpentine Scan").is_some());
        assert!(ctl_help(&t, "ascii", "Detail").unwrap().contains("shape"));
        assert_eq!(
            ctl_help(&t, "floyd-steinberg", "Opacity"),
            None,
            "plain settings need none"
        );
    }

    /// Type `text` into the slider's number box; returns the value after.
    fn type_into_wide_slider(text: &str) -> f64 {
        use egui_kittest::kittest::Queryable;
        let v = std::rc::Rc::new(std::cell::Cell::new(1.0f64));
        let vv = v.clone();
        let mut h = egui_kittest::Harness::builder()
            .with_accessibility_check(false)
            .build_ui(move |ui| {
                let mut x = vv.get();
                egui::Grid::new("g").show(ui, |ui| {
                    slider_wide(
                        ui,
                        "Speed",
                        &mut x,
                        -5.0..=6.0,
                        (-100.0, 100.0),
                        1.0,
                        "",
                        1.0,
                        |_| {},
                    );
                });
                vv.set(x);
            });
        h.run();
        h.get_by_role(egui::Role::SpinButton).click();
        h.run();
        h.get_by_role(egui::Role::SpinButton).type_text(text);
        h.run();
        h.key_press(egui::Key::Enter);
        h.run();
        v.get()
    }

    #[test]
    fn wide_slider_takes_numbers_past_its_ends_within_limits() {
        assert_eq!(type_into_wide_slider("40"), 40.0);
        assert_eq!(type_into_wide_slider("-30"), -30.0);
        assert_eq!(type_into_wide_slider("5000"), 100.0);
        // Between the steps of the slider, and as people write numbers.
        assert_eq!(type_into_wide_slider("0.35"), 0.35);
        assert_eq!(type_into_wide_slider("-2,5"), -2.5);
        assert_eq!(type_into_wide_slider("7 %"), 7.0);
        assert_eq!(type_into_wide_slider("abc"), 1.0);
    }

    #[test]
    fn blend_keys_exist_in_locales() {
        let t = I18n::new(crate::i18n::Lang::En);
        for b in BlendMode::ALL {
            let k = blend_key(b);
            assert_ne!(t.tr(&k), k, "missing {k}");
        }
        for c in CATEGORIES {
            assert_ne!(t.tr(category_key(c)), category_key(c));
        }
        for (k, _) in SECTIONS {
            assert_ne!(t.tr(k), k);
        }
        assert_eq!(blend_key(BlendMode::ColorDodge), "blend-color-dodge");
    }

    #[test]
    fn shortcuts_use_mac_key_names_on_mac() {
        assert_eq!(keys_for("Ctrl+Alt+E", true), "Cmd+Option+E");
        assert_eq!(keys_for("Ctrl+Alt+E", false), "Ctrl+Alt+E");
        assert_eq!(keys_for("F1", true), "F1");
    }

    #[test]
    fn every_effect_is_listed_once_in_a_section_and_by_name() {
        // Each effect's category is shown, and only once.
        for e in gc_algos::all() {
            let c = e.meta().category;
            assert_eq!(CATEGORIES.iter().filter(|x| **x == c).count(), 1, "{c:?}");
        }
        let listed: usize = CATEGORIES.iter().map(|c| effects_in(*c).len()).sum();
        assert_eq!(listed, gc_algos::all().len());
        // Sections start in list order, the first one at the top.
        let starts: Vec<usize> = SECTIONS
            .iter()
            .map(|s| CATEGORIES.iter().position(|c| *c == s.1).unwrap())
            .collect();
        assert_eq!(starts[0], 0);
        assert!(starts.windows(2).all(|w| w[0] < w[1]), "{starts:?}");
        let names: Vec<_> = effects_in(gc_algos::Category::Grime)
            .iter()
            .map(|m| m.name)
            .collect();
        assert_eq!(names[..3], ["Craquelure", "Dust & Scratches", "Grime"]);
    }

    #[test]
    fn every_effect_and_control_is_translated() {
        assert_eq!(ctl_key("Min Peak Distance"), "ctl-min-peak-distance");
        let t = I18n::new(crate::i18n::Lang::Uk);
        for e in gc_algos::all() {
            let m = e.meta();
            let k = format!("fxd-{}", m.id);
            assert_ne!(t.tr(&k), k, "missing {k}");
            for c in m.controls {
                let k = ctl_key(c.label);
                assert_ne!(t.tr(&k), k, "missing {k}");
                // The options of new effects are translated (old ones are shown as is).
                if let (gc_algos::Category::Text, gc_core::Control::Dropdown { options, .. }) =
                    (m.category, &c.control)
                {
                    for o in *options {
                        let k = format!("val-{o}");
                        assert_ne!(t.tr(&k), k, "missing {k}");
                    }
                }
            }
        }
    }
}
