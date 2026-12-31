//! Running AI tools over tabs: shared by the live (in-app) and headless modes.
use crate::i18n::I18n;
use crate::state::{DocTab, open_path, save_project};
use gc_algos::{Accel, Rendered};
use gc_core::history::ReplaceLayer;
use gc_core::{BlendMode, Document, Image, Layer, LayerId, LayerKind, LayerStyle, ParamValue};
use gc_palette::{Palette, Rgb};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

/// A tool reply: text (often JSON) and possibly a PNG image.
#[derive(Debug, Default)]
pub struct Reply {
    pub text: String,
    pub png: Option<Vec<u8>>,
}

impl Reply {
    pub fn json(v: Value) -> Self {
        Self {
            text: serde_json::to_string_pretty(&v).unwrap_or_default(),
            png: None,
        }
    }
}

/// Background video encoding started by the `export_video` tool.
pub struct VideoJob {
    pub id: u64,
    pub out: PathBuf,
    pub progress: Arc<gc_video::Progress>,
    pub result: Arc<std::sync::Mutex<Option<Result<(), String>>>>,
}

/// Where tools run: tabs, rendering, palettes, translations.
pub trait Host {
    fn tabs(&mut self) -> &mut Vec<DocTab>;
    fn active(&mut self) -> &mut usize;
    /// `"live"` (in the app) or `"headless"`.
    fn mode(&self) -> &'static str;
    fn render(&mut self, doc: &Document) -> Rendered;
    fn accel(&self) -> Option<Arc<dyn Accel>>;
    /// Built-in and custom palettes.
    fn palettes(&self) -> Vec<Palette>;
    fn i18n(&self) -> &I18n;
    fn videos(&mut self) -> &mut Vec<VideoJob>;
    /// Open a file in a new tab; returns warnings.
    fn open(&mut self, path: &Path) -> Result<Vec<String>, String> {
        let (tab, warnings) = open_path(path).map_err(|e| e.0)?;
        self.add_tab(tab);
        Ok(warnings)
    }
    fn add_tab(&mut self, tab: DocTab) {
        self.tabs().push(tab);
        let n = self.tabs().len() - 1;
        *self.active() = n;
    }
}

type R<T> = Result<T, String>;

/// Run tool `name` with arguments `args` (a JSON object).
pub fn call(host: &mut dyn Host, name: &str, args: &Value) -> R<Reply> {
    let empty = Map::new();
    let a = Args(args.as_object().unwrap_or(&empty));
    match name {
        "list_effects" => list_effects(&a),
        "describe_effect" => describe_effect(&a),
        "list_presets" => Ok(list_presets(host)),
        "list_styles" => Ok(list_styles(host)),
        "list_palettes" => Ok(list_palettes(host, &a)),
        "list_fonts" => Ok(list_fonts(&a)),
        "open_image" | "open_project" => open(host, &a, name == "open_project"),
        "new_document" => new_document(host, &a),
        "get_document" => Ok(Reply::json(document_json(host)?)),
        "select_document" => {
            let i = a.req_u64("index")? as usize;
            let n = host.tabs().len();
            if i >= n {
                return Err(format!("No document {i}: {n} open (indices 0..{n})."));
            }
            *host.active() = i;
            Ok(Reply::json(document_json(host)?))
        }
        "add_effect" => add_effect(host, &a),
        "add_preset" => add_preset(host, &a),
        "add_text" => add_text(host, &a),
        "add_adjustment" => add_adjustment(host, &a),
        "add_lens" => add_lens(host, &a),
        "update_layer" => update_layer(host, &a),
        "set_layer_style" => set_layer_style(host, &a),
        "remove_layer" => remove_layer(host, &a),
        "move_layer" => move_layer(host, &a),
        "randomize" => randomize(host, &a),
        "undo" | "redo" => undo_redo(host, &a, name == "redo"),
        "render_preview" => render_preview(host, &a),
        "export_image" => export_image(host, &a),
        "export_ascii" => export_ascii(host, &a),
        "save_project" => save(host, &a),
        "batch_apply" => batch_apply(host, &a),
        "export_video" => export_video(host, &a),
        "video_status" => Ok(video_status(host, &a)),
        "set_animation" => set_animation(host, &a),
        "export_animation" => export_animation(host, &a),
        _ => Err(format!(
            "Unknown tool '{name}'. Tools: {}.",
            super::tools::specs()
                .iter()
                .map(|t| t.name)
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

// ---------- arguments ----------

struct Args<'a>(&'a Map<String, Value>);

impl Args<'_> {
    fn get(&self, k: &str) -> Option<&Value> {
        self.0.get(k).filter(|v| !v.is_null())
    }
    fn str(&self, k: &str) -> R<Option<&str>> {
        match self.get(k) {
            None => Ok(None),
            Some(Value::String(s)) => Ok(Some(s)),
            Some(_) => Err(format!("'{k}' must be a string.")),
        }
    }
    fn req_str(&self, k: &str) -> R<&str> {
        self.str(k)?.ok_or_else(|| format!("'{k}' is required."))
    }
    fn f64(&self, k: &str) -> R<Option<f64>> {
        match self.get(k) {
            None => Ok(None),
            Some(v) => v
                .as_f64()
                .map(Some)
                .ok_or_else(|| format!("'{k}' must be a number.")),
        }
    }
    fn u64(&self, k: &str) -> R<Option<u64>> {
        match self.get(k) {
            None => Ok(None),
            Some(v) => v
                .as_u64()
                .map(Some)
                .ok_or_else(|| format!("'{k}' must be a non-negative integer.")),
        }
    }
    fn req_u64(&self, k: &str) -> R<u64> {
        self.u64(k)?.ok_or_else(|| format!("'{k}' is required."))
    }
    fn bool(&self, k: &str) -> R<Option<bool>> {
        match self.get(k) {
            None => Ok(None),
            Some(v) => v
                .as_bool()
                .map(Some)
                .ok_or_else(|| format!("'{k}' must be true or false.")),
        }
    }
    fn obj(&self, k: &str) -> R<Option<&Map<String, Value>>> {
        match self.get(k) {
            None => Ok(None),
            Some(Value::Object(o)) => Ok(Some(o)),
            Some(_) => Err(format!("'{k}' must be an object.")),
        }
    }
}

fn join<'a>(items: impl IntoIterator<Item = &'a str>) -> String {
    items.into_iter().collect::<Vec<_>>().join(", ")
}

// ---------- reference lists ----------

fn category_id(c: gc_algos::Category) -> &'static str {
    use gc_algos::Category::*;
    match c {
        Basic => "basic",
        Dither => "dithering",
        Patterned => "patterned",
        Polygon => "polygon",
        Glitch => "glitch",
        Special => "special",
        Halftone => "halftone",
        Text => "text",
        Motion => "motion",
        Film => "film",
        Generate => "generate",
        Print => "print",
        Glass => "glass",
        Matter => "matter",
        Growth => "growth",
        Geometry => "geometry",
        Grime => "grime",
    }
}

const CATEGORIES: [&str; 17] = [
    "basic",
    "dithering",
    "patterned",
    "polygon",
    "glitch",
    "special",
    "halftone",
    "text",
    "motion",
    "film",
    "generate",
    "print",
    "glass",
    "matter",
    "growth",
    "geometry",
    "grime",
];

fn effect(id: &str) -> R<&'static dyn gc_algos::Effect> {
    // Ids of renamed effects still work.
    gc_algos::resolve(id).ok_or_else(|| {
        format!(
            "Unknown effect '{id}'. Valid ids: {}.",
            join(gc_algos::all().iter().map(|e| e.meta().id))
        )
    })
}

fn list_effects(a: &Args) -> R<Reply> {
    // The three kinds of dithering were categories of their own once.
    let cat = a.str("category")?.map(|c| match c {
        "error-diffusion" | "ordered" | "line-dither" => "dithering",
        c => c,
    });
    if let Some(c) = cat
        && !CATEGORIES.contains(&c)
    {
        return Err(format!(
            "Unknown category '{c}'. Valid: {}.",
            CATEGORIES.join(", ")
        ));
    }
    let q = a.str("query")?.map(str::to_lowercase);
    let items: Vec<Value> = gc_algos::all()
        .iter()
        .map(|e| e.meta())
        .filter(|m| cat.is_none_or(|c| category_id(m.category) == c))
        .filter(|m| {
            q.as_ref().is_none_or(|q| {
                [m.id, m.name, m.description]
                    .iter()
                    .any(|s| s.to_lowercase().contains(q))
            })
        })
        .map(|m| {
            json!({
                "id": m.id,
                "name": m.name,
                "category": category_id(m.category),
                "description": m.description,
            })
        })
        .collect();
    Ok(Reply::json(Value::Array(items)))
}

