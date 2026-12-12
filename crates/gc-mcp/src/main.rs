//! `glitch-craft-mcp`: the Glitch Craft MCP server over stdio (for Claude Desktop / Claude Code).
use rmcp::ServiceExt;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let server = gc_mcp::GlitchServer::new(gc_app::palettes::config_dir());
    let service = server.serve(rmcp::transport::stdio()).await?;
    service.waiting().await?;
    Ok(())
}
