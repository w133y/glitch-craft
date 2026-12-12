//! The "Inspector" panel: everything about the selected layer — the header (icon, name, 👁, 🔒) and the
//! "Layer", "Effect" / "Adjustment" / "Image", "Parameters", "Before effect", "Post-processing",
//! "Blend" sections. The UI edits copies of the layer data; if something changed — `begin_edit` (one history
//! step per series) and a write into the document.
use super::widgets::{self, CATEGORIES, category_key, grid, section, section_with};
use crate::i18n::I18n;
use crate::state::default_params;
use crate::{Shell, theme};
use eframe::egui::{self, RichText};
use gc_core::{Adjustments, BlendMode, Control, EffectInstance, LayerKind, ParamValue, PostFx};

/// What the Inspector asked for besides changes to the layer itself.
#[derive(Default)]
struct Requests {
    edit_palette: bool,
    /// "🎲" — new random parameters (effect) or a variation (group).
    vary: bool,
    /// Export an ASCII layer to text.
    export_ascii: bool,
    toggle_visible: bool,
    toggle_lock: bool,
    add_effect: bool,
    open_style: bool,
    clear_style: bool,
}

pub fn show(ui: &mut egui::Ui, s: &mut Shell) {
    let Some(t) = s.tab() else {
        empty(ui, s, None);
        return;
    };
    let Some(layer) = t.selected.and_then(|id| t.doc.find(id)) else {
        let size = (t.doc.width, t.doc.height);
        empty(ui, s, Some(size));
        return;
    };
    let id = layer.id;
    let locked = t.is_locked(id);
    let mut name = layer.name.clone();
    let mut blend = layer.blend;
    let mut opacity = layer.opacity;
    let mut falloff = layer.falloff.clone();
    // The raster and a group's children are not copied: they are not edited here.
    let mut kind = match &layer.kind {
        LayerKind::Effect(e) => Some(LayerKind::Effect(e.clone())),
        LayerKind::Adjustment(a) => Some(LayerKind::Adjustment(a.clone())),
        LayerKind::Text(tx) => Some(LayerKind::Text(tx.clone())),
        LayerKind::Path(p) => Some(LayerKind::Path(p.clone())),
        _ => None,
    };
    let doc_size = [t.doc.width, t.doc.height];
    let t18 = &s.i18n;
    let mut req = Requests::default();
    let mut replace = None;
    let picked = s.obj_pick.filter(|p| p.0 == id).map(|p| p.1);
    let mut obj_req = super::objects::Requests::default();
    let mut kc = super::keys::KeyCtx {
        phase: t.doc.anim.phase(t.anim.frame),
        frames: t.doc.anim.frames(),
        seek: None,
    };
    let custom: Vec<gc_palette::Palette> = s
        .palettes
        .custom
        .iter()
        .map(|c| c.palette.clone())
        .collect();

    header(ui, t18, layer, &mut name, locked, &mut req);
    if locked {
        ui.label(RichText::new(t18.tr("props-locked")).color(theme::WARN));
        ui.disable();
    }
    ui.add_space(2.0);
    let group = match &layer.kind {
        LayerKind::Group { children, .. } => Some(children.len()),
        _ => None,
    };
    let mut isolated = match &layer.kind {
        LayerKind::Group { isolated, .. } => Some(*isolated),
        _ => None,
    };
    let parts = layer
        .style
        .as_deref()
        .filter(|s| s.is_active())
        .map(|s| s.enabled_parts())
        .unwrap_or_default();
    // Keyed opacity: the slider shows the value on this frame, and a change sets a key there.
    let op_keyed = super::keys::opacity_track(layer)
        .and_then(|tr| tr.value(kc.phase))
        .map(|v| v.clamp(0.0, 1.0) as f32);
    if let Some(v) = op_keyed {
        opacity = v;
    }
    layer_section(
        ui,
        t18,
        id,
        group,
        &mut isolated,
        &parts,
        &mut blend,
        &mut opacity,
        &mut req,
    );
    let op_key = op_keyed.filter(|&v| v != opacity).map(|_| opacity as f64);
    if op_keyed.is_some() {
        opacity = layer.opacity;
    }
    let set_op_key = |tracks: &mut Vec<gc_core::Track>, kc: &super::keys::KeyCtx| {
        if let (Some(v), Some(tr)) = (op_key, tracks.iter_mut().find(|t| t.target == "opacity")) {
            tr.set_key(kc.snap(kc.phase), v, kc.eps());
        }
    };
    if let Some(LayerKind::Effect(e)) = &mut kind {
        set_op_key(&mut e.motion.tracks, &kc);
    }
    match (&mut kind, &layer.kind) {
        (Some(LayerKind::Effect(e)), _) => {
            replace = effect_sections(ui, t18, id, e, &custom, &mut req, &mut kc);
            if gc_algos::has_objects(&e.algo_id) {
                super::objects::section(ui, t18, id, e, picked, &mut obj_req);
            }
        }
        (Some(LayerKind::Adjustment(a)), _) => {
            if section(
                ui,
                ("insp-adjust", id),
                &t18.tr("insp-adjust"),
                true,
                None,
                Some(&t18.tr("props-reset")),
                |ui| widgets::adjustments(ui, "adj-layer", t18, a),
            ) {
                *a = Adjustments::default();
            }
        }
        (Some(LayerKind::Text(tx)), _) => {
            super::text::sections(ui, t18, id, tx, doc_size);
        }
        (Some(LayerKind::Path(p)), _) => {
            section(
                ui,
                ("insp-path", id),
                &t18.tr("insp-path"),
                true,
                None,
                None,
                |ui| {
                    path_controls(ui, t18, p);
                },
            );
        }
        (_, LayerKind::Image(il)) => {
            section(
                ui,
                ("insp-image", id),
                &t18.tr("insp-image"),
                true,
                None,
                None,
                |ui| {
                    ui.label(t18.tr_args(
                        "props-image",
                        &[
                            ("w", il.image.width().into()),
                            ("h", il.image.height().into()),
                        ],
                    ));
                },
            );
        }
        _ => {}
    }
    // Keys of a picture, text or shape: on a working copy, written back below.
    let mut tracks = None;
    let mut img_pos = None;
    if !gc_algos::anim::layer_targets(&layer.kind).is_empty() {
        let mut work = gc_core::Layer::new(id, "", kind.clone().unwrap_or(layer.kind.clone()));
        work.opacity = opacity;
        work.tracks = layer.tracks.clone();
        set_op_key(&mut work.tracks, &kc);
        super::layer_keys::show(ui, t18, id, &mut work, &mut kc, doc_size);
        opacity = work.opacity;
        tracks = Some(work.tracks);
        match work.kind {
            LayerKind::Image(im) => img_pos = Some((im.x, im.y)),
            k => kind = Some(k),
        }
    }
    let tracks = tracks.filter(|tr| *tr != layer.tracks);
    let img_pos =
        img_pos.filter(|p| !matches!(&layer.kind, LayerKind::Image(im) if (im.x, im.y) == *p));
    super::falloff::section(ui, t18, id, &mut falloff);

    let changed = name != layer.name
        || blend != layer.blend
        || opacity != layer.opacity
        || falloff != layer.falloff
        || kind.as_ref().is_some_and(|k| *k != layer.kind)
        || tracks.is_some()
        || img_pos.is_some()
        || matches!((isolated, &layer.kind), (Some(v), LayerKind::Group { isolated, .. }) if v != *isolated);
    if changed && !locked {
        s.with_tab(|t| {
            t.begin_edit(id);
            let l = t.doc.find_mut(id).expect("selected");
            l.name = name;
            l.blend = blend;
            l.opacity = opacity;
            l.falloff = falloff;
            if let Some(k) = kind {
                l.kind = k;
            }
            if let Some(tr) = tracks {
                l.tracks = tr;
            }
            if let (Some((x, y)), LayerKind::Image(im)) = (img_pos, &mut l.kind) {
                im.x = x;
                im.y = y;
            }
            if let (Some(v), LayerKind::Group { isolated, .. }) = (isolated, &mut l.kind) {
                *isolated = v;
            }
        });
    }
    if obj_req.unpick {
        s.obj_pick = None;
    }
    if let Some(i) = obj_req.pick {
        s.obj_pick = Some((id, i));
    }
    if let Some(p) = kc.seek {
        s.with_tab(|t| {
            let a = t.doc.anim;
            t.anim.seek(&a, (p * a.frames() as f32).round() as u32);
        });
    }
    apply(s, id, replace, req);
}