fn control_json(d: &gc_core::ControlDef) -> Value {
    use gc_core::Control;
    let mut v = match d.control {
        Control::Slider {
            min,
            max,
            step,
            default,
        } => {
            let (lo, hi) = d.limits().unwrap_or((min, max));
            let mut v = json!({ "kind": "number", "min": min, "max": max, "step": step, "default": default });
            if (lo, hi) != (min, max) {
                // Values past the slider are accepted up to these.
                v["accepts_min"] = json!(lo);
                v["accepts_max"] = json!(hi);
            }
            v
        }
        Control::Toggle { default } => json!({ "kind": "boolean", "default": default }),
        Control::Dropdown { options, default } => {
            json!({ "kind": "choice", "options": options, "default": default })
        }
        Control::Dial { default } => {
            let (lo, hi) = d.limits().unwrap_or((0.0, 360.0));
            json!({ "kind": "angle", "min": 0, "max": 360, "default": default, "accepts_min": lo, "accepts_max": hi })
        }
        Control::Text {
            default, max_len, ..
        } => json!({ "kind": "text", "max_length": max_len, "default": default }),
        Control::File { kind } => {
            json!({ "kind": "file", "file": format!("{kind:?}").to_lowercase(), "default": "" })
        }
        Control::Bands { default } => json!({
            "kind": "bands",
            "format": "start:shape:size:width;… — up to 8 tone bands from dark to light; start 0-255 (the first is 0), shape a shape name or none, size and width in %",
            "shapes": gc_algos::motion::shapes::SHAPES_OR_NONE
                .iter()
                .filter(|s| **s != "symbol")
                .collect::<Vec<_>>(),
            "default": default,
        }),
    };
    v["id"] = d.id.into();
    v["label"] = d.label.into();
    v
}

fn describe_effect(a: &Args) -> R<Reply> {
    let m = effect(a.req_str("effect")?)?.meta();
    Ok(Reply::json(json!({
        "id": m.id,
        "name": m.name,
        "category": category_id(m.category),
        "description": m.description,
        "uses_palette": m.features.palette,
        "controls": m.controls.iter().map(control_json).collect::<Vec<_>>(),
        "note": "Effect layers also have color_depth (2-256), dpi_scale (1-256), cell_edges (\"cut\", \"soft\" or \"solid\": pixels and symbols at the edge of a picture or mask are cut off, or stay whole and see-through, or whole and opaque), lum_threshold (-1..1), seed, pre (adjustments) and post (post effects): change them with update_layer.patch, e.g. {\"kind\":{\"color_depth\":4}}.",
    })))
}

fn list_presets(host: &dyn Host) -> Reply {
    let tr = |k: &str| host.i18n().tr(k);
    Reply::json(Value::Array(
        crate::presets::BUILTIN
            .iter()
            .map(|p| {
                json!({
                    "id": p.key,
                    "name": tr(&format!("preset-{}", p.key)),
                    "category": tr(p.cat.key()),
                    "description": tr(&format!("pdesc-{}", p.key)),
                })
            })
            .collect(),
    ))
}

fn list_styles(host: &dyn Host) -> Reply {
    let tr = |k: &str| host.i18n().tr(k);
    Reply::json(Value::Array(
        crate::styles::BUILTIN
            .iter()
            .map(|s| {
                json!({
                    "id": s.key,
                    "name": tr(&format!("lstyle-{}", s.key)),
                    "description": tr(&format!("lsdesc-{}", s.key)),
                })
            })
            .collect(),
    ))
}

fn list_palettes(host: &dyn Host, a: &Args) -> Reply {
    let cat = a.str("category").ok().flatten();
    Reply::json(Value::Array(
        host.palettes()
            .iter()
            .filter(|p| cat.is_none_or(|c| p.category.eq_ignore_ascii_case(c)))
            .map(|p| {
                json!({
                    "name": p.name,
                    "category": p.category,
                    "colors": p.colors.iter().map(|c| c.to_hex()).collect::<Vec<_>>(),
                })
            })
            .collect(),
    ))
}

use crate::ui::text::families;

fn list_fonts(a: &Args) -> Reply {
    let q = a.str("query").ok().flatten().map(str::to_lowercase);
    let all = families();
    let found: Vec<&String> = all
        .iter()
        .filter(|f| q.as_ref().is_none_or(|q| f.to_lowercase().contains(q)))
        .collect();
    Reply::json(json!({
        "total": found.len(),
        "fonts": found.iter().take(300).collect::<Vec<_>>(),
    }))
}

// ---------- documents ----------

fn tab(host: &mut dyn Host) -> R<&mut DocTab> {
    let i = *host.active();
    host.tabs().get_mut(i).ok_or_else(|| {
        "No document is open. Use open_image, open_project or new_document first.".to_string()
    })
}

fn open(host: &mut dyn Host, a: &Args, project: bool) -> R<Reply> {
    let path = PathBuf::from(a.req_str("path")?);
    let is_project = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("gcraft"));
    if project && !is_project {
        return Err("open_project needs a .gcraft file; use open_image for pictures.".into());
    }
    if !path.is_file() {
        return Err(format!("File not found: {}", path.display()));
    }
    let warnings = host.open(&path)?;
    let mut v = document_json(host)?;
    if !warnings.is_empty() {
        v["warnings"] = json!(warnings);
    }
    Ok(Reply::json(v))
}

fn color(s: &str) -> R<Rgb> {
    Rgb::from_hex(s).ok_or_else(|| format!("Bad color '{s}': use hex like #ff8800."))
}

fn new_document(host: &mut dyn Host, a: &Args) -> R<Reply> {
    let w = a.req_u64("width")?;
    let h = a.req_u64("height")?;
    if !(1..=8192).contains(&w) || !(1..=8192).contains(&h) {
        return Err("width and height must be 1..8192.".into());
    }
    let c = a
        .str("color")?
        .map(color)
        .transpose()?
        .unwrap_or(Rgb(255, 255, 255));
    let img = Image::from_pixel(w as u32, h as u32, image::Rgba([c.0, c.1, c.2, 255]));
    let title = format!("{w}x{h}");
    host.add_tab(DocTab::new(Document::new(img), &title));
    Ok(Reply::json(document_json(host)?))
}

fn kind_name(k: &LayerKind) -> &'static str {
    match k {
        LayerKind::Effect(_) => "effect",
        LayerKind::Adjustment(_) => "adjustment",
        LayerKind::Image(_) => "image",
        LayerKind::Group { .. } => "group",
        LayerKind::Text(_) => "text",
        LayerKind::Path(_) => "path",
    }
}

/// A layer as JSON without pixels and mask (`raw` — what `patch` is applied to).
fn raw_json(l: &Layer) -> Value {
    let mut v = serde_json::to_value(l).unwrap_or_default();
    if let Some(o) = v.as_object_mut() {
        o.remove("mask");
        o.remove("id");
        if let Some(k) = o.get_mut("kind").and_then(Value::as_object_mut) {
            k.remove("children");
        }
    }
    v
}

fn layer_json(l: &Layer) -> Value {
    let mut v = json!({
        "id": l.id,
        "name": l.name,
        "type": kind_name(&l.kind),
        "visible": l.visible,
        "opacity": l.opacity,
        "blend": l.blend,
    });
    if l.locked {
        v["locked"] = true.into();
    }
    if l.clip {
        v["clip"] = true.into();
    }
    if l.mask.is_some() {
        v["has_mask"] = true.into();
    }
    if let Some(st) = l.style.as_ref().filter(|s| s.is_active()) {
        v["style"] = json!(st.enabled_parts());
    }
    match &l.kind {
        LayerKind::Effect(e) => {
            v["effect"] = e.algo_id.clone().into();
            v["params"] = serde_json::to_value(&e.params).unwrap_or_default();
            v["palette"] = e.palette.name.clone().into();
        }
        LayerKind::Text(t) => {
            v["text"] = t.text.clone().into();
            v["font"] = t.font.family.clone().into();
            v["size"] = t.size.into();
            v["x"] = t.x.into();
            v["y"] = t.y.into();
        }
        LayerKind::Image(il) => {
            v["x"] = il.x.into();
            v["y"] = il.y.into();
            v["width"] = il.image.width().into();
            v["height"] = il.image.height().into();
        }
        LayerKind::Group { children, isolated } => {
            v["isolated"] = (*isolated).into();
            v["children"] = children.iter().map(layer_json).collect();
        }
        LayerKind::Path(p) => {
            v["nodes"] = p.nodes.len().into();
            v["closed"] = p.closed.into();
        }
        LayerKind::Adjustment(_) => {}
    }
    if !matches!(l.kind, LayerKind::Group { .. }) {
        v["raw"] = raw_json(l);
    }
    v
}

