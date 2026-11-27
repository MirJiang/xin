// Prevents an extra console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ai;
mod bridge;
mod commands;
mod core;
mod db;
mod mcp;
mod md;
mod search;
mod sync;

use std::sync::Mutex;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    // MCP stdio mode: `xin.exe --mcp` (agent-facing, no GUI).
    if args.iter().any(|a| a == "--mcp") {
        mcp::run_stdio(core::Core::load());
        return;
    }
    // Web/dev bridge: `xin.exe --bridge [port]` (frontend in plain browser, CDP-testable).
    if let Some(i) = args.iter().position(|a| a == "--bridge") {
        let port: u16 = args.get(i + 1).and_then(|p| p.parse().ok()).unwrap_or(8788);
        bridge::run_bridge(core::Core::load(), port);
        return;
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .manage(Mutex::new(core::Core::load()))
        .invoke_handler(commands::all())
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}