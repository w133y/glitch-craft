//! Розділ «Розподіл» у Властивостях і готові інструменти лінзи.
use super::widgets::{self, grid};
use crate::i18n::I18n;
use crate::theme;
use eframe::egui::{self, RichText};
use gc_core::{Adjustments, BlendMode, ColorRamp, Falloff, Shape};
use gc_palette::Rgb;

/// Готові форми розподілу для будь-якого шару.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapePreset {
    Center,
    Vignette,
    TopDown,
    Band,
}

impl ShapePreset {
    pub const ALL: [ShapePreset; 4] = [
        ShapePreset::Center,
        ShapePreset::Vignette,
        ShapePreset::TopDown,
        ShapePreset::Band,
    ];

    pub fn key(self) -> &'static str {
        match self {
            ShapePreset::Center => "fo-preset-center",
            ShapePreset::Vignette => "fo-preset-vignette",
            ShapePreset::TopDown => "fo-preset-top-down",
            ShapePreset::Band => "fo-preset-band",
        }
    }

    pub fn falloff(self) -> Falloff {
        match self {
            ShapePreset::Center => Falloff {
                radius: 0.45,
                spread: 70.0,
                ..Falloff::default()
            },
            ShapePreset::Vignette => Falloff {
                radius: 0.8,
                spread: 70.0,
                invert: true,
                ..Falloff::default()
            },
            ShapePreset::TopDown => Falloff {
                shape: Shape::Linear,
                angle: 90.0,
                radius: 0.6,
                spread: 100.0,
                ..Falloff::default()
            },
            ShapePreset::Band => Falloff {
                shape: Shape::Linear,
                mirror: true,
                angle: 90.0,
                radius: 0.25,
                spread: 70.0,
                ..Falloff::default()
            },
        }
    }
}

/// Інструменти лінзи: шар корекції з готовим розподілом.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LensTool {
    Vignette,
    SpotLight,
    SoftEdges,
    TiltShift,
    ColorGradient,
}

impl LensTool {
    pub const ALL: [LensTool; 5] = [
        LensTool::Vignette,
        LensTool::SpotLight,
        LensTool::SoftEdges,
        LensTool::TiltShift,
        LensTool::ColorGradient,
    ];

    pub fn key(self) -> &'static str {
        match self {
            LensTool::Vignette => "lens-vignette",
            LensTool::SpotLight => "lens-spot",
            LensTool::SoftEdges => "lens-soft-edges",
            LensTool::TiltShift => "lens-tilt-shift",
            LensTool::ColorGradient => "lens-gradient",
        }
    }

    pub fn tip_key(self) -> String {
        format!("{}-tip", self.key())
    }

    /// Корекція й розподіл шару інструмента.
    pub fn layer(self) -> (Adjustments, Falloff) {
        let adj = |f: &dyn Fn(&mut Adjustments)| {
            let mut a = Adjustments::default();
            f(&mut a);
            a
        };
        match self {
            LensTool::Vignette => (
                adj(&|a| {
                    a.brightness = 45.0;
                    a.saturation = 85.0;
                }),
                ShapePreset::Vignette.falloff(),
            ),
            LensTool::SpotLight => (
                adj(&|a| {
                    a.brightness = 135.0;
                    a.contrast = 105.0;
                }),
                Falloff {
                    center: [0.5, 0.42],
                    radius: 0.35,
                    spread: 85.0,
                    ..Falloff::default()
                },
            ),
            LensTool::SoftEdges => (
                adj(&|a| a.blur = 60.0),
                Falloff {
                    radius: 0.55,
                    spread: 60.0,
                    invert: true,
                    ..Falloff::default()
                },
            ),
            LensTool::TiltShift => (
                adj(&|a| {
                    a.blur = 80.0;
                    a.saturation = 120.0;
                }),
                Falloff {
                    invert: true,
                    ..ShapePreset::Band.falloff()
                },
            ),
            LensTool::ColorGradient => (
                Adjustments::default(),
                Falloff {
                    affects_strength: false,
                    color: ColorRamp {
                        enabled: true,
                        stops: vec![(0.0, Rgb(255, 140, 60)), (1.0, Rgb(60, 90, 220))],
                        blend: BlendMode::SoftLight,
                        opacity: 70.0,
                    },
                    ..ShapePreset::TopDown.falloff()
                },
            ),
        }
    }
}