/// Carry out the requests that are not a simple change of layer fields.
fn apply(s: &mut Shell, id: gc_core::LayerId, replace: Option<&'static str>, req: Requests) {
    if let Some(algo) = replace {
        s.with_tab(|t| t.replace_algorithm(algo));
    }
    if req.vary {
        s.with_tab(|t| {
            t.randomize_selected(crate::random::fresh_seed());
        });
    }
    if req.toggle_visible {
        s.with_tab(|t| {
            let v = t.doc.find(id).is_some_and(|l| l.visible);
            t.set_visible(id, !v);
        });
    }
    if req.toggle_lock {
        s.with_tab(|t| {
            t.toggle_lock();
        });
    }
    if req.open_style {
        s.open_style(id, "");
    }
    if req.clear_style {
        s.with_tab(|t| {
            t.set_style(id, None);
        });
    }
    if req.add_effect {
        s.open_library(super::library::LibTab::Effects);
    }
    if req.export_ascii {
        s.export_ascii();
    }
    if req.edit_palette
        && let Some(LayerKind::Effect(e)) = s.tab().and_then(|t| t.doc.find(id)).map(|l| &l.kind)
    {
        let name = e.palette.name.clone();
        let Shell {
            palette_editor,
            palettes,
            ..
        } = s;
        palette_editor.open_with(palettes, &name);
    }
}

