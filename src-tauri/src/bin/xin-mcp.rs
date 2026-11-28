//! Standalone MCP server: `xin-mcp` (stdio JSON-RPC).
//!
//! `--version` is handled **before** `Core::load()`: probing a binary must never open
//! a workspace, run migrations, purge trash or build a search index. Keep this branch
//! free of any core/config access; `tests` and `scripts\mcp-version-test.cjs` rely on it.
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if xin_core::mcp::startup_action(&args) == xin_core::mcp::StartupAction::Version {
        println!("xin-mcp {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    xin_core::mcp::run_stdio(xin_core::core::Core::load());
}