fn document_json(host: &mut dyn Host) -> R<Value> {
    let mode = host.mode();
    let active = *host.active();
    let titles: Vec<String> = host.tabs().iter().map(|t| t.title.clone()).collect();
    let t = tab(host)?;
    let labels = t.history.labels();
    let pos = t.history.position();
    Ok(json!({
        "mode": mode,
        "documents": titles,
        "active": active,
        "title": t.title,
        "width": t.doc.width,
        "height": t.doc.height,
        "path": t.path.as_ref().map(|p| p.display().to_string()),
        "unsaved_changes": t.dirty,
        "selected_layer": t.selected,
        "history": { "steps": labels[..pos].iter().rev().take(10).collect::<Vec<_>>(), "can_redo": pos < labels.len() },
        "layers_bottom_to_top": t.doc.layers.iter().map(layer_json).collect::<Vec<_>>(),
    }))
}

// ---------- changes ----------

/// Run the changes as one history step "AI: <label of the first command>".
fn step<T>(t: &mut DocTab, f: impl FnOnce(&mut DocTab) -> R<T>) -> R<T> {
    t.commit_edit();
    let limit = t.history.limit();
    t.history.set_limit(usize::MAX);
    let n = t.history.position();
    let r = f(t);
    if let Some(first) = t.history.labels().get(n).cloned() {
        t.history.squash_since(n, &format!("AI: {first}"));
    }
    t.history.set_limit(limit);
    r
}

fn layer_id(t: &DocTab, a: &Args) -> R<LayerId> {
    let id = a.req_u64("layer")?;
    if t.doc.find(id).is_none() {
        let mut ids = Vec::new();
        fn go(ls: &[Layer], out: &mut Vec<String>) {
            for l in ls {
                out.push(format!("{} ({})", l.id, l.name));
                if let Some(c) = l.children() {
                    go(c, out);
                }
            }
        }
        go(&t.doc.layers, &mut ids);
        return Err(format!(
            "No layer {id}. Layers: {}.",
            if ids.is_empty() {
                "none".into()
            } else {
                ids.join(", ")
            }
        ));
    }
    Ok(id)
}

/// Replace a layer with a changed copy (sanitised); a locked one is an error.
fn modify(t: &mut DocTab, id: LayerId, f: impl FnOnce(&mut Layer) -> R<()>) -> R<()> {
    if t.is_locked(id) {
        return Err(format!("Layer {id} is locked."));
    }
    let before = t.doc.find(id).cloned().ok_or(format!("No layer {id}."))?;
    let mut layers = vec![before.clone()];
    f(&mut layers[0])?;
    gc_algos::sanitize_layers(&mut layers);
    let layer = layers.pop().expect("one layer");
    if layer != before {
        t.push(Box::new(ReplaceLayer::new(layer, "Edit")));
    }
    Ok(())
}

/// RFC 7386: `null` removes a key, objects are merged, the rest is replaced.
fn merge(target: &mut Value, patch: &Value) {
    if let Value::Object(p) = patch {
        if !target.is_object() {
            *target = Value::Object(Map::new());
        }
        let t = target.as_object_mut().expect("object");
        for (k, v) in p {
            if v.is_null() {
                t.remove(k);
            } else {
                merge(t.entry(k.clone()).or_insert(Value::Null), v);
            }
        }
    } else {
        *target = patch.clone();
    }
}

fn blend(s: &str) -> R<BlendMode> {
    serde_json::from_value(Value::String(s.into())).map_err(|_| {
        format!(
            "Unknown blend mode '{s}'. Valid: {}.",
            BlendMode::ALL
                .iter()
                .filter_map(|b| serde_json::to_value(b).ok())
                .filter_map(|v| v.as_str().map(String::from))
                .collect::<Vec<_>>()
                .join(", ")
        )
    })
}

fn palette(host: &dyn Host, v: &Value) -> R<Palette> {
    match v {
        Value::String(name) => host
            .palettes()
            .into_iter()
            .find(|p| p.name.eq_ignore_ascii_case(name))
            .ok_or_else(|| format!("Unknown palette '{name}'. See list_palettes.")),
        Value::Array(items) => {
            let colors = items
                .iter()
                .map(|c| {
                    c.as_str()
                        .ok_or("Palette colors must be hex strings.".to_string())
                })
                .map(|c| c.and_then(color))
                .collect::<R<Vec<_>>>()?;
            if colors.len() < 2 {
                return Err("A palette needs at least 2 colors.".into());
            }
            Ok(Palette {
                name: "AI".into(),
                category: crate::palettes::CUSTOM_CATEGORY.into(),
                colors,
            })
        }
        _ => Err("'palette' must be a palette name or an array of hex colors.".into()),
    }
}

/// Validate and merge effect parameters.
fn merge_params(e: &mut gc_core::EffectInstance, params: &Map<String, Value>) -> R<()> {
    use gc_core::Control;
    let meta = effect(&e.algo_id)?.meta();
    for (k, v) in params {
        let Some(def) = meta.controls.iter().find(|d| d.id == k) else {
            return Err(format!(
                "Effect '{}' has no parameter '{k}'. Parameters: {}.",
                meta.id,
                join(meta.controls.iter().map(|d| d.id))
            ));
        };
        let pv = match (&def.control, v) {
            (Control::Slider { .. } | Control::Dial { .. }, Value::Number(n)) => {
                ParamValue::Num(n.as_f64().unwrap_or_default())
            }
            (Control::Toggle { .. }, Value::Bool(b)) => ParamValue::Bool(*b),
            (Control::Dropdown { options, .. }, Value::String(s)) => {
                if !options.contains(&s.as_str()) {
                    return Err(format!("'{k}' must be one of: {}.", options.join(", ")));
                }
                ParamValue::Text(s.clone())
            }
            (Control::Text { .. } | Control::File { .. }, Value::String(s)) => {
                ParamValue::Text(s.clone())
            }
            (Control::Bands { .. }, Value::String(s)) => {
                ParamValue::Text(gc_core::bands::sanitize(s))
            }
            _ => {
                return Err(format!(
                    "'{k}' must be of kind {}.",
                    control_json(def)["kind"]
                ));
            }
        };
        e.params.0.insert(k.clone(), pv);
    }
    Ok(())
}

