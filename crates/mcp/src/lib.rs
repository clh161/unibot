//! `unibot mcp`: a Model Context Protocol server, over stdio, that lets an AI
//! client (Claude Desktop, Claude Code) read and edit Unibot's profiles and
//! colour rules, look at saved snapshots and test rules against them.
//!
//! The AI only helps write rules. There is no click tool: the Rust engine in
//! the panel stays the only thing that clicks. Everything goes through
//! [`unibot_rules::RuleStore`], so edits are revision-checked, locked and
//! backed up the same way as the panel's own, and a running bot picks them up
//! live. Nothing listens on the network.
pub mod link;
mod server;
mod vision;

pub use server::UnibotServer;

use anyhow::Result;
use rmcp::ServiceExt;
use unibot_rules::RuleStore;

/// Serve MCP on stdin/stdout until the client disconnects.
pub fn serve_stdio(store: RuleStore) -> Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async move {
        let service = UnibotServer::new(store)
            .serve(rmcp::transport::stdio())
            .await?;
        service.waiting().await?;
        Ok(())
    })
}