/// The empty state: what to do next.
fn empty(ui: &mut egui::Ui, s: &mut Shell, size: Option<(u32, u32)>) {
    ui.add_space(12.0);
    ui.vertical_centered(|ui| {
        if let Some((w, h)) = size {
            ui.label(
                RichText::new(
                    s.i18n
                        .tr_args("insp-doc-size", &[("w", w.into()), ("h", h.into())]),
                )
                .color(theme::TEXT_DIM),
            );
            ui.add_space(6.0);
        }
        ui.label(RichText::new(s.tr("insp-empty")).color(theme::TEXT_DIM));
        if size.is_some() {
            ui.add_space(8.0);
            if ui.button(s.tr("insp-add-effect")).clicked() {
                s.open_library(super::library::LibTab::Effects);
            }
        }
    });
}

/// The fill, stroke and shape of a path layer.
fn path_controls(ui: &mut egui::Ui, t: &I18n, p: &mut gc_core::PathLayer) {
    let color = |ui: &mut egui::Ui, label: String, c: &mut Option<gc_palette::Rgb>, def| {
        ui.horizontal(|ui| {
            let mut on = c.is_some();
            if ui.checkbox(&mut on, label).changed() {
                *c = on.then_some(c.unwrap_or(def));
            }
            if let Some(v) = c {
                let mut a = [v.0, v.1, v.2];
                if ui.color_edit_button_srgb(&mut a).changed() {
                    *v = gc_palette::Rgb(a[0], a[1], a[2]);
                }
            }
        });
    };
    color(
        ui,
        t.tr("path-fill"),
        &mut p.fill,
        gc_palette::Rgb(255, 255, 255),
    );
    color(
        ui,
        t.tr("path-stroke"),
        &mut p.stroke,
        gc_palette::Rgb(255, 255, 255),
    );
    ui.add_enabled(
        p.stroke.is_some(),
        egui::Slider::new(&mut p.width, 0.5..=200.0)
            .logarithmic(true)
            .suffix(" px")
            .text(t.tr("path-width")),
    );
    let mut round = p.round * 100.0;
    if ui
        .add(
            egui::Slider::new(&mut round, 0.0..=100.0)
                .suffix("%")
                .text(t.tr("opt-rounding")),
        )
        .changed()
    {
        p.round = round / 100.0;
    }
    ui.checkbox(&mut p.closed, t.tr("path-closed"));
    ui.label(
        RichText::new(t.tr_args("path-nodes", &[("n", p.nodes.len().into())]))
            .small()
            .color(crate::theme::TEXT_DIM),
    );
}

/// The layer type icon (as in the "Layers" panel).
pub fn kind_icon(k: &LayerKind) -> &'static str {
    match k {
        LayerKind::Effect(_) => "✨",
        LayerKind::Adjustment(_) => "◑",
        LayerKind::Image(_) => "🖼",
        LayerKind::Group { .. } => "📁",
        LayerKind::Text(_) => "Ｔ",
        LayerKind::Path(_) => "✒",
    }
}

fn header(
    ui: &mut egui::Ui,
    t: &I18n,
    layer: &gc_core::Layer,
    name: &mut String,
    locked: bool,
    req: &mut Requests,
) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(kind_icon(&layer.kind)).size(16.0));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            req.toggle_lock = ui
                .selectable_label(locked, "🔒")
                .on_hover_text(t.tr("layer-lock"))
                .clicked();
            req.toggle_visible = ui
                .selectable_label(layer.visible, "👁")
                .on_hover_text(t.tr("layers-visible"))
                .clicked();
            ui.add_enabled(
                !locked,
                egui::TextEdit::singleline(name)
                    .hint_text(t.tr("props-name"))
                    .desired_width(f32::INFINITY),
            );
        });
    });
}