/// Відсотки з f32 без шуму округлення: змінюємо лише при справжній зміні.
fn pct(
    ui: &mut egui::Ui,
    label: &str,
    v: &mut f32,
    scale: f32,
    range: std::ops::RangeInclusive<f32>,
) {
    let before = (*v * scale).round();
    let mut x = before;
    widgets::slider(ui, label, &mut x, range, 1.0);
    if x != before {
        *v = x / scale;
    }
}

pub fn section(ui: &mut egui::Ui, t: &I18n, layer: gc_core::LayerId, f: &mut Option<Falloff>) {
    // Стан розгорнутості — свій для кожного шару: новий інструмент лінзи відкривається одразу.
    egui::CollapsingHeader::new(RichText::new(t.tr("fo-title")).strong())
        .id_salt(("falloff", layer))
        .default_open(f.is_some())
        .show(ui, |ui| body(ui, t, f));
}

fn body(ui: &mut egui::Ui, t: &I18n, f: &mut Option<Falloff>) {
    ui.label(
        RichText::new(t.tr("fo-hint"))
            .small()
            .color(theme::TEXT_DIM),
    );
    ui.horizontal_wrapped(|ui| {
        for p in ShapePreset::ALL {
            if ui.small_button(t.tr(p.key())).clicked() {
                // Колір за відстанню, якщо вже налаштований, лишається.
                let color = f.as_ref().map(|o| o.color.clone());
                let mut n = p.falloff();
                if let Some(c) = color {
                    n.color = c;
                }
                *f = Some(n);
            }
        }
    });
    let Some(fo) = f.as_mut() else {
        return;
    };
    let mut remove = false;
    grid(ui, "fo-main", |ui| {
        widgets::check(ui, &t.tr("fo-enabled"), &mut fo.enabled);
        ui.label(t.tr("fo-shape"));
        ui.horizontal(|ui| {
            ui.selectable_value(&mut fo.shape, Shape::Radial, t.tr("fo-radial"));
            ui.selectable_value(&mut fo.shape, Shape::Linear, t.tr("fo-linear"));
        });
        ui.end_row();
        pct(ui, &t.tr("fo-radius"), &mut fo.radius, 100.0, 1.0..=200.0);
        widgets::slider(ui, &t.tr("fo-spread"), &mut fo.spread, 0.0..=100.0, 1.0);
        if fo.shape == Shape::Radial {
            pct(ui, &t.tr("fo-aspect"), &mut fo.aspect, 100.0, 20.0..=500.0);
        }
        widgets::slider(ui, &t.tr("fo-angle"), &mut fo.angle, 0.0..=360.0, 1.0);
        pct(
            ui,
            &t.tr("fo-center-x"),
            &mut fo.center[0],
            100.0,
            -100.0..=200.0,
        );
        pct(
            ui,
            &t.tr("fo-center-y"),
            &mut fo.center[1],
            100.0,
            -100.0..=200.0,
        );
        if fo.shape == Shape::Linear {
            widgets::check(ui, &t.tr("fo-mirror"), &mut fo.mirror);
        }
        widgets::check(ui, &t.tr("fo-invert"), &mut fo.invert);
        widgets::check(ui, &t.tr("fo-strength"), &mut fo.affects_strength);
    });
    ui.separator();
    ui.checkbox(
        &mut fo.color.enabled,
        RichText::new(t.tr("fo-color")).strong(),
    )
    .on_hover_text(t.tr("fo-color-tip"));
    if fo.color.enabled {
        ramp(ui, t, &mut fo.color);
    }
    ui.add_space(4.0);
    if ui.small_button(t.tr("fo-remove")).clicked() {
        remove = true;
    }
    if remove {
        *f = None;
    }
}

