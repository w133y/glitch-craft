//! Store-page pictures made the way an AI client would make them: through the MCP tools, in
//! headless mode (never the running app), on the app's own generated sample pictures.
//!   cargo run --release -p gc-mcp --example itch_shots -- docs/itch/media
use gc_app::samples::Sample;
use serde_json::json;
use std::path::PathBuf;

/// (file, sample picture, what goes on it: a preset or an effect).
const SHOTS: &[(&str, Sample, &str, &str)] = &[
    ("01-classic-1bit", Sample::Spheres, "preset", "classic-1bit"),
    ("02-newsprint", Sample::Sunset, "preset", "newsprint"),
    ("03-pixel-sort", Sample::Sunset, "effect", "pixel-sort"),
    ("04-two-ink-riso", Sample::Spheres, "preset", "two-ink-riso"),
    ("05-low-poly", Sample::Ribbons, "preset", "low-poly"),
    ("06-ascii-print", Sample::Spheres, "preset", "ascii-print"),
    ("07-vhs", Sample::Ribbons, "preset", "vhs"),
    ("08-data-glitch", Sample::Spheres, "preset", "data-glitch"),
];

fn main() -> Result<(), String> {
    let out = PathBuf::from(std::env::args().nth(1).unwrap_or("docs/itch/media".into()));
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    // The tools take absolute paths only.
    let out = std::path::absolute(&out).map_err(|e| e.to_string())?;
    let tmp = std::env::temp_dir().join("gc-itch-shots");
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    // No settings folder: the server cannot find, and so never drives, a running app.
    let mut mcp = gc_mcp::Backend::new(None);
    for &(name, sample, kind, what) in SHOTS {
        let src = tmp.join(format!("{}.png", sample.key()));
        if !src.is_file() {
            sample
                .image(1280, 800)
                .save(&src)
                .map_err(|e| e.to_string())?;
        }
        let call = |mcp: &mut gc_mcp::Backend, tool: &str, args: serde_json::Value| {
            mcp.call(tool, &args)
                .map_err(|e| format!("{name}: {tool}: {e}"))
        };
        call(&mut mcp, "open_image", json!({ "path": src }))?;
        match kind {
            "preset" => call(&mut mcp, "add_preset", json!({ "preset": what }))?,
            _ => call(&mut mcp, "add_effect", json!({ "effect": what }))?,
        };
        let path = out.join(format!("{name}.png"));
        call(&mut mcp, "export_image", json!({ "path": path }))?;
        println!("{}", path.display());
    }
    Ok(())
}
