//! The `resources` folder next to the program: the user's own presets, effects and SVG shapes,
//! written by hand or imported in the app. Created at startup of the real app only (tests
//! never touch it). If the program's folder cannot be written to (an installed program), the
//! folder is in the settings folder instead.
use gc_core::preset::Preset;
use gc_core::{EffectInstance, Layer, LayerKind, ParamValue};
use std::path::{Path, PathBuf};

pub const PRESETS: &str = "presets";
pub const EFFECTS: &str = "effects";
pub const SHAPES: &str = "shapes";
/// Files larger than this are not read (a preset or an effect is a few kilobytes).
const MAX_BYTES: u64 = 8 << 20;

const README: &str = "\
Glitch Craft - your own resources
=================================

Everything here shows up in the app at start-up and after an import
(Library > Import...). Delete a file to remove it.

presets/   Layer stacks: *.gcpreset files. Make one with Library > Presets >
           Save..., or put a file here. Shown in Library > Presets > Mine.

effects/   One effect with your settings: *.gceffect files (JSON). Shown in
           Library > Effects > Mine. Example:

           {
             \"name\": \"Soft 1-bit\",
             \"description\": \"Gentle dithering in two inks\",
             \"effect\": \"atkinson\",
             \"palette\": [\"#1b1b1b\", \"#f2ead8\"],
             \"pixelSize\": 2,
             \"params\": { \"errorReduction\": 0.8, \"serpentine\": true }
           }

           To find an effect's id and the ids of its settings, add the effect,
           then Library > Presets > Save...: the saved file lists them
           (\"algo_id\" and \"params\"). \"palette\" is a built-in palette's
           name (\"1-Bit\") or a list of colours. Settings left out keep their
           defaults.
           A .gcpreset saved with one layer works here too.

           A formula is an effect of your own: a few lines run for every
           pixel. Formula example:

           {
             \"name\": \"Scan split\",
             \"description\": \"Colour edges that wave with the rows\",
             \"code\": [
               \"let s = p1 * 12 * sin(v * 40 + t * 6.283)\",
               \"r = pickr(s, 0)\",
               \"b = pickb(-s, 0)\"
             ],
             \"sliders\": [\"Split\"],
             \"params\": { \"p1\": 0.4 }
           }

           In the code: r g b a - the pixel (0 to 1); set them to change it.
           x y - its place in pixels, u v - the same from 0 to 1, w h - the
           picture's size, t - the animation (0 to 1), luma - brightness,
           p1 to p4 - the sliders (named by \"sliders\"), seed, pi.
           \"let name = ...\" makes a name of your own; one statement per
           line (or \";\" between them); // starts a comment.
           Operators: + - * / % ^  < > <= >= == !=  && || !  c ? a : b.
           Functions: sin cos tan atan(y, x) abs sign floor ceil round
           fract sqrt pow exp log mod min max clamp mix step smoothstep
           if(c, a, b) noise(x, y, z) rand(x, y); pick(dx, dy) is the
           brightness of the pixel dx right and dy down, pickr pickg pickb
           picka(dx, dy) its channels. There are no loops. A file whose code
           has a mistake is not loaded; the Formula effect in the app shows
           the mistake and its line as you type.

shapes/    Your own shapes for cell effects: *.svg files. They appear in every
           shape picker (LED, Floating Shapes, Tone Shapes), in Custom Shape >
           Image, and as the \"My SVG shapes\" character set of ASCII.
           An SVG is read as a shape: filled and stroked paths, rectangles,
           circles, ellipses, lines and polygons; colours, text, images and
           gradients are ignored. Draw dark on transparent, roughly square.

-----------------------------------------------------------------------------

Glitch Craft - власні ресурси

presets/  - стеки шарів (*.gcpreset): Бібліотека > Пресети > Мої.
effects/  - один ефект зі своїми налаштуваннями (*.gceffect, JSON, приклад
            вище): Бібліотека > Ефекти > Мої.
          Формула (\"code\", приклад і довідка вище) - власний ефект у кілька
          рядків для кожного пікселя; у застосунку це ефект Formula.
shapes/   - власні форми (*.svg) для ефектів із клітинок: у всіх виборах
            форми, у «Своя форма» > Зображення і як набір символів ASCII.
Імпорт: Бібліотека > Імпорт... Щоб прибрати - видаліть файл.
";

/// Where the resources folder should be: next to the program (on macOS next to the .app).
pub fn beside_program() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let mut dir = exe.parent()?.to_path_buf();
    // …/Glitch Craft.app/Contents/MacOS/glitch-craft → the folder holding the .app.
    if let Some(app) = exe
        .ancestors()
        .find(|a| a.extension().is_some_and(|x| x == "app"))
    {
        dir = app.parent()?.to_path_buf();
    }
    Some(dir.join("resources"))
}

/// Create the folder (and the parts missing in it): next to the program if it can be
/// written there, otherwise `fallback`. Returns the folder made.
pub fn create(beside: Option<PathBuf>, fallback: Option<PathBuf>) -> Option<PathBuf> {
    [beside, fallback]
        .into_iter()
        .flatten()
        .find(|d| make(d).is_ok())
}

fn make(dir: &Path) -> std::io::Result<()> {
    for sub in [PRESETS, EFFECTS, SHAPES] {
        std::fs::create_dir_all(dir.join(sub))?;
    }
    let readme = dir.join("README.txt");
    if !readme.exists() {
        std::fs::write(
            readme,
            README.replace('\n', if cfg!(windows) { "\r\n" } else { "\n" }),
        )?;
    }
    Ok(())
}

/// Show the folder in the system's file manager.
pub fn show_folder(dir: &Path) {
    let program = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let _ = std::process::Command::new(program).arg(dir).spawn();
}

/// A preset or an effect from the folder.
#[derive(Clone, Debug)]
pub struct Own {
    pub name: String,
    pub description: String,
    pub layers: Vec<Layer>,
    pub file: PathBuf,
}

/// What the folder holds (read at start-up and after an import).
#[derive(Clone, Debug, Default)]
pub struct Resources {
    pub dir: Option<PathBuf>,
    pub presets: Vec<Own>,
    pub effects: Vec<Own>,
    /// Files that could not be read: (file, why).
    pub problems: Vec<(PathBuf, String)>,
}

impl Resources {
    /// Read the folder; also points the shape library at its `shapes`.
    pub fn load(dir: Option<PathBuf>) -> Self {
        gc_algos::motion::shapes::set_user_dir(dir.as_ref().map(|d| d.join(SHAPES)));
        let mut r = Resources {
            dir: dir.clone(),
            ..Default::default()
        };
        let Some(dir) = dir else { return r };
        for (sub, effects) in [(PRESETS, false), (EFFECTS, true)] {
            for file in files(&dir.join(sub)) {
                let ext = ext(&file);
                if !["gcpreset", "gceffect", "json"].contains(&ext.as_str()) {
                    continue;
                }
                match read(&file) {
                    Ok(o) if effects => r.effects.push(o),
                    Ok(o) => r.presets.push(o),
                    Err(e) => r.problems.push((file, e)),
                }
            }
        }
        r
    }

    /// The folder for files of `kind` ("presets", "effects", "shapes").
    pub fn sub(&self, kind: &str) -> Option<PathBuf> {
        self.dir.as_ref().map(|d| d.join(kind))
    }
}

fn ext(p: &Path) -> String {
    p.extension()
        .map(|x| x.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// The folder's files, by name.
fn files(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect();
    v.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
    v
}

fn read_text(file: &Path) -> Result<String, String> {
    let len = std::fs::metadata(file).map_err(|e| e.to_string())?.len();
    if len > MAX_BYTES {
        return Err("the file is too large".into());
    }
    std::fs::read_to_string(file).map_err(|e| e.to_string())
}

/// A preset (`{kind, layers}`) or an effect (`{effect, params…}`) by its content.
pub fn read(file: &Path) -> Result<Own, String> {
    let text = read_text(file)?;
    let stem = file
        .file_stem()
        .map_or_else(String::new, |s| s.to_string_lossy().to_string());
    let json: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let text_of = |k: &str| json.get(k).and_then(|v| v.as_str()).map(str::to_string);
    let mut layers = if json.get("effect").is_some() || json.get("code").is_some() {
        vec![effect_layer(
            &json,
            text_of("name").as_deref().unwrap_or(&stem),
        )?]
    } else {
        Preset::from_json(&text)
            .map_err(|e| e.to_string())?
            .0
            .layers
    };
    gc_algos::sanitize_layers(&mut layers);
    if layers.is_empty() {
        return Err("no layers".into());
    }
    Ok(Own {
        name: text_of("name")
            .filter(|n| !n.trim().is_empty())
            .unwrap_or(stem),
        description: text_of("description").unwrap_or_default(),
        layers,
        file: file.to_path_buf(),
    })
}

/// Text given as a string or as a list of lines.
fn lines(v: &serde_json::Value, sep: &str) -> Option<String> {
    match v {
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Array(a) => Some(
            a.iter()
                .map(|l| l.as_str().unwrap_or_default())
                .collect::<Vec<_>>()
                .join(sep),
        ),
        _ => None,
    }
}

/// An effect layer from the friendly format (see the README). A file with `"code"` and no
/// `"effect"` is a formula.
pub fn effect_layer(json: &serde_json::Value, name: &str) -> Result<Layer, String> {
    let id = match json.get("effect") {
        None if json.get("code").is_some() => gc_algos::formula::ID,
        v => v
            .and_then(|v| v.as_str())
            .ok_or("\"effect\" must be an effect id")?,
    };
    let algo = gc_algos::get(id).ok_or_else(|| format!("unknown effect \"{id}\""))?;
    let mut e = EffectInstance::new(id);
    e.params = crate::state::default_params(id);
    if let Some(p) = json.get("params").and_then(|v| v.as_object()) {
        for (k, v) in p {
            let v = match v {
                serde_json::Value::Number(n) => n.as_f64().map(ParamValue::Num),
                serde_json::Value::Bool(b) => Some(ParamValue::Bool(*b)),
                serde_json::Value::String(s) => Some(ParamValue::Text(s.clone())),
                _ => None,
            };
            if let Some(v) = v
                && algo.meta().controls.iter().any(|c| c.id == k)
            {
                e.params.0.insert(k.clone(), v);
            }
        }
    }
    match json.get("palette") {
        Some(serde_json::Value::String(n)) => {
            e.palette = gc_palette::find_builtin(n)
                .ok_or_else(|| format!("unknown palette \"{n}\""))?
                .clone();
        }
        Some(serde_json::Value::Array(colors)) => {
            let colors: Vec<_> = colors
                .iter()
                .filter_map(|c| c.as_str().and_then(gc_palette::Rgb::from_hex))
                .collect();
            if colors.len() < 2 {
                return Err("a palette needs two colours or more".into());
            }
            e.palette = gc_palette::Palette::new(name, "Custom", colors);
        }
        _ => {}
    }
    if let Some(k) = json.get("pixelSize").and_then(|v| v.as_u64()) {
        e.dpi_scale = k.clamp(1, 16) as u32;
    }
    if id == gc_algos::formula::ID {
        if let Some(code) = json.get("code").and_then(|v| lines(v, "\n")) {
            e.params.set("code", code.as_str());
        }
        if let Some(names) = json.get("sliders").and_then(|v| lines(v, ", ")) {
            e.params.set("sliders", names.as_str());
        }
        if let Some(err) = gc_algos::formula::check(e.params.text("code")) {
            return Err(format!("the code, {err}"));
        }
    }
    Ok(Layer::new(0, name, LayerKind::Effect(Box::new(e))))
}

/// Copy `from` into the folder where its kind belongs (an SVG — shapes, a .gceffect —
/// effects, a .gcpreset — presets) after checking that it can be read; never over a file
/// already there. Returns the new file.
pub fn import(dir: &Path, from: &Path) -> Result<PathBuf, String> {
    let ext = ext(from);
    let sub = match ext.as_str() {
        "svg" => SHAPES,
        "gceffect" => EFFECTS,
        "gcpreset" | "json" => PRESETS,
        _ => return Err(format!("not a resource: .{ext}")),
    };
    if ext == "svg" {
        gc_algos::motion::shapes::svg_field(&read_text(from)?)?;
    } else {
        read(from)?;
    }
    let stem: String = from
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default()
        .chars()
        .map(|c| if "/\\:\0".contains(c) { '-' } else { c })
        .collect();
    // At most 60 bytes (own shapes allow 64), cut between characters.
    let cut = (0..=stem.len().min(60))
        .rev()
        .find(|i| stem.is_char_boundary(*i))
        .unwrap_or(0);
    let stem = &stem[..cut];
    let stem = stem.trim_start_matches('.');
    let stem = if stem.is_empty() { "imported" } else { stem };
    let folder = dir.join(sub);
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let to = (1..)
        .map(|n| {
            let name = if n == 1 {
                format!("{stem}.{ext}")
            } else {
                format!("{stem}-{n}.{ext}")
            };
            folder.join(name)
        })
        .find(|p| !p.exists())
        .expect("a free name");
    std::fs::copy(from, &to).map_err(|e| e.to_string())?;
    if ext == "svg" {
        gc_algos::motion::shapes::reload_user_shapes();
    }
    Ok(to)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("gc-res-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn the_folder_is_made_with_its_parts_and_a_readme() {
        let d = temp("make");
        let bad = d.join("file");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(&bad, "x").unwrap();
        // Next to the program is impossible here (a file in the way): the fallback is used.
        let made = create(Some(bad.join("resources")), Some(d.join("res"))).unwrap();
        assert_eq!(made, d.join("res"));
        for sub in [PRESETS, EFFECTS, SHAPES] {
            assert!(made.join(sub).is_dir());
        }
        let readme = std::fs::read_to_string(made.join("README.txt")).unwrap();
        assert!(readme.contains("gceffect") && readme.contains("Мої"));
        // The user's README edits stay.
        std::fs::write(made.join("README.txt"), "mine").unwrap();
        create(Some(made.clone()), None).unwrap();
        assert_eq!(
            std::fs::read_to_string(made.join("README.txt")).unwrap(),
            "mine"
        );
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn the_readme_example_is_a_working_effect() {
        let start = README.find("Example:").unwrap();
        let from = start + README[start..].find('{').unwrap();
        let to = from + README[from..].find("\n           }").unwrap() + 13;
        let json: serde_json::Value = serde_json::from_str(&README[from..to]).unwrap();
        let l = effect_layer(&json, "x").unwrap();
        let LayerKind::Effect(e) = &l.kind else {
            panic!("an effect")
        };
        assert_eq!(e.algo_id, "atkinson");
        assert!(e.params.flag("serpentine"));
        assert_eq!(e.params.num("errorReduction"), 0.8);
        assert!(gc_palette::find_builtin("1-Bit").is_some());
        // The ids the README points to are in a saved preset.
        let saved = Preset::from_layers(gc_core::preset::PresetKind::Stack, &[l]).to_json();
        assert!(saved.contains("\"algo_id\"") && saved.contains("\"params\""));
    }

    #[test]
    fn the_formula_example_in_the_readme_works() {
        let start = README.find("Formula example:").unwrap();
        let from = start + README[start..].find('{').unwrap();
        let to = from + README[from..].find("\n           }").unwrap() + 13;
        let json: serde_json::Value = serde_json::from_str(&README[from..to]).unwrap();
        let l = effect_layer(&json, "x").unwrap();
        let LayerKind::Effect(e) = &l.kind else {
            panic!("an effect")
        };
        assert_eq!(e.algo_id, gc_algos::formula::ID);
        assert!(e.params.text("code").starts_with("let s = p1"));
        assert_eq!(e.params.text("code").lines().count(), 3);
        assert_eq!(e.params.num("p1"), 0.4);
        assert_eq!(gc_algos::formula::slider_names(&e.params)[0], "Split");
        // Every function the README names exists.
        for f in gc_algos::formula::lang::FUNCTIONS {
            assert!(README.contains(f), "{f}");
        }
        // Code with a mistake is not loaded, and the message says where.
        let bad = serde_json::json!({"code": "r = 1\ng = sin(", "name": "b"});
        let err = effect_layer(&bad, "b").unwrap_err();
        assert!(err.contains("line 2"), "{err}");
    }

    #[test]
    fn a_long_name_in_cyrillic_still_makes_a_shape() {
        let d = temp("cyr");
        make(&d).unwrap();
        let src = temp("cyr-src");
        std::fs::create_dir_all(&src).unwrap();
        let svg = src.join("зірка_для_обкладинки_нового_альбому_гурту.svg");
        std::fs::write(
            &svg,
            r#"<svg viewBox="0 0 2 2"><circle cx="1" cy="1" r="1"/></svg>"#,
        )
        .unwrap();
        let to = import(&d, &svg).unwrap();
        let stem = to.file_stem().unwrap().to_str().unwrap();
        assert!(stem.len() <= 60 && stem.starts_with("зірка"), "{stem}");
        // The shape list takes the name (not reading the folder here: other tests use it).
        assert!(gc_algos::motion::shapes::valid_stem(stem));
        std::fs::remove_dir_all(d).ok();
        std::fs::remove_dir_all(src).ok();
    }

    #[test]
    fn own_effects_presets_and_imports() {
        let d = temp("load");
        make(&d).unwrap();
        std::fs::write(
            d.join(EFFECTS).join("soft.gceffect"),
            r##"{"name": "Soft news", "description": "Big dots", "effect": "halftone",
                "palette": ["#111111", "#eeeeee"], "pixelSize": 3,
                "params": {"cellSize": 11, "nope": 1}}"##,
        )
        .unwrap();
        std::fs::write(
            d.join(EFFECTS).join("bad.gceffect"),
            r#"{"effect": "nope"}"#,
        )
        .unwrap();
        let stack = Preset::from_layers(
            gc_core::preset::PresetKind::Stack,
            &[effect_layer(
                &serde_json::json!({"effect": "atkinson", "palette": "1-Bit"}),
                "A",
            )
            .unwrap()],
        );
        std::fs::write(d.join(PRESETS).join("mine.gcpreset"), stack.to_json()).unwrap();
        let r = Resources::load(Some(d.clone()));
        assert_eq!(r.effects.len(), 1);
        assert_eq!(r.presets.len(), 1);
        assert_eq!(r.problems.len(), 1, "{:?}", r.problems);
        let fx = &r.effects[0];
        assert_eq!(
            (fx.name.as_str(), fx.description.as_str()),
            ("Soft news", "Big dots")
        );
        let LayerKind::Effect(e) = &fx.layers[0].kind else {
            panic!("an effect layer")
        };
        assert_eq!(e.algo_id, "halftone");
        assert_eq!(e.params.num("cellSize"), 11.0);
        assert!(!e.params.0.contains_key("nope"));
        assert_eq!((e.palette.colors.len(), e.dpi_scale), (2, 3));
        assert_eq!(r.presets[0].name, "mine");

        // Import: checked, put where it belongs, never over a file.
        let src = temp("src");
        std::fs::create_dir_all(&src).unwrap();
        let svg = src.join("dot.svg");
        std::fs::write(
            &svg,
            r#"<svg viewBox="0 0 2 2"><circle cx="1" cy="1" r="1"/></svg>"#,
        )
        .unwrap();
        assert_eq!(import(&d, &svg).unwrap(), d.join(SHAPES).join("dot.svg"));
        assert_eq!(import(&d, &svg).unwrap(), d.join(SHAPES).join("dot-2.svg"));
        assert_eq!(
            gc_algos::motion::shapes::user_shapes(),
            ["svg:dot", "svg:dot-2"]
        );
        let junk = src.join("junk.svg");
        std::fs::write(&junk, "<html/>").unwrap();
        assert!(import(&d, &junk).is_err());
        assert!(import(&d, &src.join("x.exe")).is_err());
        let fx_file = d.join(EFFECTS).join("soft.gceffect");
        assert!(import(&d, &fx_file).unwrap().ends_with("soft-2.gceffect"));
        gc_algos::motion::shapes::set_user_dir(None);
        std::fs::remove_dir_all(d).ok();
        std::fs::remove_dir_all(src).ok();
    }
}
