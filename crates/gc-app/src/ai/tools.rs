//! The list of MCP tools: name, description (in English — for the AI) and the JSON argument schema.
use serde_json::{Value, json};

pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub schema: Value,
}

fn obj(props: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": props, "required": required })
}

fn tool(name: &'static str, description: &'static str, schema: Value) -> ToolSpec {
    ToolSpec {
        name,
        description,
        schema,
    }
}

const LAYER: &str = "Layer id (from get_document).";

/// All tools in display order.
pub fn specs() -> Vec<ToolSpec> {
    let layer = json!({ "type": "integer", "description": LAYER });
    let path = |d: &str| json!({ "type": "string", "description": d });
    vec![
        tool(
            "list_effects",
            "List effect algorithms (id, name, category). Filter by category or a search query.",
            obj(
                json!({
                    "category": { "type": "string", "description": "basic, dithering (error diffusion, ordered, line by line), patterned, halftone, glitch, special (distortion & waves), polygon, text, print, geometry, film, glass, matter, generate, growth, grime (dirt & wear) or motion" },
                    "query": { "type": "string", "description": "Case-insensitive search in id, name and description." }
                }),
                &[],
            ),
        ),
        tool(
            "describe_effect",
            "Controls of an effect: id, kind, range, step, default, dropdown options. Use the control ids as keys of `params`.",
            obj(
                json!({ "effect": { "type": "string", "description": "Effect id." } }),
                &["effect"],
            ),
        ),
        tool(
            "list_presets",
            "Built-in presets (ready-made layer stacks) with categories.",
            obj(json!({}), &[]),
        ),
        tool(
            "list_styles",
            "Built-in layer styles (shadows, glows, strokes, bevels).",
            obj(json!({}), &[]),
        ),
        tool(
            "list_palettes",
            "Palettes (built-in and the user's own) with their colors.",
            obj(json!({ "category": { "type": "string" } }), &[]),
        ),
        tool(
            "list_fonts",
            "Installed font families for text layers.",
            obj(json!({ "query": { "type": "string" } }), &[]),
        ),
        tool(
            "open_image",
            "Open an image (PNG, JPEG, WebP, BMP, TIFF, GIF; in the running app also video) as a new document and make it active.",
            obj(json!({ "path": path("Absolute path.") }), &["path"]),
        ),
        tool(
            "open_project",
            "Open a Glitch Craft project (.gcraft) as a new document.",
            obj(
                json!({ "path": path("Absolute path to a .gcraft file.") }),
                &["path"],
            ),
        ),
        tool(
            "new_document",
            "Create a blank document filled with a color.",
            obj(
                json!({
                    "width": { "type": "integer", "minimum": 1, "maximum": 8192 },
                    "height": { "type": "integer", "minimum": 1, "maximum": 8192 },
                    "color": { "type": "string", "description": "Hex color, default #ffffff." }
                }),
                &["width", "height"],
            ),
        ),
        tool(
            "get_document",
            "The active document: size, open documents, history and the layer tree (bottom to top) with every layer's settings.",
            obj(json!({}), &[]),
        ),
        tool(
            "select_document",
            "Make another open document active.",
            obj(
                json!({ "index": { "type": "integer", "minimum": 0 } }),
                &["index"],
            ),
        ),
        tool(
            "add_effect",
            "Add an effect layer above the selected layer. Unspecified params keep their defaults.",
            obj(
                json!({
                    "effect": { "type": "string", "description": "Effect id (list_effects)." },
                    "params": { "type": "object", "description": "Control id -> value (describe_effect)." },
                    "palette": { "description": "Palette name (list_palettes) or an array of hex colors." },
                    "blend": { "type": "string", "description": "Blend mode, e.g. normal, multiply, screen, overlay." },
                    "opacity": { "type": "number", "minimum": 0, "maximum": 1 },
                    "place": { "type": "object", "description": "Moves and scales what this effect draws: {\"x\": shift in canvas widths, \"y\": shift in canvas heights, \"scale\": about the centre, 1 = as is}. Animate with motion tracks on place.x, place.y, place.scale." },
                    "motion": { "type": "object", "description": "Animation of this effect: {\"boil\": N (new random seed every N frames, 0 = off), \"lfos\": [{\"target\": control id or field such as opacity, post.glow.intensity, \"from\": n, \"to\": n, \"cycles\": whole loops per animation, \"wave\": sine|triangle|saw|square, \"offset\": 0..1}], \"tracks\": [{\"target\": same as lfo targets, or time (remaps the effect's own motion; value = cycles run), \"keys\": [{\"t\": 0..1 position in the loop, \"v\": value, \"ease_in\"/\"ease_out\": \"linear\" or {\"curve\": {\"influence\": 0..1, \"slope\": value change per loop at the key, 0 = ease to a stop}}, \"hold\": true to jump at the next key}]}] (keyframes; they win over lfos of the same target)}. Effects in the motion category move on their own." },
                    "name": { "type": "string" }
                }),
                &["effect"],
            ),
        ),
        tool(
            "add_preset",
            "Add a built-in preset as a layer group above the selected layer.",
            obj(
                json!({ "preset": { "type": "string", "description": "Preset id (list_presets)." } }),
                &["preset"],
            ),
        ),
        tool(
            "add_text",
            "Add a text layer. Position is the text center in document pixels (default: image center).",
            obj(
                json!({
                    "text": { "type": "string" },
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "size": { "type": "number", "description": "Font size in px (default: image height / 8)." },
                    "font": { "type": "string", "description": "Font family (list_fonts)." },
                    "bold": { "type": "boolean" },
                    "italic": { "type": "boolean" },
                    "color": { "type": "string", "description": "Hex fill color." },
                    "align": { "type": "string", "enum": ["left", "center", "right"] }
                }),
                &["text"],
            ),
        ),
        tool(
            "add_adjustment",
            "Add an adjustment layer. `settings` is merged into the defaults: brightness, contrast, saturation, hue, gamma, shadows, midtones, highlights, blur, sharpen, denoise (numbers), invert, grayscale, threshold (booleans), curves; get_document shows all fields.",
            obj(
                json!({ "settings": { "type": "object" }, "name": { "type": "string" } }),
                &[],
            ),
        ),
        tool(
            "add_lens",
            "Add a lens: an adjustment with a spatial falloff.",
            obj(
                json!({ "lens": { "type": "string", "enum": ["vignette", "spot", "soft-edges", "tilt-shift", "gradient"] } }),
                &["lens"],
            ),
        ),
        tool(
            "update_layer",
            "Change a layer. `params` merges effect parameters; `patch` is a JSON merge patch over the layer as get_document shows it in `raw` (e.g. {\"kind\":{\"color_depth\":4}} or {\"falloff\":{...}}); the layer type cannot change.",
            obj(
                json!({
                    "layer": layer,
                    "name": { "type": "string" },
                    "visible": { "type": "boolean" },
                    "opacity": { "type": "number", "minimum": 0, "maximum": 1 },
                    "blend": { "type": "string" },
                    "clip": { "type": "boolean", "description": "Clipping mask: limit to the alpha of the layer below." },
                    "isolated": { "type": "boolean", "description": "Groups only. Isolated: effects inside touch only the group's pictures, text and particles, and the group is composited as one picture. Pass-through (false): effects inside act on everything below." },
                    "params": { "type": "object" },
                    "palette": { "description": "Palette name or an array of hex colors." },
                    "place": { "type": "object", "description": "Moves and scales what this effect draws: {\"x\": shift in canvas widths, \"y\": shift in canvas heights, \"scale\": about the centre, 1 = as is}. Animate with motion tracks on place.x, place.y, place.scale." },
                    "motion": { "type": "object", "description": "Animation of this effect: {\"boil\": N (new random seed every N frames, 0 = off), \"lfos\": [{\"target\": control id or field such as opacity, post.glow.intensity, \"from\": n, \"to\": n, \"cycles\": whole loops per animation, \"wave\": sine|triangle|saw|square, \"offset\": 0..1}], \"tracks\": [{\"target\": same as lfo targets, or time (remaps the effect's own motion; value = cycles run), \"keys\": [{\"t\": 0..1 position in the loop, \"v\": value, \"ease_in\"/\"ease_out\": \"linear\" or {\"curve\": {\"influence\": 0..1, \"slope\": value change per loop at the key, 0 = ease to a stop}}, \"hold\": true to jump at the next key}]}] (keyframes; they win over lfos of the same target)}. Effects in the motion category move on their own." },
                    "patch": { "type": "object" }
                }),
                &["layer"],
            ),
        ),
        tool(
            "set_layer_style",
            "Set a layer style: a built-in `preset`, a `style` merge patch (parts: shadow, inner_shadow, outer_glow, inner_glow, stroke, color_overlay, gradient_overlay, bevel, glitch; each has `enabled`), or `clear`.",
            obj(
                json!({
                    "layer": layer,
                    "preset": { "type": "string", "description": "Style id (list_styles)." },
                    "style": { "type": "object" },
                    "clear": { "type": "boolean" }
                }),
                &["layer"],
            ),
        ),
        tool(
            "remove_layer",
            "Delete a layer.",
            obj(json!({ "layer": layer }), &["layer"]),
        ),
        tool(
            "move_layer",
            "Move a layer to position `index` among the children of `parent` (omit for the top level; 0 = bottom).",
            obj(
                json!({
                    "layer": layer,
                    "index": { "type": "integer", "minimum": 0 },
                    "parent": { "type": "integer", "description": "Group layer id." }
                }),
                &["layer", "index"],
            ),
        ),
        tool(
            "randomize",
            "Randomize an effect or group layer; without `layer`, add a random style group.",
            obj(
                json!({ "layer": layer, "seed": { "type": "integer", "minimum": 0 } }),
                &[],
            ),
        ),
        tool(
            "undo",
            "Undo the last steps of the active document.",
            obj(json!({ "steps": { "type": "integer", "minimum": 1 } }), &[]),
        ),
        tool("redo", "Redo an undone step.", obj(json!({}), &[])),
        tool(
            "render_preview",
            "Render the active document and return it as a PNG image (longest side at most max_size, up to 1024). For an animated document, `frame` picks the animation frame (default 0).",
            obj(
                json!({
                    "max_size": { "type": "integer", "minimum": 64, "maximum": 1024 },
                    "frame": { "type": "integer", "minimum": 0 }
                }),
                &[],
            ),
        ),
        tool(
            "export_image",
            "Render at full resolution and save. Format from the extension: .png, .jpg, .webp.",
            obj(
                json!({
                    "path": path("Absolute output path."),
                    "scale": { "type": "number", "minimum": 0.25, "maximum": 4 },
                    "upscale": {
                        "type": "string",
                        "enum": ["detailed", "smooth", "pixel"],
                        "description": "How to enlarge when scale > 1: detailed — render again at the export size (sharp, the same look; default), smooth — enlarge the finished picture smoothly, pixel — crisp square pixels."
                    },
                    "quality": { "type": "integer", "minimum": 1, "maximum": 100 }
                }),
                &["path"],
            ),
        ),
        tool(
            "export_ascii",
            "Save the characters of an ASCII effect layer: .txt (plain) or .html (colored).",
            obj(
                json!({ "path": path("Absolute output path."), "layer": layer }),
                &["path"],
            ),
        ),
        tool(
            "save_project",
            "Save the active document as a .gcraft project (without path: to its current file).",
            obj(
                json!({ "path": path("Absolute path ending in .gcraft.") }),
                &[],
            ),
        ),
        tool(
            "batch_apply",
            "Apply a preset (or the active document's layer stack, fitted to each size) to many images and save them into a folder.",
            obj(
                json!({
                    "inputs": { "type": "array", "items": { "type": "string" }, "description": "Image paths or folders." },
                    "output_dir": path("Absolute output folder (created if missing)."),
                    "preset": { "type": "string" },
                    "format": { "type": "string", "enum": ["png", "jpg", "webp"] }
                }),
                &["inputs", "output_dir"],
            ),
        ),
        tool(
            "export_video",
            "Process a video in the background with a preset or the active document's layer stack. Needs FFmpeg. Returns a job id for video_status.",
            obj(
                json!({
                    "input": path("Absolute path of the source video."),
                    "output": path("Absolute output path: .mp4, .webm or .gif."),
                    "preset": { "type": "string" },
                    "quality": { "type": "integer", "minimum": 1, "maximum": 100 }
                }),
                &["input", "output"],
            ),
        ),
        tool(
            "set_animation",
            "Set the photo animation length and frame rate of the active document. The animation loops seamlessly; it plays when an effect moves (motion category, boil, lfos or keyframe tracks).",
            obj(
                json!({
                    "duration": { "type": "number", "minimum": 0.5, "maximum": 60, "description": "Seconds per loop." },
                    "fps": { "type": "integer", "minimum": 1, "maximum": 60 }
                }),
                &[],
            ),
        ),
        tool(
            "export_animation",
            "Export the animated active document in the background as .mp4, .webm or .gif. Needs FFmpeg. Returns a job id for video_status.",
            obj(
                json!({
                    "path": path("Absolute output path: .mp4, .webm or .gif."),
                    "scale": { "type": "number", "minimum": 0.1, "maximum": 1 },
                    "repeat": { "type": "integer", "minimum": 1, "maximum": 20, "description": "How many times the loop repeats." },
                    "quality": { "type": "integer", "minimum": 1, "maximum": 100 }
                }),
                &["path"],
            ),
        ),
        tool(
            "video_status",
            "Progress of background video and animation exports.",
            obj(json!({ "job": { "type": "integer" } }), &[]),
        ),
    ]
}

/// Tools that do not change documents (they need no history step).
pub fn is_read_only(name: &str) -> bool {
    matches!(
        name,
        "list_effects"
            | "describe_effect"
            | "list_presets"
            | "list_styles"
            | "list_palettes"
            | "list_fonts"
            | "get_document"
            | "render_preview"
            | "video_status"
    )
}
