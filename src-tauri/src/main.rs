// Prevents an extra console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ai;
mod commands;
mod core;
mod mcp;
mod md;
mod search;

use std::sync::Mutex;

fn main() {
    // MCP stdio mode: `xin.exe --mcp` (agent-facing, no GUI).
    if std::env::args().any(|a| a == "--mcp") {
        mcp::run_stdio(core::Core::load());
        return;
    }
    tauri::Builder::default()
        .manage(Mutex::new(core::Core::load()))
        .invoke_handler(commands::all())
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}