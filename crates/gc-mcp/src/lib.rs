//! MCP-сервер Glitch Craft (stdio). Інструменти виконуються в запущеній програмі (живий
//! режим, через місток) або, якщо її немає, на документах у пам'яті (фоновий режим).
use base64::Engine as _;
use gc_app::ai::bridge::Client;
use gc_app::ai::{HeadlessHost, Reply};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData as McpError, RoleServer, ServerHandler};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc;

const INSTRUCTIONS: &str = "Glitch Craft is a layer-based image editor for dithering, glitch, halftone, ASCII and text effects. \
Workflow: open_image (absolute path) -> list_presets / list_effects -> add_preset or add_effect -> render_preview to see the result -> adjust with update_layer / set_layer_style -> export_image. \
get_document shows the layer tree with ids. Every change is one undoable step (undo). \
If the Glitch Craft app is running with AI control allowed, tools act on its open documents live (\"mode\": \"live\"); otherwise on documents kept in this server's memory (\"mode\": \"headless\").";

/// Де виконуються виклики: спершу запущена програма, інакше пам'ять сервера.
pub struct Backend {
    dir: Option<PathBuf>,
    live: Option<Client>,
    headless: Option<HeadlessHost>,
}

impl Backend {
    /// `dir` — тека налаштувань програми (файл моста, власні палітри).
    pub fn new(dir: Option<PathBuf>) -> Self {
        Self {
            dir,
            live: None,
            headless: None,
        }
    }

    fn connect(&mut self) {
        if self.live.is_none() {
            self.live = self.dir.as_deref().and_then(|d| Client::connect(d).ok());
        }
    }

    pub fn call(&mut self, tool: &str, args: &Value) -> Result<Reply, String> {
        for _ in 0..2 {
            self.connect();
            let Some(c) = &mut self.live else { break };
            match c.call(tool, args) {
                Ok(r) => return r,
                // Програму закрили / перезапустили — спробувати ще раз, потім фоновий режим.
                Err(_) => self.live = None,
            }
        }
        let dir = self.dir.as_ref().map(|d| d.join("palettes"));
        let host = self.headless.get_or_insert_with(|| HeadlessHost::new(dir));
        gc_app::ai::call(host, tool, args)
    }
}

type Job = (
    String,
    Value,
    tokio::sync::oneshot::Sender<Result<Reply, String>>,
);

#[derive(Clone)]
pub struct GlitchServer {
    tools: Arc<Vec<Tool>>,
    jobs: mpsc::Sender<Job>,
}

impl GlitchServer {
    /// Окремий потік тримає документи й з'єднання; асинхронна частина лише пересилає запити.
    pub fn new(dir: Option<PathBuf>) -> Self {
        let (jobs, rx) = mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name("glitch-craft-backend".into())
            .spawn(move || {
                let mut backend = Backend::new(dir);
                for (tool, args, reply) in rx {
                    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        backend.call(&tool, &args)
                    }))
                    .unwrap_or_else(|_| Err(format!("Internal error while running {tool}.")));
                    let _ = reply.send(r);
                }
            })
            .expect("backend thread");
        let tools = gc_app::ai::tools::specs()
            .into_iter()
            .map(|t| {
                let schema = match t.schema {
                    Value::Object(o) => o,
                    _ => Default::default(),
                };
                Tool::new(t.name, t.description, Arc::new(schema))
            })
            .collect();
        Self {
            tools: Arc::new(tools),
            jobs,
        }
    }
}

fn content(r: Reply) -> Vec<ContentBlock> {
    let mut out = vec![ContentBlock::text(r.text)];
    if let Some(png) = r.png {
        let b64 = base64::engine::general_purpose::STANDARD.encode(png);
        out.push(ContentBlock::image(b64, "image/png"));
    }
    out
}

impl ServerHandler for GlitchServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(
                "glitch-craft",
                env!("CARGO_PKG_VERSION"),
            ))
            .with_instructions(INSTRUCTIONS)
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, McpError> {
        Ok(ListToolsResult::with_all_items(self.tools.as_ref().clone()))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        if !self.tools.iter().any(|t| t.name == request.name) {
            return Err(McpError::invalid_params(
                format!("Unknown tool '{}'", request.name),
                None,
            ));
        }
        let args = Value::Object(request.arguments.unwrap_or_default());
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.jobs
            .send((request.name.to_string(), args, tx))
            .map_err(|_| McpError::internal_error("backend stopped", None))?;
        let r = rx
            .await
            .map_err(|_| McpError::internal_error("backend stopped", None))?;
        Ok(match r {
            Ok(reply) => CallToolResult::success(content(reply)),
            Err(e) => CallToolResult::error(vec![ContentBlock::text(e)]),
        }
        .into())
    }
}
