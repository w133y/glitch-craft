//! Live bridge: the app listens on `127.0.0.1` on a random port, the MCP server sends
//! tools as JSON lines with a token; the app runs them in its own frame.
//!
//! The `ai-bridge.json` file in the settings folder: `{port, token, pid}`.
use super::engine::Reply;
use base64::Engine as _;
use serde_json::{Value, json};
use std::hash::{BuildHasher, Hasher};
use std::io::{self, BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

pub const FILE: &str = "ai-bridge.json";

/// A request waiting to be run in the app frame.
pub struct Job {
    pub tool: String,
    pub args: Value,
    reply: Sender<Result<Reply, String>>,
}

impl Job {
    pub fn finish(self, r: Result<Reply, String>) {
        let _ = self.reply.send(r);
    }
}

pub struct Bridge {
    pub port: u16,
    token: String,
    file: Option<PathBuf>,
    jobs: Receiver<Job>,
    clients: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
}

/// 256 bits from SipHash keys, which std takes from the OS generator.
fn random_token() -> String {
    (0..4)
        .map(|i| {
            let mut h = std::collections::hash_map::RandomState::new().build_hasher();
            h.write_u64(i);
            format!("{:016x}", h.finish())
        })
        .collect()
}

fn write_line(s: &mut TcpStream, v: &Value) -> io::Result<()> {
    let mut line = serde_json::to_vec(v)?;
    line.push(b'\n');
    s.write_all(&line)
}

fn encode(r: Result<Reply, String>) -> Value {
    match r {
        Ok(rep) => {
            let mut v = json!({ "ok": true, "text": rep.text });
            if let Some(png) = rep.png {
                v["png"] = base64::engine::general_purpose::STANDARD.encode(png).into();
            }
            v
        }
        Err(e) => json!({ "ok": false, "error": e }),
    }
}

fn decode(v: &Value) -> Result<Reply, String> {
    if v["ok"].as_bool() != Some(true) {
        return Err(v["error"].as_str().unwrap_or("bridge error").to_string());
    }
    let png = v["png"]
        .as_str()
        .and_then(|s| base64::engine::general_purpose::STANDARD.decode(s).ok());
    Ok(Reply {
        text: v["text"].as_str().unwrap_or_default().to_string(),
        png,
    })
}

fn serve(
    stream: TcpStream,
    token: &str,
    jobs: &Sender<Job>,
    repaint: Option<&egui::Context>,
) -> io::Result<()> {
    let mut out = stream.try_clone()?;
    for line in BufReader::new(stream).lines() {
        let line = line?;
        let Ok(req) = serde_json::from_str::<Value>(&line) else {
            write_line(&mut out, &encode(Err("Bad request".into())))?;
            continue;
        };
        if req["token"].as_str() != Some(token) {
            write_line(&mut out, &encode(Err("Wrong token".into())))?;
            return Ok(());
        }
        let (tx, rx) = channel();
        let job = Job {
            tool: req["tool"].as_str().unwrap_or_default().to_string(),
            args: req["args"].clone(),
            reply: tx,
        };
        if jobs.send(job).is_err() {
            return Ok(());
        }
        if let Some(c) = repaint {
            c.request_repaint();
        }
        let r = rx
            .recv()
            .unwrap_or_else(|_| Err("Glitch Craft closed the connection.".into()));
        write_line(&mut out, &encode(r))?;
    }
    Ok(())
}

impl Bridge {
    /// Start listening; the bridge file is written to `dir` (if any).
    pub fn start(dir: Option<&Path>, repaint: Option<egui::Context>) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = listener.local_addr()?.port();
        let token = random_token();
        let file = match dir {
            Some(d) => {
                std::fs::create_dir_all(d)?;
                let f = d.join(FILE);
                let body = json!({ "port": port, "token": token, "pid": std::process::id() });
                std::fs::write(&f, body.to_string())?;
                Some(f)
            }
            None => None,
        };
        let (tx, jobs) = channel();
        let clients = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let (tk, cl, st) = (token.clone(), clients.clone(), stop.clone());
        std::thread::Builder::new()
            .name("ai-bridge".into())
            .spawn(move || {
                for stream in listener.incoming() {
                    if st.load(Ordering::Relaxed) {
                        break;
                    }
                    let Ok(stream) = stream else { continue };
                    let (tk, tx, cl, rp) = (tk.clone(), tx.clone(), cl.clone(), repaint.clone());
                    std::thread::spawn(move || {
                        cl.fetch_add(1, Ordering::Relaxed);
                        if let Some(c) = &rp {
                            c.request_repaint();
                        }
                        let _ = serve(stream, &tk, &tx, rp.as_ref());
                        cl.fetch_sub(1, Ordering::Relaxed);
                        if let Some(c) = &rp {
                            c.request_repaint();
                        }
                    });
                }
            })?;
        Ok(Self {
            port,
            token,
            file,
            jobs,
            clients,
            stop,
        })
    }

    /// How many MCP servers are connected now.
    pub fn clients(&self) -> usize {
        self.clients.load(Ordering::Relaxed)
    }

    /// The next request (non-blocking).
    pub fn try_job(&self) -> Option<Job> {
        self.jobs.try_recv().ok()
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // Wake `accept` so the thread finishes.
        let _ = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port));
        // Another running instance may already have rewritten the file — remove only our own.
        if let Some(f) = &self.file
            && std::fs::read_to_string(f).is_ok_and(|s| s.contains(&self.token))
        {
            let _ = std::fs::remove_file(f);
        }
    }
}

