//! xin-core: storage, database domain, search, markdown, AI transport, and the MCP server.
//! Shared by the desktop shell (`xin`) and the standalone MCP binary (`xin-mcp`).
pub mod agent_mcp;
pub mod analysis;
pub mod assets;
pub mod bigfile;
pub mod core;
pub mod db;
pub mod export;
pub mod ext;
pub mod local_agent;
pub mod mcp;
pub mod mcp_host;
pub mod md;
pub mod office;
pub mod preview;
pub mod watcher;
pub mod search;
pub mod update;