/// "Layer": blend mode and opacity; for a group — "Strength" and "🎲 Variation".
#[allow(clippy::too_many_arguments)]
fn layer_section(
    ui: &mut egui::Ui,
    t: &I18n,
    id: gc_core::LayerId,
    group: Option<usize>,
    isolated: &mut Option<bool>,
    style: &[&str],
    blend: &mut BlendMode,
    opacity: &mut f32,
    req: &mut Requests,
) {
    let reset = section(
        ui,
        ("insp-layer", id),
        &t.tr("insp-layer"),
        true,
        None,
        Some(&t.tr("props-reset")),
        |ui| {
            if let Some(n) = group {
                ui.label(
                    RichText::new(t.tr_args("props-group", &[("n", n.into())]))
                        .color(theme::TEXT_DIM),
                );
            }
            grid(ui, ("insp-layer-grid", id), |ui| {
                ui.label(t.tr("layers-blend"));
                widgets::blend_combo(ui, "layer-blend", t, blend);
                ui.end_row();
                if let Some(iso) = isolated.as_mut() {
                    ui.label(t.tr("props-group-mode"));
                    ui.horizontal(|ui| {
                        ui.selectable_value(iso, false, t.tr("props-pass"))
                            .on_hover_text(t.tr("props-pass-tip"));
                        ui.selectable_value(iso, true, t.tr("props-isolated"))
                            .on_hover_text(t.tr("props-isolated-tip"));
                    });
                    ui.end_row();
                }
                // Compare percentages so rounding noise is not written.
                let before = (*opacity * 100.0).round();
                let mut pct = before;
                let label = if group.is_some() {
                    t.tr("props-strength")
                } else {
                    t.tr("layers-opacity")
                };
                widgets::slider_d(ui, &label, &mut pct, 0.0..=100.0, 1.0, 100.0);
                if pct != before {
                    *opacity = pct / 100.0;
                }
                // Layer style: the window button, enabled components, "clear".
                ui.label(t.tr("insp-style"));
                ui.horizontal(|ui| {
                    req.open_style |= ui
                        .button(RichText::new("fx").strong())
                        .on_hover_text(t.tr("layer-style"))
                        .clicked();
                    if style.is_empty() {
                        ui.label(RichText::new(t.tr("insp-style-none")).color(theme::TEXT_DIM));
                    } else {
                        let names: Vec<String> = style
                            .iter()
                            .map(|p| t.tr(&super::style::part_key(p)))
                            .collect();
                        req.clear_style |= ui
                            .add(
                                egui::Button::new(RichText::new("✖").color(theme::TEXT_DIM))
                                    .frame(false),
                            )
                            .on_hover_text(t.tr("layer-style-clear"))
                            .clicked();
                        ui.add(egui::Label::new(names.join(", ")).truncate());
                    }
                });
                ui.end_row();
            });
            if group.is_some() {
                ui.horizontal(|ui| {
                    req.vary |= ui
                        .button(t.tr("props-vary"))
                        .on_hover_text(t.tr("props-vary-tip"))
                        .clicked();
                    widgets::info(ui, &t.tr("props-strength-hint"));
                });
            }
        },
    );
    if reset {
        *blend = BlendMode::Normal;
        *opacity = 1.0;
    }
}

fn random_seed() -> u64 {
    crate::random::Rng::new(crate::random::fresh_seed()).next_u64() % 1_000_000
}

/// The file picker dialog for a `File` control.
fn pick_file(t: &I18n, kind: gc_core::FileKind) -> Option<std::path::PathBuf> {
    let d = rfd::FileDialog::new();
    match kind {
        gc_core::FileKind::Font => d.add_filter(t.tr("dlg-fonts"), &["ttf", "otf"]),
        gc_core::FileKind::Image => {
            d.add_filter(t.tr("dlg-images"), &["png", "jpg", "jpeg", "webp"])
        }
    }
    .pick_file()
}