/// The bridge client (in the MCP server): a connection to the running app.
pub struct Client {
    token: String,
    stream: TcpStream,
    reader: BufReader<TcpStream>,
}

impl Client {
    /// Read the bridge file in `dir` and connect.
    pub fn connect(dir: &Path) -> io::Result<Self> {
        let body = std::fs::read_to_string(dir.join(FILE))?;
        let v: Value = serde_json::from_str(&body)?;
        let (Some(port), Some(token)) = (v["port"].as_u64(), v["token"].as_str()) else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "bad bridge file",
            ));
        };
        let stream = TcpStream::connect_timeout(
            &(Ipv4Addr::LOCALHOST, port as u16).into(),
            Duration::from_millis(500),
        )?;
        let reader = BufReader::new(stream.try_clone()?);
        Ok(Self {
            token: token.into(),
            stream,
            reader,
        })
    }

    /// Run a tool in the app. The outer error is the connection, the inner one — the tool's.
    pub fn call(&mut self, tool: &str, args: &Value) -> io::Result<Result<Reply, String>> {
        let req = json!({ "token": self.token, "tool": tool, "args": args });
        write_line(&mut self.stream, &req)?;
        let mut line = String::new();
        if self.reader.read_line(&mut line)? == 0 {
            return Err(io::ErrorKind::ConnectionAborted.into());
        }
        let v: Value = serde_json::from_str(&line)?;
        Ok(decode(&v))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("gc-bridge-{name}-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        d
    }

    /// A "fake app": the frame handles requests while the client waits.
    #[test]
    fn fake_app_serves_jobs_and_checks_token() {
        let dir = temp_dir("serve");
        let bridge = Bridge::start(Some(&dir), None).unwrap();
        assert!(dir.join(FILE).is_file());
        let client = std::thread::spawn({
            let dir = dir.clone();
            move || {
                let mut c = Client::connect(&dir).unwrap();
                let ok = c.call("ping", &json!({ "n": 2 })).unwrap();
                let err = c.call("fail", &json!({})).unwrap();
                (ok, err)
            }
        });
        let mut served = 0;
        while served < 2 {
            if let Some(job) = bridge.try_job() {
                let r = if job.tool == "ping" {
                    Ok(Reply {
                        text: format!("pong {}", job.args["n"]),
                        png: Some(vec![1, 2, 3]),
                    })
                } else {
                    Err("nope".into())
                };
                job.finish(r);
                served += 1;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        let (ok, err) = client.join().unwrap();
        let ok = ok.unwrap();
        assert_eq!(ok.text, "pong 2");
        assert_eq!(ok.png, Some(vec![1, 2, 3]));
        assert_eq!(err.unwrap_err(), "nope");

        // A wrong token — refused without running.
        let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, bridge.port)).unwrap();
        write_line(&mut s, &json!({ "token": "x", "tool": "ping" })).unwrap();
        let mut line = String::new();
        BufReader::new(s).read_line(&mut line).unwrap();
        assert!(line.contains("Wrong token"));
        assert!(bridge.try_job().is_none());

        drop(bridge);
        assert!(!dir.join(FILE).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tokens_differ() {
        assert_ne!(random_token(), random_token());
        assert_eq!(random_token().len(), 64);
    }
}
