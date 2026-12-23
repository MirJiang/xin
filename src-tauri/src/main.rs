// Prevents an extra console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bridge;
mod commands;
mod dialog;

use std::path::Path;
use std::sync::Mutex;
use xin_core::{core, mcp};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    // Machine-readable identity for scripts and for the update verifier. Like
    // `xin-mcp --version`, this must not touch the workspace or the config file.
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!(
            "xin {} ({})",
            env!("CARGO_PKG_VERSION"),
            xin_core::mcp_host::build_id()
        );
        return;
    }
    if let Some(i) = args.iter().position(|a| a == "--verify-manifest") {
        let Some(path) = args.get(i + 1) else {
            eprintln!("usage: xin --verify-manifest <manifest.json> [--pubkey <base64>]");
            std::process::exit(2);
        };
        let pubkey = args
            .iter()
            .position(|a| a == "--pubkey")
            .and_then(|j| args.get(j + 1).cloned())
            .or_else(xin_core::update::public_key_b64);
        match xin_core::update::verify_manifest_file(Path::new(path), pubkey.as_deref()) {
            Ok(summary) => println!("{summary}"),
            Err(e) => {
                eprintln!("verify-manifest: {e}");
                std::process::exit(2);
            }
        }
        return;
    }
    // Legacy fallback: `xin.exe --mcp` still works for existing agent configs.
    // New configs should launch the standalone `xin-mcp` binary instead.
    if args.iter().any(|a| a == "--mcp") {
        mcp::run_stdio(core::Core::load());
        return;
    }
    // 本地资源服务：把已接入的外部文件只读地喂给 webview（图片/视频/PDF 预览）。
    // 随机端口 + 每次启动随机 token，见 xin_core::assets。
    let _ = xin_core::assets::start();
    // Web/dev bridge: `xin.exe --bridge [port]` (frontend in plain browser, CDP-testable).
    if let Some(i) = args.iter().position(|a| a == "--bridge") {
        let port: u16 = args.get(i + 1).and_then(|p| p.parse().ok()).unwrap_or(8788);
        // 浏览器验证默认使用隔离配置，绝不能改写用户真实工作区。
        // 需要显式访问真实配置时，调用方设置 XIN_DATA_DIR=%APPDATA%\xin opt-in。
        if std::env::var_os("XIN_DATA_DIR").is_none() {
            let dir = std::env::temp_dir().join(format!("xin-bridge-{}", std::process::id()));
            if let Err(error) = std::fs::create_dir_all(&dir) {
                eprintln!(
                    "bridge: cannot create isolated data dir {}: {error}",
                    dir.display()
                );
                std::process::exit(2);
            }
            std::env::set_var("XIN_DATA_DIR", &dir);
            eprintln!("bridge: isolated data dir: {}", dir.display());
        }
        bridge::run_bridge(core::Core::load(), port);
        return;
    }
    // Keep the stable MCP copy fresh on every GUI start, so an app update is picked up
    // by the next agent reconnect even if the user never opens Settings → MCP.
    let _ = xin_core::mcp_host::stage_mcp();

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .manage(Mutex::new(core::Core::load()))
        .invoke_handler(commands::all())
        .build(tauri::generate_context!())
        .expect("error while building tauri application");
    app.run(|_app, event| {
        if let tauri::RunEvent::Exit = event {
            // 退出时杀掉还在跑的本地 agent 子进程，别留孤儿
            xin_core::local_agent::cancel_all();
        }
    });
}