/// Редактор градієнта: зупинки (колір і позиція), режим і сила.
fn ramp(ui: &mut egui::Ui, t: &I18n, r: &mut ColorRamp) {
    // Смужка-прев'ю градієнта.
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, 14.0), egui::Sense::hover());
    let n = 48;
    for i in 0..n {
        let c = r.at(i as f32 / (n - 1) as f32);
        let x0 = rect.left() + rect.width() * i as f32 / n as f32;
        let x1 = rect.left() + rect.width() * (i + 1) as f32 / n as f32 + 0.5;
        ui.painter().rect_filled(
            egui::Rect::from_x_y_ranges(x0..=x1, rect.y_range()),
            0.0,
            egui::Color32::from_rgb(
                (c[0] * 255.0) as u8,
                (c[1] * 255.0) as u8,
                (c[2] * 255.0) as u8,
            ),
        );
    }
    let mut del = None;
    let count = r.stops.len();
    grid(ui, "fo-ramp", |ui| {
        for (i, (pos, col)) in r.stops.iter_mut().enumerate() {
            let mut a = [col.0, col.1, col.2];
            if ui.color_edit_button_srgb(&mut a).changed() {
                *col = Rgb(a[0], a[1], a[2]);
            }
            ui.horizontal(|ui| {
                let before = (*pos * 100.0).round();
                let mut x = before;
                ui.spacing_mut().slider_width = (ui.available_width() - 90.0).max(40.0);
                ui.add(
                    egui::Slider::new(&mut x, 0.0..=100.0)
                        .step_by(1.0)
                        .suffix(" %"),
                );
                if x != before {
                    *pos = x / 100.0;
                }
                if count > 2
                    && ui
                        .small_button("🗑")
                        .on_hover_text(t.tr("fo-stop-remove"))
                        .clicked()
                {
                    del = Some(i);
                }
            });
            ui.end_row();
        }
    });
    if let Some(i) = del {
        r.stops.remove(i);
    }
    // Позиції можуть перехреститися під час перетягування — тримаємо порядок.
    r.stops.sort_by(|a, b| a.0.total_cmp(&b.0));
    if r.stops.len() < gc_core::falloff::MAX_STOPS && ui.small_button(t.tr("fo-stop-add")).clicked()
    {
        // Нова зупинка посередині найширшого проміжку.
        let (i, gap) = r
            .stops
            .windows(2)
            .enumerate()
            .map(|(i, w)| (i, w[1].0 - w[0].0))
            .fold((0, -1.0), |a, b| if b.1 > a.1 { b } else { a });
        let p = r.stops[i].0 + gap / 2.0;
        let c = r.at(p);
        let px = |v: f32| (v * 255.0).round() as u8;
        r.stops
            .insert(i + 1, (p, Rgb(px(c[0]), px(c[1]), px(c[2]))));
    }
    grid(ui, "fo-ramp-mix", |ui| {
        ui.label(t.tr("fo-color-blend"));
        widgets::blend_combo(ui, "fo-color-blend", t, &mut r.blend);
        ui.end_row();
        widgets::slider(
            ui,
            &t.tr("fo-color-opacity"),
            &mut r.opacity,
            0.0..=100.0,
            1.0,
        );
    });
}

/// Ручка розподілу на полотні.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    Center,
    Radius,
    Spread,
}

/// Перетягування ручки: шар, ручка, центр на початку, точка натискання (пікселі документа).
#[derive(Clone, Copy, Debug)]
pub struct HandleDrag {
    pub id: gc_core::LayerId,
    pub handle: Handle,
    start: [f32; 2],
    origin: [f32; 2],
}

/// Положення ручок у пікселях документа.
struct Frame {
    c: [f32; 2],
    u: [f32; 2],
    v: [f32; 2],
    r: f32,
    half_diag: f32,
    w: f32,
    h: f32,
}

impl Frame {
    fn new(f: &Falloff, w: u32, h: u32) -> Self {
        let (w, h) = (w as f32, h as f32);
        let half_diag = (w * w + h * h).sqrt() / 2.0;
        let (sin, cos) = f.angle.to_radians().sin_cos();
        Self {
            c: [f.center[0] * w, f.center[1] * h],
            u: [cos, sin],
            v: [-sin, cos],
            r: (f.radius * half_diag).max(0.5),
            half_diag,
            w,
            h,
        }
    }

    fn at(&self, du: f32, dv: f32) -> [f32; 2] {
        [
            self.c[0] + self.u[0] * du + self.v[0] * dv,
            self.c[1] + self.u[1] * du + self.v[1] * dv,
        ]
    }

