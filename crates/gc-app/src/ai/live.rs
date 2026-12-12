//! Live mode in the app: AI state, `ai.json` settings, running bridge requests in the frame.
use super::bridge::Bridge;
use super::engine::{Host, VideoJob};
use crate::Shell;
use crate::i18n::I18n;
use crate::state::DocTab;
use gc_algos::{Accel, Rendered};
use gc_core::Document;
use gc_palette::Palette;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Default)]
pub struct AiState {
    /// "Allow AI to control the app".
    pub enabled: bool,
    pub bridge: Option<Bridge>,
    /// Settings folder (the bridge file and `ai.json`); `None` — tests without a disk.
    pub dir: Option<PathBuf>,
    pub dialog: bool,
    /// Bridge start error (shown in the dialog).
    pub error: Option<String>,
    pub videos: Vec<VideoJob>,
}

impl AiState {
    /// Read the settings from `dir` (on by default) and, if allowed, start the bridge.
    pub fn load(dir: Option<PathBuf>, repaint: Option<egui::Context>) -> Self {
        let enabled = dir
            .as_ref()
            .and_then(|d| std::fs::read_to_string(d.join("ai.json")).ok())
            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .and_then(|v| v["enabled"].as_bool())
            .unwrap_or(true);
        let mut s = Self {
            dir,
            ..Default::default()
        };
        s.set_enabled(enabled, repaint);
        s
    }

    pub fn set_enabled(&mut self, on: bool, repaint: Option<egui::Context>) {
        self.enabled = on;
        self.error = None;
        if on && self.bridge.is_none() {
            match Bridge::start(self.dir.as_deref(), repaint) {
                Ok(b) => self.bridge = Some(b),
                Err(e) => self.error = Some(e.to_string()),
            }
        } else if !on {
            self.bridge = None;
        }
        if let Some(d) = &self.dir {
            let _ = std::fs::create_dir_all(d);
            let _ = std::fs::write(
                d.join("ai.json"),
                serde_json::json!({ "enabled": on }).to_string(),
            );
        }
    }

    pub fn clients(&self) -> usize {
        self.bridge.as_ref().map_or(0, |b| b.clients())
    }
}

/// The path to the MCP server next to the app.
pub fn server_path() -> PathBuf {
    let name = if cfg!(windows) {
        "glitch-craft-mcp.exe"
    } else {
        "glitch-craft-mcp"
    };
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join(name)))
        .unwrap_or_else(|| PathBuf::from(name))
}

/// A Claude Desktop config snippet.
pub fn desktop_config(server: &Path) -> String {
    let v = serde_json::json!({
        "mcpServers": { "glitch-craft": { "command": server.display().to_string() } }
    });
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

/// The command for Claude Code.
pub fn code_command(server: &Path) -> String {
    format!("claude mcp add glitch-craft -- \"{}\"", server.display())
}

struct ShellHost<'a>(&'a mut Shell);

impl Host for ShellHost<'_> {
    fn tabs(&mut self) -> &mut Vec<DocTab> {
        &mut self.0.tabs
    }
    fn active(&mut self) -> &mut usize {
        &mut self.0.active
    }
    fn mode(&self) -> &'static str {
        "live"
    }
    fn render(&mut self, doc: &Document) -> Rendered {
        self.0.render_full(doc)
    }
    fn accel(&self) -> Option<Arc<dyn Accel>> {
        self.0.accel_if_on()
    }
    fn palettes(&self) -> Vec<Palette> {
        gc_palette::builtin()
            .iter()
            .cloned()
            .chain(self.0.palettes.custom.iter().map(|c| c.palette.clone()))
            .collect()
    }
    fn i18n(&self) -> &I18n {
        &self.0.i18n
    }
    fn videos(&mut self) -> &mut Vec<VideoJob> {
        &mut self.0.ai.videos
    }
    fn open(&mut self, path: &Path) -> Result<Vec<String>, String> {
        if gc_video::is_video_path(path) {
            let tools = self
                .0
                .video_tools()
                .ok_or("FFmpeg was not found: videos cannot be opened.")?;
            let tab = crate::video::open_video(tools, path, self.0.repaint.clone())?;
            self.add_tab(tab);
            self.0.recent.push(path);
            return Ok(Vec::new());
        }
        let (tab, warnings) = crate::state::open_path(path).map_err(|e| e.0)?;
        self.add_tab(tab);
        self.0.recent.push(path);
        Ok(warnings)
    }
    fn add_tab(&mut self, tab: DocTab) {
        self.0.add_tab(tab);
    }
}

impl Shell {
    /// Run the AI requests that came from the bridge (in the frame, like user actions).
    pub fn serve_ai(&mut self) {
        let jobs: Vec<_> = match &self.ai.bridge {
            Some(b) => std::iter::from_fn(|| b.try_job()).collect(),
            None => return,
        };
        for job in jobs {
            let steps = |s: &Shell| s.tab().map(|t| (t.uid, t.history.position()));
            let before = steps(self);
            let r = super::call(&mut ShellHost(self), &job.tool, &job.args);
            if !super::tools::is_read_only(&job.tool) {
                // What was done — the name of the new history step, otherwise the tool name.
                let step = (steps(self) != before)
                    .then(|| {
                        self.tab().and_then(|t| {
                            t.history
                                .labels()
                                .get(t.history.position().wrapping_sub(1))
                                .cloned()
                        })
                    })
                    .flatten()
                    .filter(|l| l.starts_with("AI: "));
                let text = match (&r, step) {
                    (Ok(_), Some(l)) => crate::ui::history::label(self, &l),
                    (Ok(_), None) => self.tr1("msg-ai-did", "tool", job.tool.replace('_', " ")),
                    (Err(e), _) => self.tr1("msg-ai-failed", "err", e.clone()),
                };
                self.notify(text, r.is_err());
            }
            job.finish(r);
        }
    }
}