/// Shared layer properties from the arguments (`add_effect`, `update_layer`).
fn apply_props(host: &dyn Host, l: &mut Layer, a: &Args) -> R<()> {
    if let Some(p) = a.obj("patch")? {
        let keep_mask = l.mask.take();
        let keep_pixels = match &l.kind {
            LayerKind::Image(il) => Some(il.image.clone()),
            _ => None,
        };
        let keep_children = match &mut l.kind {
            LayerKind::Group { children, .. } => Some(std::mem::take(children)),
            _ => None,
        };
        let mut v = raw_json(l);
        let ty = v["kind"]["type"].clone();
        merge(&mut v, &Value::Object(p.clone()));
        if v["kind"]["type"] != ty {
            return Err("The layer type cannot be changed.".into());
        }
        v["id"] = l.id.into();
        let nl: Layer = serde_json::from_value(v).map_err(|e| format!("Bad patch: {e}"))?;
        // The same checks as a loaded file: values within bounds, known keys and effects.
        let mut one = vec![nl];
        let warnings = gc_algos::sanitize_layers(&mut one);
        let Some(mut nl) = one.pop() else {
            return Err(format!("Bad patch: {}", warnings.join("; ")));
        };
        nl.mask = keep_mask;
        if let (LayerKind::Image(il), Some(px)) = (&mut nl.kind, keep_pixels) {
            il.image = px;
        }
        if let (LayerKind::Group { children, .. }, Some(c)) = (&mut nl.kind, keep_children) {
            *children = c;
        }
        *l = nl;
    }
    if let Some(n) = a.str("name")? {
        l.name = n.into();
    }
    if let Some(v) = a.bool("visible")? {
        l.visible = v;
    }
    if let Some(o) = a.f64("opacity")? {
        l.opacity = o.clamp(0.0, 1.0) as f32;
    }
    if let Some(b) = a.str("blend")? {
        l.blend = blend(b)?;
    }
    if let Some(c) = a.bool("clip")? {
        l.clip = c;
    }
    if let Some(v) = a.bool("isolated")? {
        let LayerKind::Group { isolated, .. } = &mut l.kind else {
            return Err("'isolated' applies only to groups.".into());
        };
        *isolated = v;
    }
    let params = a.obj("params")?;
    let pal = a.get("palette");
    let motion = a.get("motion");
    let place = a.get("place");
    if params.is_some() || pal.is_some() || motion.is_some() || place.is_some() {
        let LayerKind::Effect(e) = &mut l.kind else {
            return Err(
                "'params', 'palette', 'motion' and 'place' apply only to effect layers.".into(),
            );
        };
        if let Some(p) = place {
            let mut p: gc_core::Place =
                serde_json::from_value(p.clone()).map_err(|e| format!("Bad place: {e}"))?;
            p.clamp();
            e.place = p;
        }
        if let Some(m) = motion {
            let mut m: gc_core::Motion =
                serde_json::from_value(m.clone()).map_err(|e| format!("Bad motion: {e}"))?;
            let valid = gc_algos::anim::targets(e);
            if let Some(bad) = m.lfos.iter().find(|l| !valid.contains(&l.target)) {
                return Err(format!(
                    "Unknown lfo target '{}'. Valid: {}.",
                    bad.target,
                    valid.join(", ")
                ));
            }
            if let Some(bad) = m
                .tracks
                .iter()
                .find(|tr| tr.target != gc_core::TIME_TARGET && !valid.contains(&tr.target))
            {
                return Err(format!(
                    "Unknown track target '{}'. Valid: time, {}.",
                    bad.target,
                    valid.join(", ")
                ));
            }
            for tr in &mut m.tracks {
                for k in &mut tr.keys {
                    k.t = if k.t.is_finite() {
                        k.t.clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                }
                tr.sort();
            }
            m.tracks.retain(|tr| !tr.keys.is_empty());
            e.motion = m;
        }
        if let Some(p) = params {
            merge_params(e, p)?;
        }
        if let Some(p) = pal {
            e.palette = palette(host, p)?;
        }
    }
    Ok(())
}

fn added(host: &mut dyn Host, id: LayerId) -> R<Reply> {
    let t = tab(host)?;
    let l = t.doc.find(id).ok_or("The layer was not added.")?;
    Ok(Reply::json(json!({ "layer": id, "added": layer_json(l) })))
}

fn add_effect(host: &mut dyn Host, a: &Args) -> R<Reply> {
    let meta = effect(a.req_str("effect")?)?.meta();
    let algo = meta.id;
    let mut inst = gc_core::EffectInstance::new(algo);
    inst.params = crate::state::default_params(algo);
    // Everything is validated before the document changes.
    let mut probe = Layer::new(0, meta.name, LayerKind::Effect(Box::new(inst)));
    apply_props(host, &mut probe, a)?;
    let t = tab(host)?;
    let id = step(t, |t| {
        let id = t.apply_effect(algo);
        modify(t, id, |l| {
            let mask = l.mask.take();
            *l = probe;
            l.id = id;
            l.mask = mask;
            Ok(())
        })?;
        Ok(id)
    })?;
    added(host, id)
}

fn add_preset(host: &mut dyn Host, a: &Args) -> R<Reply> {
    let key = a.req_str("preset")?;
    let p = crate::presets::BUILTIN
        .iter()
        .find(|p| p.key == key)
        .ok_or_else(|| {
            format!(
                "Unknown preset '{key}'. Valid: {}.",
                join(crate::presets::BUILTIN.iter().map(|p| p.key))
            )
        })?;
    let name = host.i18n().tr(&format!("preset-{key}"));
    let t = tab(host)?;
    let id = step(t, |t| Ok(t.add_group(&name, (p.layers)())))?;
    added(host, id)
}

fn add_text(host: &mut dyn Host, a: &Args) -> R<Reply> {
    let text = a.req_str("text")?;
    if text.trim().is_empty() {
        return Err("'text' is empty.".into());
    }
    if let Some(f) = a.str("font")?
        && !families().iter().any(|x| x.eq_ignore_ascii_case(f))
    {
        let fl = f.to_lowercase();
        let near: Vec<&str> = families()
            .iter()
            .filter(|x| x.to_lowercase().contains(&fl) || fl.contains(&x.to_lowercase()))
            .map(String::as_str)
            .take(15)
            .collect();
        return Err(format!(
            "Font '{f}' is not installed.{}",
            if near.is_empty() {
                " See list_fonts.".to_string()
            } else {
                format!(" Similar: {}.", near.join(", "))
            }
        ));
    }
    let fill = a.str("color")?.map(color).transpose()?;
    let align = match a.str("align")? {
        None => None,
        Some(s) => Some(
            serde_json::from_value::<gc_core::TextAlign>(Value::String(s.into()))
                .map_err(|_| "align must be left, center or right.".to_string())?,
        ),
    };
    let name: String = text
        .lines()
        .next()
        .unwrap_or(text)
        .chars()
        .take(32)
        .collect();
    let t = tab(host)?;
    let at = [
        a.f64("x")?.map_or(t.doc.width as f32 / 2.0, |v| v as f32),
        a.f64("y")?.map_or(t.doc.height as f32 / 2.0, |v| v as f32),
    ];
    let id = step(t, |t| {
        let id = t.add_text(&name, text, at);
        modify(t, id, |l| {
            let LayerKind::Text(tl) = &mut l.kind else {
                return Ok(());
            };
            if let Some(s) = a.f64("size")? {
                tl.size = s.max(1.0) as f32;
            }
            if let Some(f) = a.str("font")? {
                tl.font.family = families()
                    .iter()
                    .find(|x| x.eq_ignore_ascii_case(f))
                    .cloned()
                    .unwrap_or_default();
            }
            if let Some(b) = a.bool("bold")? {
                tl.font.bold = b;
            }
            if let Some(i) = a.bool("italic")? {
                tl.font.italic = i;
            }
            if let Some(c) = fill {
                tl.fill = gc_core::Fill::Solid { color: c };
            }
            if let Some(al) = align {
                tl.align = al;
            }
            Ok(())
        })?;
        Ok(id)
    })?;
    added(host, id)
}

fn add_adjustment(host: &mut dyn Host, a: &Args) -> R<Reply> {
    let mut adj = gc_core::Adjustments::default();
    if let Some(s) = a.obj("settings")? {
        let mut v = serde_json::to_value(&adj).unwrap_or_default();
        let known: Vec<String> = v
            .as_object()
            .map_or_else(Vec::new, |o| o.keys().cloned().collect());
        if let Some(bad) = s.keys().find(|k| !known.contains(k)) {
            return Err(format!(
                "Unknown adjustment '{bad}'. Fields: {}.",
                known.join(", ")
            ));
        }
        merge(&mut v, &Value::Object(s.clone()));
        adj = serde_json::from_value(v).map_err(|e| format!("Bad settings: {e}"))?;
    }
    let name = match a.str("name")? {
        Some(n) => n.to_string(),
        None => host.i18n().tr("layer-name-adjust"),
    };
    let t = tab(host)?;
    let id = step(t, |t| {
        let id = t.add_adjustment(&name);
        modify(t, id, |l| {
            l.kind = LayerKind::Adjustment(adj);
            Ok(())
        })?;
        Ok(id)
    })?;
    added(host, id)
}

fn add_lens(host: &mut dyn Host, a: &Args) -> R<Reply> {
    use crate::ui::falloff::LensTool;
    let name = a.req_str("lens")?;
    let tool = LensTool::ALL
        .into_iter()
        .find(|l| l.key().trim_start_matches("lens-") == name)
        .ok_or_else(|| {
            format!(
                "Unknown lens '{name}'. Valid: {}.",
                join(
                    LensTool::ALL
                        .iter()
                        .map(|l| l.key().trim_start_matches("lens-"))
                )
            )
        })?;
    let label = host.i18n().tr(tool.key());
    let t = tab(host)?;
    let id = step(t, |t| Ok(t.add_lens_tool(tool, &label)))?;
    added(host, id)
}

fn changed(host: &mut dyn Host, id: LayerId) -> R<Reply> {
    let t = tab(host)?;
    let l = t.doc.find(id).ok_or("The layer is gone.")?;
    Ok(Reply::json(json!({ "layer": layer_json(l) })))
}

fn update_layer(host: &mut dyn Host, a: &Args) -> R<Reply> {
    let id = layer_id(tab(host)?, a)?;
    let mut probe = tab(host)?.doc.find(id).cloned().expect("found");
    apply_props(host, &mut probe, a)?;
    let t = tab(host)?;
    step(t, |t| {
        modify(t, id, |l| {
            *l = probe;
            Ok(())
        })
    })?;
    changed(host, id)
}

fn set_layer_style(host: &mut dyn Host, a: &Args) -> R<Reply> {
    let t = tab(host)?;
    let id = layer_id(t, a)?;
    if t.is_locked(id) {
        return Err(format!("Layer {id} is locked."));
    }
    let current = t.doc.find(id).and_then(|l| l.style.as_deref().cloned());
    let style = if a.bool("clear")? == Some(true) {
        None
    } else {
        let mut st = match a.str("preset")? {
            Some(k) => {
                let s = crate::styles::BUILTIN
                    .iter()
                    .find(|s| s.key == k)
                    .ok_or_else(|| {
                        format!(
                            "Unknown style '{k}'. Valid: {}.",
                            join(crate::styles::BUILTIN.iter().map(|s| s.key))
                        )
                    })?;
                (s.make)()
            }
            None => current.unwrap_or_default(),
        };
        if let Some(p) = a.obj("style")? {
            let mut v = serde_json::to_value(&st).unwrap_or_default();
            let parts: Vec<String> = v
                .as_object()
                .map_or_else(Vec::new, |o| o.keys().cloned().collect());
            if let Some(bad) = p.keys().find(|k| !parts.contains(k)) {
                return Err(format!(
                    "Unknown style part '{bad}'. Parts: {}.",
                    parts.join(", ")
                ));
            }
            merge(&mut v, &Value::Object(p.clone()));
            st = serde_json::from_value::<LayerStyle>(v).map_err(|e| format!("Bad style: {e}"))?;
        } else if a.str("preset")?.is_none() {
            return Err("Give 'preset', 'style' or 'clear'.".into());
        }
        st.sanitize();
        Some(st)
    };
    step(t, |t| {
        t.set_style(id, style);
        Ok(())
    })?;
    changed(host, id)
}

fn remove_layer(host: &mut dyn Host, a: &Args) -> R<Reply> {
    let t = tab(host)?;
    let id = layer_id(t, a)?;
    if t.is_locked(id) {
        return Err(format!("Layer {id} is locked."));
    }
    step(t, |t| {
        t.selected = Some(id);
        t.extra.clear();
        t.delete_targets();
        Ok(())
    })?;
    if tab(host)?.doc.find(id).is_some() {
        return Err(format!("Layer {id} could not be deleted."));
    }
    Ok(Reply::json(json!({ "removed": id })))
}

fn move_layer(host: &mut dyn Host, a: &Args) -> R<Reply> {
    let t = tab(host)?;
    let id = layer_id(t, a)?;
    let index = a.req_u64("index")? as usize;
    let parent = a.u64("parent")?;
    if let Some(p) = parent
        && t.doc.find(p).and_then(|l| l.children()).is_none()
    {
        return Err(format!("Layer {p} is not a group."));
    }
    let ok = step(t, |t| Ok(t.move_layers(&[id], parent, index)))?;
    if !ok {
        return Err(format!(
            "Cannot move layer {id} there (locked, into itself, or index out of range)."
        ));
    }
    changed(host, id)
}

fn randomize(host: &mut dyn Host, a: &Args) -> R<Reply> {
    let seed = a.u64("seed")?.unwrap_or_else(crate::random::fresh_seed);
    let name = host.i18n().tr("preset-random");
    let t = tab(host)?;
    match a.u64("layer")? {
        None => {
            let id = step(t, |t| {
                Ok(t.add_group(&name, crate::random::random_style(seed)))
            })?;
            added(host, id)
        }
        Some(_) => {
            let id = layer_id(t, a)?;
            let ok = step(t, |t| {
                t.selected = Some(id);
                Ok(t.randomize_selected(seed))
            })?;
            if !ok {
                return Err(format!(
                    "Layer {id} cannot be randomized: only unlocked effect or group layers."
                ));
            }
            changed(host, id)
        }
    }
}

fn undo_redo(host: &mut dyn Host, a: &Args, redo: bool) -> R<Reply> {
    let steps = a.u64("steps")?.unwrap_or(1).clamp(1, 100);
    let t = tab(host)?;
    let mut done = 0;
    for _ in 0..steps {
        let before = t.history.position();
        if redo {
            t.redo();
        } else {
            t.undo();
        }
        if t.history.position() == before {
            break;
        }
        done += 1;
    }
    let mut v = json!({ "document": document_json(host)? });
    v[if redo { "redone" } else { "undone" }] = done.into();
    Ok(Reply::json(v))
}

// ---------- rendering and files ----------

fn png(img: &Image) -> R<Vec<u8>> {
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

fn errors_json(r: &Rendered) -> Value {
    r.errors
        .iter()
        .map(|(id, e)| json!({ "layer": id, "error": e }))
        .collect()
}

fn render_preview(host: &mut dyn Host, a: &Args) -> R<Reply> {
    let max = a.u64("max_size")?.unwrap_or(1024).clamp(64, 1024) as f64;
    let t = tab(host)?;
    t.commit_edit();
    let (w, h) = (t.doc.width as f64, t.doc.height as f64);
    let s = (max / w.max(h)).min(1.0);
    let mut doc = crate::preview::scale_document_by(&t.doc, s, None);
    let frames = doc.anim.frames();
    let animated = gc_algos::anim::is_animated(&doc);
    if animated {
        let k = a.u64("frame")?.unwrap_or(0) as u32 % frames;
        gc_algos::anim::apply_frame(&mut doc.layers, doc.anim, k);
    }
    let r = host.render(&doc);
    let img = &*r.image;
    let mut reply = Reply::json(json!({
        "width": img.width(),
        "height": img.height(),
        "full_size": [w as u32, h as u32],
        "animated": animated,
        "frames": frames,
        "layer_errors": errors_json(&r),
    }));
    reply.png = Some(png(img)?);
    Ok(reply)
}

fn image_options(path: &Path, a: &Args) -> R<crate::image_export::ImageOptions> {
    use crate::image_export::{ImageFormat, Upscale};
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let format = match ext.as_str() {
        "png" => ImageFormat::Png,
        "jpg" | "jpeg" => ImageFormat::Jpeg,
        "webp" => ImageFormat::WebP,
        _ => return Err("The output must end in .png, .jpg or .webp.".into()),
    };
    Ok(crate::image_export::ImageOptions {
        format,
        quality: a.u64("quality")?.unwrap_or(92).clamp(1, 100) as u8,
        scale: a.f64("scale")?.unwrap_or(1.0).clamp(0.25, 4.0) as f32,
        upscale: match a.str("upscale")?.unwrap_or("detailed") {
            "detailed" => Upscale::Detailed,
            "smooth" => Upscale::Smooth,
            "pixel" => Upscale::Pixel,
            other => {
                return Err(format!(
                    "Unknown upscale '{other}': detailed, smooth or pixel."
                ));
            }
        },
        ..Default::default()
    })
}

fn out_path(a: &Args, k: &str) -> R<PathBuf> {
    let p = PathBuf::from(a.req_str(k)?);
    if !p.is_absolute() {
        return Err(format!("'{k}' must be an absolute path."));
    }
    Ok(p)
}

fn export_image(host: &mut dyn Host, a: &Args) -> R<Reply> {
    let path = out_path(a, "path")?;
    let opts = image_options(&path, a)?;
    let t = tab(host)?;
    t.commit_edit();
    let doc = t.doc.clone();
    let r = crate::image_export::render(&doc, &opts, host.accel());
    crate::image_export::encode(&r.image, &path, &opts)?;
    let (w, h) = r.image.dimensions();
    Ok(Reply::json(json!({
        "saved": path.display().to_string(),
        "width": w,
        "height": h,
        "layer_errors": errors_json(&r),
    })))
}

fn export_ascii(host: &mut dyn Host, a: &Args) -> R<Reply> {
    let path = out_path(a, "path")?;
    let t = tab(host)?;
    t.commit_edit();
    let is_ascii = |l: &Layer| matches!(&l.kind, LayerKind::Effect(e) if e.algo_id == "ascii");
    let id = match a.u64("layer")? {
        Some(_) => layer_id(t, a)?,
        None => {
            fn find(ls: &[Layer], f: &dyn Fn(&Layer) -> bool) -> Option<LayerId> {
                ls.iter().rev().find_map(|l| {
                    if f(l) {
                        Some(l.id)
                    } else {
                        l.children().and_then(|c| find(c, f))
                    }
                })
            }
            t.selected
                .filter(|&id| t.doc.find(id).is_some_and(is_ascii))
                .or_else(|| find(&t.doc.layers, &is_ascii))
                .ok_or("The document has no ASCII effect layer: add_effect ascii first.")?
        }
    };
    let doc = t.doc.clone();
    let grid = gc_algos::text::layer_grid(&doc, id, |d| (*host.render(d).image).clone())
        .ok_or(format!("Layer {id} is not an ASCII effect layer."))?;
    let txt = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("txt"));
    let title = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().to_string());
    let body = if txt {
        gc_algos::text::to_txt(&grid)
    } else {
        gc_algos::text::to_html(&grid, &title)
    };
    std::fs::write(&path, body).map_err(|e| e.to_string())?;
    Ok(Reply::json(json!({ "saved": path.display().to_string() })))
}