    /// Координати точки відносно центру вздовж u і v.
    fn local(&self, q: [f32; 2]) -> (f32, f32) {
        let (dx, dy) = (q[0] - self.c[0], q[1] - self.c[1]);
        (
            dx * self.u[0] + dy * self.u[1],
            dx * self.v[0] + dy * self.v[1],
        )
    }

    fn feather(f: &Falloff) -> f32 {
        (f.spread / 100.0).clamp(0.0, 1.0)
    }

    /// Ручки (доки) з поправкою `off` для лінійної ручки розсіяння, щоб не лягала на центр.
    fn handles(&self, f: &Falloff, off: f32) -> [(Handle, [f32; 2]); 3] {
        let fe = Self::feather(f);
        let (radius, spread) = match (f.shape, f.mirror) {
            (Shape::Radial, _) => (
                self.at(self.r * f.aspect, 0.0),
                self.at(0.0, self.r * (1.0 - fe)),
            ),
            (Shape::Linear, true) => (self.at(self.r, 0.0), self.at(self.r * (1.0 - fe), off)),
            (Shape::Linear, false) => (
                self.at(self.r, 0.0),
                self.at(self.r * (1.0 - 2.0 * fe), off),
            ),
        };
        [
            (Handle::Center, self.c),
            (Handle::Radius, radius),
            (Handle::Spread, spread),
        ]
    }

    /// Змінити розподіл, коли ручку `h` перетягнуто в точку `q`.
    fn apply(&self, f: &mut Falloff, h: Handle, q: [f32; 2]) {
        match h {
            Handle::Center => {}
            Handle::Radius => {
                let (dx, dy) = (q[0] - self.c[0], q[1] - self.c[1]);
                let len = (dx * dx + dy * dy).sqrt();
                f.angle = dy.atan2(dx).to_degrees().rem_euclid(360.0).round();
                let scale = if f.shape == Shape::Radial {
                    f.aspect
                } else {
                    1.0
                };
                f.radius = (len / scale / self.half_diag).clamp(0.01, 2.0);
            }
            Handle::Spread => {
                let (u, v) = self.local(q);
                let fe = match (f.shape, f.mirror) {
                    (Shape::Radial, _) => 1.0 - (u * u + v * v).sqrt() / self.r,
                    (Shape::Linear, true) => 1.0 - u.abs() / self.r,
                    (Shape::Linear, false) => (1.0 - u / self.r) / 2.0,
                };
                f.spread = (fe.clamp(0.0, 1.0) * 100.0).round();
            }
        }
    }
}

/// Розподіл вибраного шару, якщо він увімкнений.
fn selected(s: &crate::Shell) -> Option<(gc_core::LayerId, Falloff, bool)> {
    let t = s.tab()?;
    let l = t.doc.find(t.selected?)?;
    let f = l.falloff.clone().filter(|f| f.enabled)?;
    Some((l.id, f, matches!(l.kind, gc_core::LayerKind::Image(_))))
}