/// Effect layer sections. Returns the new algorithm if one was chosen in the list.
fn effect_sections(
    ui: &mut egui::Ui,
    t: &I18n,
    id: gc_core::LayerId,
    e: &mut EffectInstance,
    custom: &[gc_palette::Palette],
    req: &mut Requests,
    kc: &mut super::keys::KeyCtx,
) -> Option<&'static str> {
    let meta = gc_algos::get(&e.algo_id).map(|x| x.meta());
    let mut replace = None;
    let desc = meta.map(|m| widgets::fx_description(t, m));
    section(
        ui,
        ("insp-effect", id),
        &t.tr("insp-effect"),
        true,
        desc.as_deref(),
        None,
        |ui| replace = effect_head(ui, t, e, custom, req),
    );
    if let Some(meta) = meta {
        let mut vary = false;
        let reset = section_with(
            ui,
            ("insp-params", id),
            &t.tr("props-params"),
            true,
            None,
            Some(&t.tr("props-reset")),
            |ui| {
                if !meta.controls.is_empty() {
                    vary = ui
                        .add(egui::Button::new("🎲").frame(false))
                        .on_hover_text(t.tr("insp-params-random"))
                        .clicked();
                }
            },
            |ui| params(ui, t, meta, e, req, kc),
        );
        req.vary |= vary;
        if reset {
            e.params = default_params(&e.algo_id);
        }
    }
    let n = super::motion::active_count(e);
    let natural = meta.is_some_and(|m| m.animated());
    let title = if n > 0 {
        format!("{} ({n})", t.tr("insp-motion"))
    } else {
        t.tr("insp-motion")
    };
    if section(
        ui,
        ("insp-place", id),
        &t.tr("insp-place"),
        !e.place.is_identity(),
        Some(&t.tr("insp-place-tip")),
        Some(&t.tr("props-reset")),
        |ui| {
            grid(ui, "props-place", |ui| {
                // Shown in per cent of the canvas; stored (and keyed) as fractions.
                for (target, label, range, limits, def) in [
                    ("place.x", "place-x", -100.0..=100.0, (-1000.0, 1000.0), 0.0),
                    ("place.y", "place-y", -100.0..=100.0, (-1000.0, 1000.0), 0.0),
                    (
                        "place.scale",
                        "place-scale",
                        10.0..=400.0,
                        (5.0, 2000.0),
                        100.0,
                    ),
                ] {
                    let label = t.tr(label);
                    keyed_value(ui, t, e, kc, target, &label, range, limits, def);
                }
            });
        },
    ) {
        e.place = Default::default();
    }
    // A new key or oscillation (e.g. from a ◆ next to a parameter) opens the section,
    // so its curve is in view.
    let count_id = egui::Id::unique("insp-motion-count").with(id);
    let before: usize = ui.data(|d| d.get_temp(count_id)).unwrap_or(n);
    ui.data_mut(|d| d.insert_temp(count_id, n));
    if n > before {
        let pid = ui.make_persistent_id(("insp-motion", id));
        let mut st =
            egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), pid, true);
        st.set_open(true);
        st.store(ui.ctx());
    }
    if section(
        ui,
        ("insp-motion", id),
        &title,
        n > 0 || natural,
        Some(&t.tr("insp-motion-tip")),
        Some(&t.tr("props-reset")),
        |ui| super::motion::editor(ui, t, e, kc),
    ) {
        e.motion = Default::default();
    }
    if section(
        ui,
        ("insp-pre", id),
        &t.tr("props-pre"),
        e.pre.enabled,
        Some(&t.tr("insp-pre-tip")),
        Some(&t.tr("props-reset")),
        |ui| widgets::adjustments(ui, "pre", t, &mut e.pre),
    ) {
        e.pre = Adjustments::default();
    }
    let n = super::postfx::enabled_count(&e.post);
    let title = if n > 0 {
        format!("{} ({n})", t.tr("panel-postfx"))
    } else {
        t.tr("panel-postfx")
    };
    if section(
        ui,
        ("insp-post", id),
        &title,
        n > 0,
        Some(&t.tr("post-hint")),
        Some(&t.tr("props-reset")),
        |ui| super::postfx::cards(ui, t, &mut e.post),
    ) {
        e.post = PostFx::default();
    }
    replace
}

