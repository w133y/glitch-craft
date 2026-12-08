//! Живий режим у програмі: стан ШІ, налаштування `ai.json`, виконання запитів моста в кадрі.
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
    /// «Дозволити ШІ керувати програмою».
    pub enabled: bool,
    pub bridge: Option<Bridge>,
    /// Тека налаштувань (файл моста й `ai.json`); `None` — тести без диска.
    pub dir: Option<PathBuf>,
    pub dialog: bool,
    /// Помилка запуску моста (показується в діалозі).
    pub error: Option<String>,
    pub videos: Vec<VideoJob>,
}

impl AiState {
    /// Прочитати налаштування з `dir` (типово ввімкнено) і, якщо дозволено, запустити міст.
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

/// Шлях до MCP-сервера поряд із програмою.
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

/// Фрагмент конфігурації Claude Desktop.
pub fn desktop_config(server: &Path) -> String {
    let v = serde_json::json!({
        "mcpServers": { "glitch-craft": { "command": server.display().to_string() } }
    });
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

/// Команда для Claude Code.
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
    /// Виконати запити ШІ, що надійшли з моста (у кадрі, як дії користувача).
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
                // Що зроблено — назвою нового кроку історії, інакше назвою інструмента.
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
