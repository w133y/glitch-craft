//! Інтеграційні тести бінарника `glitch-craft-mcp` через stdio (сирий JSON-RPC).
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

struct Server {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next: u64,
}

impl Server {
    /// Запустити з окремою текою налаштувань (не `%APPDATA%`, без справжньої програми).
    fn start(config: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_glitch-craft-mcp"))
            .env("GLITCH_CRAFT_CONFIG", config)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let mut s = Self {
            child,
            stdin,
            stdout,
            next: 1,
        };
        let init = s.request(
            "initialize",
            json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": "test", "version": "1" }
            }),
        );
        assert_eq!(
            init["result"]["serverInfo"]["name"], "glitch-craft",
            "{init}"
        );
        s.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        s
    }

    fn send(&mut self, v: &Value) {
        let mut line = serde_json::to_vec(v).unwrap();
        line.push(b'\n');
        self.stdin.write_all(&line).unwrap();
        self.stdin.flush().unwrap();
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next;
        self.next += 1;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        loop {
            let mut line = String::new();
            assert!(
                self.stdout.read_line(&mut line).unwrap() > 0,
                "server closed"
            );
            let v: Value = serde_json::from_str(&line).unwrap();
            if v["id"] == id {
                return v;
            }
        }
    }

    /// `tools/call` → (вміст, is_error).
    fn call(&mut self, tool: &str, args: Value) -> (Vec<Value>, bool) {
        let r = self.request("tools/call", json!({ "name": tool, "arguments": args }));
        let res = &r["result"];
        let content = res["content"]
            .as_array()
            .cloned()
            .unwrap_or_else(|| panic!("{r}"));
        (content, res["isError"].as_bool().unwrap_or(false))
    }

    fn text(&mut self, tool: &str, args: Value) -> String {
        let (c, err) = self.call(tool, args);
        assert!(!err, "{tool}: {c:?}");
        c[0]["text"].as_str().unwrap().to_string()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("gc-mcp-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn headless_initialize_list_preset_preview() {
    let dir = temp("headless");
    let img = gc_core::Image::from_fn(120, 80, |x, y| {
        image::Rgba([(x * 2) as u8, (y * 3) as u8, 128, 255])
    });
    let photo = dir.join("photo.png");
    img.save(&photo).unwrap();

    let mut s = Server::start(&dir);
    let tools = s.request("tools/list", json!({}));
    let names: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    for n in [
        "open_image",
        "add_preset",
        "render_preview",
        "export_video",
        "set_layer_style",
    ] {
        assert!(names.contains(&n), "{n} missing: {names:?}");
    }

    let doc = s.text("open_image", json!({ "path": photo.display().to_string() }));
    assert!(doc.contains("\"headless\""), "{doc}");
    s.text("add_preset", json!({ "preset": "classic-1bit" }));
    let (content, err) = s.call("render_preview", json!({ "max_size": 100 }));
    assert!(!err);
    let image = content
        .iter()
        .find(|c| c["type"] == "image")
        .expect("image");
    assert_eq!(image["mimeType"], "image/png");
    use base64::Engine as _;
    let png = base64::engine::general_purpose::STANDARD
        .decode(image["data"].as_str().unwrap())
        .unwrap();
    let decoded = image::load_from_memory(&png).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (100, 66));

    // Помилки інструментів — зрозумілий текст із допустимими значеннями.
    let (c, err) = s.call("add_preset", json!({ "preset": "nope" }));
    assert!(err);
    assert!(c[0]["text"].as_str().unwrap().contains("classic-1bit"));

    let out = dir.join("out.png");
    s.text("export_image", json!({ "path": out.display().to_string() }));
    assert_eq!(image::open(&out).unwrap().width(), 120);
    drop(s);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Живий режим: «програма» — міст у цьому тесті; сервер знаходить його за файлом у теці.
#[test]
fn live_mode_reaches_the_app() {
    use gc_app::ai::Reply;
    use gc_app::ai::bridge::Bridge;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    let dir = temp("live");
    let bridge = Bridge::start(Some(&dir), None).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let app = std::thread::spawn({
        let stop = stop.clone();
        move || {
            let mut seen = Vec::new();
            while !stop.load(Ordering::Relaxed) {
                while let Some(job) = bridge.try_job() {
                    seen.push(job.tool.clone());
                    let text = format!("fake app did {} {}", job.tool, job.args);
                    job.finish(Ok(Reply { text, png: None }));
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            seen
        }
    });
    let mut s = Server::start(&dir);
    let t = s.text("add_text", json!({ "text": "hello" }));
    assert!(t.starts_with("fake app did add_text"), "{t}");
    assert!(t.contains("hello"));
    drop(s);
    stop.store(true, Ordering::Relaxed);
    assert_eq!(app.join().unwrap(), vec!["add_text".to_string()]);
    let _ = std::fs::remove_dir_all(&dir);
}