fn save(host: &mut dyn Host, a: &Args) -> R<Reply> {
    let t = tab(host)?;
    let path = match a.str("path")? {
        Some(_) => out_path(a, "path")?,
        None => t
            .path
            .clone()
            .ok_or("The document has no project file yet: give 'path'.")?,
    };
    if !path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("gcraft"))
    {
        return Err("The project path must end in .gcraft.".into());
    }
    save_project(t, &path)?;
    Ok(Reply::json(json!({ "saved": path.display().to_string() })))
}

/// Layers for batch processing: a preset or the active document's stack, fitted to the size.
type LayersFor = Box<dyn Fn(u32, u32) -> Vec<Layer>>;

fn stack_for(host: &mut dyn Host, preset: Option<&str>) -> R<LayersFor> {
    if let Some(key) = preset {
        let p = crate::presets::BUILTIN
            .iter()
            .find(|p| p.key == key)
            .ok_or_else(|| {
                format!(
                    "Unknown preset '{key}'. Valid: {}.",
                    join(crate::presets::BUILTIN.iter().map(|p| p.key))
                )
            })?;
        return Ok(Box::new(move |_, _| (p.layers)()));
    }
    let t = tab(host)
        .map_err(|_| "Give 'preset' or open a document whose layers to use.".to_string())?;
    t.commit_edit();
    if t.doc.layers.is_empty() {
        return Err("The active document has no layers: give 'preset'.".into());
    }
    let doc = t.doc.clone();
    Ok(Box::new(move |w, h| {
        if (w, h) == (doc.width, doc.height) {
            doc.layers.clone()
        } else {
            doc.transformed(gc_core::transform::Transform::Resize {
                w,
                h,
                filter: gc_core::transform::Resample::Lanczos,
            })
            .layers
        }
    }))
}