/// Algorithm, palette, colour depth, pixel size, threshold and seed.
fn effect_head(
    ui: &mut egui::Ui,
    t: &I18n,
    e: &mut EffectInstance,
    custom: &[gc_palette::Palette],
    req: &mut Requests,
) -> Option<&'static str> {
    let meta = gc_algos::get(&e.algo_id).map(|x| x.meta());
    let mut replace = None;
    grid(ui, "props-effect", |ui| {
        ui.label(t.tr("props-algorithm"));
        let current = meta.map_or(e.algo_id.as_str(), |m| m.name);
        egui::ComboBox::from_id_salt("algo")
            .selected_text(current)
            .width(ui.available_width())
            .height(480.0)
            .show_ui(ui, |ui| {
                for cat in CATEGORIES {
                    if let Some(k) = widgets::section_starting(cat) {
                        ui.add_space(4.0);
                        ui.label(RichText::new(t.tr(k).to_uppercase()).strong().small());
                    }
                    ui.label(
                        RichText::new(t.tr(category_key(cat)))
                            .color(theme::TEXT_DIM)
                            .small(),
                    );
                    for m in widgets::effects_in(cat) {
                        if ui.selectable_label(m.id == e.algo_id, m.name).clicked()
                            && m.id != e.algo_id
                        {
                            replace = Some(m.id);
                        }
                    }
                }
            });
        ui.end_row();
        let Some(meta) = meta else { return };
        let f = meta.features;
        if f.palette {
            ui.label(t.tr("props-palette"));
            ui.vertical(|ui| {
                palette_combo(ui, t, e, custom);
                ui.horizontal(|ui| {
                    if ui
                        .small_button("✏")
                        .on_hover_text(t.tr("pal-edit"))
                        .clicked()
                    {
                        req.edit_palette = true;
                    }
                    widgets::swatches(ui, &e.palette.colors);
                });
            });
            ui.end_row();
        }
        if f.depth {
            ui.label(t.tr("props-depth"));
            ui.spacing_mut().slider_width = (ui.available_width() - 64.0).max(60.0);
            ui.add(egui::Slider::new(&mut e.color_depth, 2..=256));
            ui.end_row();
        }
        if f.dpi {
            ui.label(t.tr("props-dpi"));
            ui.add(egui::Slider::new(&mut e.dpi_scale, 1..=16));
            ui.end_row();
        }
        if f.lum {
            widgets::slider_d(
                ui,
                &t.tr("props-lum"),
                &mut e.lum_threshold,
                -1.0..=1.0,
                0.01,
                0.0,
            );
        }
        ui.label(t.tr("props-seed"));
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut e.seed));
            if ui
                .small_button("🎲")
                .on_hover_text(t.tr("props-randomize"))
                .clicked()
            {
                e.seed = random_seed();
            }
        });
        ui.end_row();
    });
    replace
}

fn palette_combo(
    ui: &mut egui::Ui,
    t: &I18n,
    e: &mut EffectInstance,
    custom: &[gc_palette::Palette],
) {
    egui::ComboBox::from_id_salt("palette")
        .selected_text(&e.palette.name)
        .width(ui.available_width())
        .height(480.0)
        .show_ui(ui, |ui| {
            if !custom.is_empty() {
                ui.label(
                    RichText::new(t.tr("pal-custom"))
                        .color(theme::ACCENT)
                        .small(),
                );
                for p in custom {
                    if ui
                        .selectable_label(p.name == e.palette.name, &p.name)
                        .clicked()
                    {
                        e.palette = p.clone();
                    }
                }
            }
            let mut cat = "";
            for p in gc_palette::builtin() {
                if p.category != cat {
                    cat = &p.category;
                    ui.label(RichText::new(cat).color(theme::TEXT_DIM).small());
                }
                if ui
                    .selectable_label(p.name == e.palette.name, &p.name)
                    .clicked()
                {
                    e.palette = p.clone();
                }
            }
        });
}

/// The algorithm's controls.
fn params(
    ui: &mut egui::Ui,
    t: &I18n,
    meta: &gc_algos::EffectMeta,
    e: &mut EffectInstance,
    req: &mut Requests,
    kc: &mut super::keys::KeyCtx,
) {
    if meta.controls.is_empty() {
        ui.label(RichText::new(t.tr("props-no-params")).color(theme::TEXT_DIM));
    }
    grid(ui, "props-params", |ui| {
        for c in meta.controls {
            if !gc_algos::text::control_shown(meta.id, c.id, &e.params) {
                continue;
            }
            control(ui, t, c, e, kc);
        }
    });
    if meta.id == "ascii"
        && ui
            .button(t.tr("file-export-ascii"))
            .on_hover_text(t.tr("file-export-ascii-tip"))
            .clicked()
    {
        req.export_ascii = true;
    }
}

