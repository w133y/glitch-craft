//! `glitch-craft-mcp`: the Glitch Craft MCP server over stdio (for Claude Desktop / Claude Code).
use rmcp::ServiceExt;

/// The allocator the app uses: all effects render ~23 % faster with it (1920×1280, 182
/// effects: 10.8 s against 14.1 s with the system's).
#[global_allocator]
static ALLOC: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let server = gc_mcp::GlitchServer::new(gc_app::palettes::config_dir());
    let service = server.serve(rmcp::transport::stdio()).await?;
    service.waiting().await?;
    Ok(())
}