/// Unique ids (they are zero in presets) and sanitisation.
fn fresh_ids(mut layers: Vec<Layer>) -> Vec<Layer> {
    let mut next = 1;
    gc_core::doc::reassign_ids(&mut layers, &mut || {
        next += 1;
        next - 1
    });
    gc_algos::sanitize_layers(&mut layers);
    layers
}

fn is_image(p: &Path) -> bool {
    p.extension().is_some_and(|e| {
        matches!(
            e.to_string_lossy().to_lowercase().as_str(),
            "png" | "jpg" | "jpeg" | "webp" | "bmp" | "tif" | "tiff" | "gif"
        )
    })
}

fn batch_apply(host: &mut dyn Host, a: &Args) -> R<Reply> {
    let inputs: Vec<PathBuf> = match a.get("inputs") {
        Some(Value::Array(v)) => v
            .iter()
            .map(|x| {
                x.as_str()
                    .map(PathBuf::from)
                    .ok_or("'inputs' must be paths.")
            })
            .collect::<Result<_, _>>()?,
        _ => return Err("'inputs' must be an array of paths.".into()),
    };
    let mut files = Vec::new();
    for p in inputs {
        if p.is_dir() {
            let mut v: Vec<PathBuf> = std::fs::read_dir(&p)
                .map_err(|e| format!("{}: {e}", p.display()))?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.is_file() && is_image(p))
                .collect();
            v.sort();
            files.extend(v);
        } else if p.is_file() {
            files.push(p);
        } else {
            return Err(format!("Not found: {}", p.display()));
        }
    }
    if files.is_empty() {
        return Err("No images to process.".into());
    }
    let out_dir = out_path(a, "output_dir")?;
    std::fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;
    let ext = a.str("format")?.unwrap_or("png");
    let opts = image_options(Path::new(&format!("x.{ext}")), &Args(&Map::new()))?;
    let layers_for = stack_for(host, a.str("preset")?)?;
    let mut saved = Vec::new();
    let mut failed = Vec::new();
    for f in files {
        let img = match image::open(&f) {
            Ok(i) => i.to_rgba8(),
            Err(e) => {
                failed.push(json!({ "file": f.display().to_string(), "error": e.to_string() }));
                continue;
            }
        };
        let mut doc = Document::new(img);
        doc.layers = fresh_ids(layers_for(doc.width, doc.height));
        doc.next_id = u64::MAX / 2;
        let r = crate::image_export::render(&doc, &opts, host.accel());
        let stem = f
            .file_stem()
            .map_or_else(|| "image".into(), |s| s.to_string_lossy().to_string());
        let out = out_dir.join(format!("{stem}-glitch.{}", opts.format.extension()));
        match crate::image_export::encode(&r.image, &out, &opts) {
            Ok(()) => saved.push(out.display().to_string()),
            Err(e) => failed.push(json!({ "file": f.display().to_string(), "error": e })),
        }
    }
    Ok(Reply::json(json!({ "saved": saved, "failed": failed })))
}

fn export_video(host: &mut dyn Host, a: &Args) -> R<Reply> {
    let input = PathBuf::from(a.req_str("input")?);
    if !input.is_file() {
        return Err(format!("File not found: {}", input.display()));
    }
    let out = out_path(a, "output")?;
    let format = match out
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .as_deref()
    {
        Some("mp4") => gc_video::Format::Mp4,
        Some("webm") => gc_video::Format::WebM,
        Some("gif") => gc_video::Format::Gif,
        _ => return Err("The output must end in .mp4, .webm or .gif.".into()),
    };
    let tools = gc_video::Tools::locate()
        .ok_or("FFmpeg was not found: install it or put ffmpeg.exe next to Glitch Craft.")?;
    let info = gc_video::probe(&tools, &input)?;
    let layers_for = stack_for(host, a.str("preset")?)?;
    let layers = fresh_ids(layers_for(info.width, info.height));
    let opts = gc_video::ExportOptions {
        format,
        quality: a.u64("quality")?.unwrap_or(80).clamp(1, 100) as u8,
        ..Default::default()
    };
    let id = host.videos().iter().map(|j| j.id).max().unwrap_or(0) + 1;
    let progress = Arc::new(gc_video::Progress::default());
    let result = Arc::new(std::sync::Mutex::new(None));
    let accel = host.accel();
    let (p, r, o) = (progress.clone(), result.clone(), out.clone());
    std::thread::spawn(move || {
        let job = gc_video::export::ExportJob {
            source: &input,
            info: &info,
            range: (0, info.frames),
            layers: &layers,
            opts: &opts,
            out: &o,
            cache: None,
        };
        let res = gc_video::export::export_video(&tools, &job, accel, &p, &AtomicBool::new(false));
        *r.lock().unwrap_or_else(|e| e.into_inner()) = Some(res);
    });
    host.videos().push(VideoJob {
        id,
        out,
        progress,
        result,
    });
    Ok(Reply::json(json!({ "job": id, "status": "started" })))
}

fn set_animation(host: &mut dyn Host, a: &Args) -> R<Reply> {
    let t = tab(host)?;
    let mut anim = t.doc.anim;
    if let Some(d) = a.f64("duration")? {
        anim.duration = d as f32;
    }
    if let Some(f) = a.u64("fps")? {
        anim.fps = f.min(60) as u32;
    }
    anim.duration = anim.duration();
    anim.fps = anim.fps();
    step(t, |t| {
        t.set_animation(anim);
        Ok(())
    })?;
    let a = &t.doc.anim;
    Ok(Reply::json(json!({
        "duration": a.duration,
        "fps": a.fps,
        "frames": a.frames(),
        "animated": gc_algos::anim::is_animated(&t.doc),
    })))
}