/// Ручки розподілу для інструмента «Переміщення». `true` — взаємодію забрали ручки
/// (тоді зображення не рухаємо).
pub fn canvas_handles(
    ui: &egui::Ui,
    s: &mut crate::Shell,
    resp: &egui::Response,
    r: egui::Rect,
    zoom: f32,
) -> bool {
    let Some((id, f, is_image)) = selected(s) else {
        s.falloff_drag = None;
        return false;
    };
    let Some((w, h)) = s.tab().map(|t| (t.doc.width, t.doc.height)) else {
        return false;
    };
    let fr = Frame::new(&f, w, h);
    let screen = |p: [f32; 2]| egui::pos2(r.min.x + p[0] * zoom, r.min.y + p[1] * zoom);
    let doc = |p: egui::Pos2| [(p.x - r.min.x) / zoom, (p.y - r.min.y) / zoom];
    let off = 36.0 / zoom;
    let handles = fr.handles(&f, off);
    let hit = |p: egui::Pos2| {
        handles
            .iter()
            .map(|(hd, q)| (*hd, screen(*q).distance(p)))
            .filter(|(_, d)| *d < 10.0)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(hd, _)| hd)
    };
    let mut consumed = false;
    if resp.drag_started_by(egui::PointerButton::Primary)
        && let Some(p) = ui
            .input(|i| i.pointer.press_origin())
            .or(resp.interact_pointer_pos())
    {
        // Повз ручки: шар-зображення рухається, а розподіл інших шарів — весь (центр).
        let handle = hit(p).or((!is_image).then_some(Handle::Center));
        if let Some(handle) = handle {
            consumed = true;
            let locked = s.tab_mut().is_some_and(|t| t.check_locked(id));
            if !locked {
                s.falloff_drag = Some(HandleDrag {
                    id,
                    handle,
                    start: f.center,
                    origin: doc(p),
                });
            }
        }
    }
    if let Some(d) = s.falloff_drag.filter(|d| d.id == id) {
        consumed = true;
        if resp.dragged()
            && let Some(p) = resp.interact_pointer_pos()
        {
            let q = doc(p);
            let mut nf = f.clone();
            match d.handle {
                Handle::Center => {
                    nf.center = [
                        d.start[0] + (q[0] - d.origin[0]) / fr.w,
                        d.start[1] + (q[1] - d.origin[1]) / fr.h,
                    ];
                    nf.clamp();
                }
                hd => fr.apply(&mut nf, hd, q),
            }
            if nf != f {
                s.with_tab(|t| {
                    t.begin_edit_as(id, "Falloff");
                    if let Some(l) = t.doc.find_mut(id) {
                        l.falloff = Some(nf);
                    }
                });
            }
        }
        if resp.drag_stopped() {
            s.falloff_drag = None;
            s.with_tab(|t| t.commit_edit());
        }
    }
    // Малювання (з поточними значеннями після цього кадру).
    let Some((_, f, _)) = selected(s) else {
        return consumed;
    };
    let fr = Frame::new(&f, w, h);
    let painter = ui.painter_at(resp.rect);
    let outer = egui::Stroke::new(1.5, theme::ACCENT);
    let inner = egui::Stroke::new(1.0, theme::ACCENT.gamma_multiply(0.55));
    let fe = Frame::feather(&f);
    match f.shape {
        Shape::Radial => {
            let ring = |k: f32| -> Vec<egui::Pos2> {
                (0..=72)
                    .map(|i| {
                        let a = i as f32 / 72.0 * std::f32::consts::TAU;
                        screen(fr.at(fr.r * k * f.aspect * a.cos(), fr.r * k * a.sin()))
                    })
                    .collect()
            };
            painter.add(egui::Shape::line(ring(1.0), outer));
            if fe < 0.999 {
                painter.add(egui::Shape::line(ring(1.0 - fe), inner));
            }
        }
        Shape::Linear => {
            let long = fr.half_diag * 2.5;
            let line = |du: f32, st: egui::Stroke| {
                painter.line_segment([screen(fr.at(du, -long)), screen(fr.at(du, long))], st);
            };
            if f.mirror {
                for sgn in [-1.0, 1.0] {
                    line(sgn * fr.r, outer);
                    line(sgn * fr.r * (1.0 - fe), inner);
                }
            } else {
                line(fr.r, outer);
                line(-fr.r, inner);
                line(fr.r * (1.0 - 2.0 * fe), inner);
            }
        }
    }
    let hover = resp.hover_pos().and_then(hit);
    let active = s.falloff_drag.map(|d| d.handle);
    for (hd, q) in fr.handles(&f, off) {
        let p = screen(q);
        let big = hover == Some(hd) || active == Some(hd);
        let rad = if big { 7.0 } else { 5.0 };
        match hd {
            Handle::Center => {
                painter.circle(
                    p,
                    rad + 1.0,
                    egui::Color32::WHITE,
                    egui::Stroke::new(2.0, theme::ACCENT),
                );
                painter.circle_filled(p, 2.0, theme::ACCENT);
            }
            Handle::Radius => {
                painter.line_segment([screen(fr.c), p], inner);
                painter.circle(
                    p,
                    rad,
                    theme::ACCENT,
                    egui::Stroke::new(1.5, egui::Color32::WHITE),
                );
            }
            Handle::Spread => {
                painter.circle(
                    p,
                    rad - 1.0,
                    egui::Color32::from_gray(30),
                    egui::Stroke::new(1.5, egui::Color32::WHITE),
                );
            }
        }
    }
    if hover.is_some() || consumed {
        resp.clone().on_hover_cursor(egui::CursorIcon::Grab);
    }
    consumed
}