/// A grid of shape icons for segmented effects (instead of a long list of names).
fn shape_grid(ui: &mut egui::Ui, t: &I18n, options: &[&str], v: &mut String) {
    const PX: u32 = 40;
    ui.set_min_width(6.0 * 40.0);
    egui::Grid::new("shape-grid")
        .spacing(egui::vec2(4.0, 4.0))
        .show(ui, |ui| {
            for (i, o) in options.iter().enumerate() {
                let tip = widgets::opt_label(t, o);
                let btn = if *o == "none" {
                    egui::Button::new("—").min_size(egui::vec2(34.0, 34.0))
                } else {
                    let tex = shape_texture(ui.ctx(), o, PX);
                    egui::Button::image(
                        egui::Image::new(&tex).fit_to_exact_size(egui::vec2(26.0, 26.0)),
                    )
                };
                if ui.add(btn.selected(v == o)).on_hover_text(tip).clicked() {
                    *v = o.to_string();
                    ui.close();
                }
                if i % 6 == 5 {
                    ui.end_row();
                }
            }
        });
}

fn shape_texture(ctx: &egui::Context, name: &str, px: u32) -> egui::TextureHandle {
    let id = egui::Id::unique("shape-icon").with(name);
    if let Some(tex) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return tex;
    }
    let cov = gc_algos::motion::shapes::shape_icon(name, px);
    let rgba: Vec<u8> = cov
        .iter()
        .flat_map(|&a| [235, 235, 240, (a.clamp(0.0, 1.0) * 255.0) as u8])
        .collect();
    let img = egui::ColorImage::from_rgba_unmultiplied([px as usize, px as usize], &rgba);
    let tex = ctx.load_texture(format!("shape-{name}"), img, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    tex
}

/// A numeric control with its key button. With keys the slider shows and sets the value on
/// the current frame (a key there); without — the parameter itself.
#[allow(clippy::too_many_arguments)]
fn keyed_number(
    ui: &mut egui::Ui,
    t: &I18n,
    c: &gc_core::ControlDef,
    e: &mut EffectInstance,
    kc: &super::keys::KeyCtx,
    label: &str,
    range: std::ops::RangeInclusive<f64>,
    limits: (f64, f64),
    step: f64,
    suffix: &str,
    default: f64,
) {
    let ti = e
        .motion
        .tracks
        .iter()
        .position(|tr| tr.target == c.id && !tr.keys.is_empty());
    let mut v = ti
        .and_then(|i| e.motion.tracks[i].value(kc.phase))
        .unwrap_or_else(|| e.params.num(c.id));
    let st = super::keys::state(ti.map(|i| &e.motion.tracks[i]), kc);
    let tip = match st {
        super::keys::KeyState::OnKey => t.tr("kf-remove-here"),
        _ => t.tr("kf-add-here"),
    };
    let mut key = false;
    let changed = widgets::slider_wide(
        ui,
        label,
        &mut v,
        range,
        limits,
        step,
        suffix,
        default,
        |ui| {
            key = super::keys::key_button(ui, st, &tip).clicked();
        },
    );
    if changed {
        match ti {
            Some(i) => {
                let at = kc.snap(kc.phase);
                e.motion.tracks[i].set_key(at, v, kc.eps());
            }
            None => {
                e.params.set(c.id, v);
            }
        }
    }
    if key {
        super::keys::toggle_key(&mut e.motion.tracks, c.id, v, kc);
    }
}

/// A settings field of the effect (`place.x`…) as a keyable slider in per cent.
#[allow(clippy::too_many_arguments)]
fn keyed_value(
    ui: &mut egui::Ui,
    t: &I18n,
    e: &mut EffectInstance,
    kc: &super::keys::KeyCtx,
    target: &str,
    label: &str,
    range: std::ops::RangeInclusive<f64>,
    limits: (f64, f64),
    default: f64,
) {
    const K: f64 = 100.0;
    let stored = match target {
        "place.x" => e.place.x,
        "place.y" => e.place.y,
        _ => e.place.scale,
    } as f64;
    let ti = e
        .motion
        .tracks
        .iter()
        .position(|tr| tr.target == target && !tr.keys.is_empty());
    let mut v = ti
        .and_then(|i| e.motion.tracks[i].value(kc.phase))
        .unwrap_or(stored)
        * K;
    let st = super::keys::state(ti.map(|i| &e.motion.tracks[i]), kc);
    let tip = match st {
        super::keys::KeyState::OnKey => t.tr("kf-remove-here"),
        _ => t.tr("kf-add-here"),
    };
    let mut key = false;
    let changed =
        widgets::slider_wide(ui, label, &mut v, range, limits, 1.0, " %", default, |ui| {
            key = super::keys::key_button(ui, st, &tip).clicked();
        });
    if changed {
        match ti {
            Some(i) => {
                let at = kc.snap(kc.phase);
                e.motion.tracks[i].set_key(at, v / K, kc.eps());
            }
            None => gc_algos::anim::set_target(e, target, v / K),
        }
    }
    if key {
        super::keys::toggle_key(&mut e.motion.tracks, target, v / K, kc);
    }
}