fn export_animation(host: &mut dyn Host, a: &Args) -> R<Reply> {
    let out = out_path(a, "path")?;
    let format = match out
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .as_deref()
    {
        Some("mp4") => gc_video::Format::Mp4,
        Some("webm") => gc_video::Format::WebM,
        Some("gif") => gc_video::Format::Gif,
        _ => return Err("The output must end in .mp4, .webm or .gif.".into()),
    };
    let tools = gc_video::Tools::locate()
        .ok_or("FFmpeg was not found: install it or put ffmpeg.exe next to Glitch Craft.")?;
    let scale = a.f64("scale")?.unwrap_or(1.0).clamp(0.1, 1.0);
    let repeat = a.u64("repeat")?.unwrap_or(1).clamp(1, 20) as u32;
    let quality = a.u64("quality")?.unwrap_or(80).clamp(1, 100) as u8;
    let t = tab(host)?;
    t.commit_edit();
    if !gc_algos::anim::is_animated(&t.doc) {
        return Err("Nothing moves in this document: add a motion effect or give an effect `motion` (boil or lfos).".into());
    }
    let doc = crate::preview::scale_document_by(&t.doc, scale, None);
    let frames = doc.anim.frames() * repeat;
    let opts = gc_video::ExportOptions {
        format,
        quality,
        ..Default::default()
    };
    let id = host.videos().iter().map(|j| j.id).max().unwrap_or(0) + 1;
    let progress = Arc::new(gc_video::Progress::default());
    let result = Arc::new(std::sync::Mutex::new(None));
    let accel = host.accel();
    let (p, r, o) = (progress.clone(), result.clone(), out.clone());
    std::thread::spawn(move || {
        let job = gc_video::export::AnimJob {
            doc: &doc,
            repeat,
            opts: &opts,
            out: &o,
            fps: None,
            pingpong: false,
        };
        let res = gc_video::export_animation(&tools, &job, accel, &p, &AtomicBool::new(false));
        *r.lock().unwrap_or_else(|e| e.into_inner()) = Some(res);
    });
    host.videos().push(VideoJob {
        id,
        out,
        progress,
        result,
    });
    Ok(Reply::json(
        json!({ "job": id, "status": "started", "frames": frames }),
    ))
}

fn video_status(host: &mut dyn Host, a: &Args) -> Reply {
    use std::sync::atomic::Ordering;
    let want = a.u64("job").ok().flatten();
    let jobs: Vec<Value> = host
        .videos()
        .iter()
        .filter(|j| want.is_none_or(|w| w == j.id))
        .map(|j| {
            let res = j.result.lock().unwrap_or_else(|e| e.into_inner());
            let status = match &*res {
                None => json!("running"),
                Some(Ok(())) => json!("done"),
                Some(Err(e)) => json!(format!("failed: {e}")),
            };
            json!({
                "job": j.id,
                "output": j.out.display().to_string(),
                "frames_done": j.progress.done.load(Ordering::Relaxed),
                "frames_total": j.progress.total.load(Ordering::Relaxed),
                "status": status,
            })
        })
        .collect();
    Reply::json(Value::Array(jobs))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::HeadlessHost;

    fn host() -> HeadlessHost {
        let mut h = HeadlessHost::new(None);
        let img = Image::from_fn(96, 64, |x, y| {
            image::Rgba([(x * 2) as u8, (y * 3) as u8, ((x + y) * 2) as u8, 255])
        });
        h.add_tab(DocTab::new(Document::new(img), "test"));
        h
    }

    fn ok(h: &mut HeadlessHost, tool: &str, args: Value) -> Value {
        let r = call(h, tool, &args).unwrap_or_else(|e| panic!("{tool}: {e}"));
        serde_json::from_str(&r.text).unwrap_or(Value::Null)
    }

    fn err(h: &mut HeadlessHost, tool: &str, args: Value) -> String {
        call(h, tool, &args).expect_err("must fail")
    }

    #[test]
    fn preset_preview_and_one_history_step() {
        let mut h = host();
        let plain = call(&mut h, "render_preview", &json!({})).unwrap();
        let v = ok(&mut h, "add_preset", json!({ "preset": "classic-1bit" }));
        assert!(v["layer"].as_u64().is_some());
        assert_eq!(
            h.tabs[0].history.labels(),
            vec!["AI: Add layer".to_string()]
        );
        let r = call(&mut h, "render_preview", &json!({ "max_size": 64 })).unwrap();
        let png = r.png.expect("png");
        let img = image::load_from_memory(&png).unwrap();
        assert_eq!((img.width(), img.height()), (64, 42));
        assert_ne!(Some(png), plain.png);
        ok(&mut h, "undo", json!({}));
        assert!(h.tabs[0].doc.layers.is_empty());
    }

    #[test]
    fn animation_tools_set_motion_preview_frames_and_refuse_still_docs() {
        let mut h = host();
        let e = err(&mut h, "export_animation", json!({ "path": "rel.mp4" }));
        assert!(e.contains("absolute"), "{e}");
        let v = ok(&mut h, "set_animation", json!({ "duration": 1, "fps": 12 }));
        assert_eq!(v["frames"], 12);
        assert_eq!(v["animated"], false);
        let e = err(
            &mut h,
            "add_effect",
            json!({ "effect": "mosaic", "motion": { "lfos": [{ "target": "nope", "from": 1, "to": 2 }] } }),
        );
        assert!(e.contains("Unknown lfo target"), "{e}");
        ok(
            &mut h,
            "add_effect",
            json!({ "effect": "mosaic", "motion": { "lfos": [{ "target": "opacity", "from": 0.2, "to": 1, "cycles": 1 }] } }),
        );
        let f = |h: &mut HeadlessHost, k: u32| {
            call(h, "render_preview", &json!({ "frame": k }))
                .unwrap()
                .png
                .unwrap()
        };
        assert_ne!(f(&mut h, 0), f(&mut h, 3));
        assert_eq!(f(&mut h, 0), f(&mut h, 12), "frames wrap around the loop");
        let v = ok(&mut h, "get_document", json!({}));
        assert!(v.to_string().contains("lfos"), "{v}");
        // Keyframe tracks: the target is checked, keys come back sorted by time.
        let e = err(
            &mut h,
            "add_effect",
            json!({ "effect": "mosaic", "motion": { "tracks": [{ "target": "nope", "keys": [{ "t": 0, "v": 1 }] }] } }),
        );
        assert!(e.contains("Unknown track target"), "{e}");
        let v = ok(
            &mut h,
            "add_effect",
            json!({ "effect": "mosaic", "motion": { "tracks": [{ "target": "opacity", "keys": [
                { "t": 0.5, "v": 1, "ease_in": { "curve": { "influence": 0.5, "slope": 0 } } },
                { "t": 0, "v": 0.1 }
            ] }] } }),
        );
        let id = v["layer"].as_u64().unwrap();
        let t = &h.tabs[0];
        let l = t.doc.find(id).unwrap();
        let LayerKind::Effect(e) = &l.kind else {
            panic!("effect")
        };
        let keys = &e.motion.tracks[0].keys;
        assert_eq!((keys[0].t, keys[1].t), (0.0, 0.5));
        assert!(matches!(keys[1].ease_in, gc_core::Ease::Curve { .. }));
        // The result of an effect can be moved and scaled.
        let v = ok(
            &mut h,
            "add_effect",
            json!({ "effect": "mosaic", "place": { "x": 0.25, "scale": 99 } }),
        );
        let id = v["layer"].as_u64().unwrap();
        let LayerKind::Effect(e) = &h.tabs[0].doc.find(id).unwrap().kind else {
            panic!("effect")
        };
        assert_eq!((e.place.x, e.place.y, e.place.scale), (0.25, 0.0, 99.0));
    }

    #[test]
    fn preview_is_at_most_1024() {
        let mut h = HeadlessHost::new(None);
        ok(
            &mut h,
            "new_document",
            json!({ "width": 2000, "height": 1000 }),
        );
        let r = call(&mut h, "render_preview", &json!({ "max_size": 4000 })).unwrap();
        let img = image::load_from_memory(&r.png.unwrap()).unwrap();
        assert_eq!((img.width(), img.height()), (1024, 512));
    }

    #[test]
    fn errors_list_valid_values() {
        let mut h = HeadlessHost::new(None);
        assert!(err(&mut h, "get_document", json!({})).contains("open_image"));
        let mut h = host();
        let e = err(&mut h, "add_effect", json!({ "effect": "nope" }));
        assert!(e.contains("floyd-steinberg"), "{e}");
        let e = err(
            &mut h,
            "add_effect",
            json!({ "effect": "halftone", "params": { "zzz": 1 } }),
        );
        assert!(e.contains("mode"), "{e}");
        let e = err(
            &mut h,
            "add_effect",
            json!({ "effect": "halftone", "params": { "mode": "x" } }),
        );
        assert!(e.contains("cmyk, grayscale, rgb"), "{e}");
        let e = err(
            &mut h,
            "add_effect",
            json!({ "effect": "halftone", "blend": "nope" }),
        );
        assert!(e.contains("multiply"), "{e}");
        let e = err(&mut h, "add_preset", json!({ "preset": "nope" }));
        assert!(e.contains("classic-1bit"), "{e}");
        let e = err(&mut h, "list_effects", json!({ "category": "nope" }));
        assert!(e.contains("dithering"), "{e}");
        let e = err(&mut h, "update_layer", json!({ "layer": 99 }));
        assert!(e.contains("No layer 99"), "{e}");
        let e = err(&mut h, "frobnicate", json!({}));
        assert!(e.contains("render_preview"), "{e}");
        // Nothing changed.
        assert!(h.tabs[0].history.labels().is_empty());
    }

    #[test]
    fn effect_params_palette_and_update() {
        let mut h = host();
        let v = ok(
            &mut h,
            "add_effect",
            json!({ "effect": "halftone", "params": { "mode": "rgb" }, "opacity": 0.5,
                    "palette": ["#000000", "#ff0000", "#ffffff"], "name": "Dots" }),
        );
        let id = v["layer"].as_u64().unwrap();
        let l = h.tabs[0].doc.find(id).unwrap();
        assert_eq!(l.name, "Dots");
        assert_eq!(l.opacity, 0.5);
        let LayerKind::Effect(e) = &l.kind else {
            panic!()
        };
        assert_eq!(
            e.params.0.get("mode"),
            Some(&ParamValue::Text("rgb".into()))
        );
        assert_eq!(e.palette.colors.len(), 3);
        assert_eq!(h.tabs[0].history.position(), 1);

        ok(
            &mut h,
            "update_layer",
            json!({ "layer": id, "blend": "multiply", "patch": { "kind": { "color_depth": 4 } } }),
        );
        let l = h.tabs[0].doc.find(id).unwrap();
        assert_eq!(l.blend, BlendMode::Multiply);
        let LayerKind::Effect(e) = &l.kind else {
            panic!()
        };
        assert_eq!(e.color_depth, 4);
        assert_eq!(h.tabs[0].history.labels()[1], "AI: Edit");
        let e = err(
            &mut h,
            "update_layer",
            json!({ "layer": id, "patch": { "kind": { "type": "text" } } }),
        );
        assert!(e.contains("type"), "{e}");
    }

    #[test]
    fn groups_switch_isolation() {
        let mut h = host();
        let g = ok(&mut h, "add_preset", json!({ "preset": "classic-1bit" }))["layer"]
            .as_u64()
            .unwrap();
        let isolated = |h: &HeadlessHost| {
            matches!(
                h.tabs[0].doc.find(g).unwrap().kind,
                LayerKind::Group { isolated: true, .. }
            )
        };
        assert!(!isolated(&h), "presets stay pass-through");
        ok(
            &mut h,
            "update_layer",
            json!({ "layer": g, "isolated": true }),
        );
        assert!(isolated(&h));
        let doc = ok(&mut h, "get_document", json!({}));
        assert!(doc.to_string().contains("\"isolated\":true"), "{doc}");
        let fx = ok(&mut h, "add_effect", json!({ "effect": "halftone" }))["layer"]
            .as_u64()
            .unwrap();
        let e = err(
            &mut h,
            "update_layer",
            json!({ "layer": fx, "isolated": true }),
        );
        assert!(e.contains("groups"), "{e}");
    }

    #[test]
    fn patch_keeps_image_pixels_and_mask() {
        let mut h = host();
        let px = Image::from_pixel(10, 8, image::Rgba([9, 8, 7, 255]));
        let id = h.tabs[0].place_image(px.clone(), "img");
        h.tabs[0].mask_from_selection();
        ok(
            &mut h,
            "update_layer",
            json!({ "layer": id, "patch": { "kind": { "x": 5 } }, "visible": false }),
        );
        let l = h.tabs[0].doc.find(id).unwrap();
        let LayerKind::Image(il) = &l.kind else {
            panic!()
        };
        assert_eq!((il.x, (*il.image).clone()), (5, px));
        assert!(!l.visible);
        // A patch is checked like a loaded file: keys on unknown targets go, values clamp.
        ok(
            &mut h,
            "update_layer",
            json!({ "layer": id, "patch": { "opacity": 7, "tracks": [
                { "target": "x", "keys": [{ "t": 0, "v": 1 }, { "t": 2, "v": 9 }] },
                { "target": "size", "keys": [{ "t": 0, "v": 1 }] }
            ] } }),
        );
        let l = h.tabs[0].doc.find(id).unwrap();
        assert_eq!(l.opacity, 1.0);
        assert_eq!(l.tracks.len(), 1);
        assert_eq!(l.tracks[0].keys[1].t, 1.0);
        let e = err(
            &mut h,
            "add_effect",
            json!({ "effect": "halftone", "patch": { "kind": { "algo_id": "nope" } } }),
        );
        assert!(e.contains("nope"), "{e}");
    }

    #[test]
    fn text_style_move_remove_and_lock() {
        let mut h = host();
        let t = ok(
            &mut h,
            "add_text",
            json!({ "text": "HI", "size": 20, "color": "#ff0000" }),
        )["layer"]
            .as_u64()
            .unwrap();
        let a = ok(
            &mut h,
            "add_adjustment",
            json!({ "settings": { "contrast": 30 } }),
        )["layer"]
            .as_u64()
            .unwrap();
        assert!(
            err(&mut h, "add_adjustment", json!({ "settings": { "zz": 1 } })).contains("contrast")
        );
        ok(
            &mut h,
            "set_layer_style",
            json!({ "layer": t, "preset": "neon" }),
        );
        assert!(h.tabs[0].doc.find(t).unwrap().style.is_some());
        ok(
            &mut h,
            "set_layer_style",
            json!({ "layer": t, "style": { "stroke": { "enabled": true, "size": 3 } } }),
        );
        let st = h.tabs[0].doc.find(t).unwrap().style.clone().unwrap();
        assert!(st.stroke.enabled);
        ok(
            &mut h,
            "set_layer_style",
            json!({ "layer": t, "clear": true }),
        );
        assert!(h.tabs[0].doc.find(t).unwrap().style.is_none());

        ok(&mut h, "move_layer", json!({ "layer": a, "index": 0 }));
        assert_eq!(h.tabs[0].doc.layers[0].id, a);
        ok(&mut h, "remove_layer", json!({ "layer": a }));
        assert!(h.tabs[0].doc.find(a).is_none());

        h.tabs[0].doc.find_mut(t).unwrap().locked = true;
        assert!(
            err(
                &mut h,
                "update_layer",
                json!({ "layer": t, "opacity": 0.1 })
            )
            .contains("locked")
        );
        assert!(err(&mut h, "remove_layer", json!({ "layer": t })).contains("locked"));
        let doc = ok(&mut h, "get_document", json!({}));
        assert_eq!(doc["mode"], "headless");
        assert_eq!(doc["layers_bottom_to_top"][0]["text"], "HI");
    }

    #[test]
    fn lists_and_describe() {
        let mut h = host();
        let v = ok(&mut h, "list_effects", json!({ "query": "floyd" }));
        assert!(
            v.as_array()
                .unwrap()
                .iter()
                .any(|e| e["id"] == "floyd-steinberg")
        );
        let v = ok(&mut h, "describe_effect", json!({ "effect": "halftone" }));
        assert!(
            v["controls"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["id"] == "mode")
        );
        assert!(
            ok(&mut h, "list_presets", json!({}))
                .as_array()
                .unwrap()
                .len()
                > 10
        );
        assert_eq!(
            ok(&mut h, "list_styles", json!({}))
                .as_array()
                .unwrap()
                .len(),
            10
        );
        assert!(
            !ok(&mut h, "list_palettes", json!({}))
                .as_array()
                .unwrap()
                .is_empty()
        );
        for s in super::super::tools::specs() {
            assert_eq!(s.schema["type"], "object", "{}", s.name);
        }
    }

    #[test]
    fn batch_apply_writes_files() {
        let dir = std::env::temp_dir().join(format!("gc-ai-batch-{}", std::process::id()));
        let input = dir.join("in");
        std::fs::create_dir_all(&input).unwrap();
        Image::from_pixel(20, 10, image::Rgba([200, 100, 50, 255]))
            .save(input.join("a.png"))
            .unwrap();
        let mut h = host();
        ok(&mut h, "add_effect", json!({ "effect": "floyd-steinberg" }));
        let out = dir.join("out");
        let v = ok(
            &mut h,
            "batch_apply",
            json!({ "inputs": [input.display().to_string()], "output_dir": out.display().to_string() }),
        );
        assert_eq!(v["saved"].as_array().unwrap().len(), 1, "{v}");
        assert!(out.join("a-glitch.png").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