fn control(
    ui: &mut egui::Ui,
    t: &I18n,
    c: &gc_core::ControlDef,
    e: &mut EffectInstance,
    kc: &super::keys::KeyCtx,
) {
    let label = widgets::ctl_label(t, c.label);
    match c.control {
        Control::Slider {
            min,
            max,
            step,
            default,
        } => {
            let limits = c.limits().unwrap_or((min, max));
            keyed_number(
                ui,
                t,
                c,
                e,
                kc,
                &label,
                min..=max,
                limits,
                step,
                "",
                default,
            );
        }
        Control::Dial { default } => {
            keyed_number(
                ui,
                t,
                c,
                e,
                kc,
                &label,
                0.0..=360.0,
                (0.0, 360.0),
                1.0,
                "°",
                default,
            );
        }
        Control::Toggle { .. } => {
            let mut v = e.params.flag(c.id);
            widgets::check(ui, &label, &mut v);
            e.params.set(c.id, v);
        }
        Control::Dropdown { options, .. } => {
            ui.label(&label);
            let mut v = e.params.text(c.id).to_string();
            let shapes = options.len() > 8
                && options
                    .iter()
                    .all(|o| gc_algos::motion::shapes::SHAPES_OR_NONE.contains(o));
            egui::ComboBox::from_id_salt(("dd", c.id))
                .selected_text(widgets::opt_label(t, &v))
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    if shapes {
                        shape_grid(ui, t, options, &mut v);
                        return;
                    }
                    for o in options {
                        ui.selectable_value(&mut v, o.to_string(), widgets::opt_label(t, o));
                    }
                });
            e.params.0.insert(c.id.into(), ParamValue::Text(v));
            ui.end_row();
        }
        Control::Text {
            max_len, multiline, ..
        } => {
            ui.label(&label);
            let mut v = e.params.text(c.id).to_string();
            let edit = if multiline {
                egui::TextEdit::multiline(&mut v).desired_rows(3)
            } else {
                egui::TextEdit::singleline(&mut v)
            };
            ui.add(edit.char_limit(max_len).desired_width(f32::INFINITY));
            e.params.0.insert(c.id.into(), ParamValue::Text(v));
            ui.end_row();
        }
        Control::File { kind } => {
            ui.label(&label);
            let mut v = e.params.text(c.id).to_string();
            ui.horizontal(|ui| {
                // A font — from those installed in the system or from a file.
                let sys = v
                    .strip_prefix(gc_algos::text::SYSTEM_FONT)
                    .map(str::to_string);
                if matches!(kind, gc_core::FileKind::Font) {
                    let mut fam = sys.clone().unwrap_or_default();
                    if super::text::font_picker(ui, t, ("fx-font", c.id), &mut fam) {
                        v = if fam.is_empty() {
                            String::new()
                        } else {
                            format!("{}{fam}", gc_algos::text::SYSTEM_FONT)
                        };
                    }
                }
                let name = std::path::Path::new(&v)
                    .file_name()
                    .filter(|_| sys.is_none())
                    .map(|n| n.to_string_lossy().to_string());
                let shown = name.clone().unwrap_or_else(|| t.tr("props-file-none"));
                if ui
                    .small_button("…")
                    .on_hover_text(t.tr("props-file-pick"))
                    .clicked()
                    && let Some(p) = pick_file(t, kind)
                {
                    v = p.display().to_string();
                }
                if name.is_some()
                    && ui
                        .small_button("✖")
                        .on_hover_text(t.tr("props-file-clear"))
                        .clicked()
                {
                    v.clear();
                }
                if name.is_some() || !matches!(kind, gc_core::FileKind::Font) {
                    ui.add(egui::Label::new(shown).truncate()).on_hover_text(&v);
                }
            });
            e.params.0.insert(c.id.into(), ParamValue::Text(v));
            ui.end_row();
        }
    }
}
