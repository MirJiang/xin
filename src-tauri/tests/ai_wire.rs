//! Real-HTTP wire tests for AI providers: local TcpListener serves SSE (OpenAI-compatible)
//! and NDJSON (Ollama); verifies streaming parse + accumulation end to end.
use std::io::{Read, Write};
use std::net::TcpListener;

// The crate is a binary; integration tests reach modules via path include instead.
#[path = "../src/ai.rs"]
mod ai;
#[path = "../src/core.rs"]
mod core;
#[path = "../src/db.rs"]
mod db;
#[path = "../src/md.rs"]
mod md;
#[path = "../src/search.rs"]
mod search;
#[path = "../src/sync.rs"]
mod sync;

use ai::Msg;
use core::AiSettings;

fn spawn_server(body: &'static str, content_type: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let (mut sock, _) = listener.accept().unwrap();
        let mut buf = [0u8; 8192];
        let _ = sock.read(&mut buf);
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {}\r\nConnection: close\r\n\r\n{}",
            content_type, body
        );
        let _ = sock.write_all(resp.as_bytes());
        let _ = sock.flush();
    });
    format!("http://{}", addr)
}

#[tokio::test]
async fn openai_sse_stream() {
    let sse = "data: {\"choices\":[{\"delta\":{\"content\":\"你好\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"，世界\"}}]}\n\ndata: [DONE]\n\n";
    let url = spawn_server(sse, "text/event-stream");
    let cfg = AiSettings {
        provider: "openai".into(),
        model: "test".into(),
        base_url: url,
        api_key: "k".into(),
        ollama_url: String::new(),
    };
    let mut got = String::new();
    let full = ai::chat_stream(
        &cfg,
        "test-stream",
        &[Msg { role: "user".into(), content: "hi".into() }],
        |d: String| got.push_str(&d),
    )
    .await
    .unwrap();
    assert_eq!(full, "你好，世界");
    assert_eq!(got, "你好，世界");
}

#[tokio::test]
async fn ollama_ndjson_stream() {
    let nd = "{\"message\":{\"content\":\"本地\"}}\n{\"message\":{\"content\":\"模型\"},\"done\":true}\n";
    let url = spawn_server(nd, "application/x-ndjson");
    let cfg = AiSettings {
        provider: "ollama".into(),
        model: "qwen2.5".into(),
        base_url: String::new(),
        api_key: String::new(),
        ollama_url: url,
    };
    let full = ai::chat_stream(&cfg, "test-stream-2", &[Msg { role: "user".into(), content: "hi".into() }], |_| {})
        .await
        .unwrap();
    assert_eq!(full, "本地模型");
}

#[tokio::test]
async fn openai_nonstream() {
    let json = "{\"choices\":[{\"message\":{\"content\":\"整段回答\"}}]}";
    let url = spawn_server(json, "application/json");
    let cfg = AiSettings {
        provider: "openai".into(),
        model: "test".into(),
        base_url: url,
        api_key: String::new(),
        ollama_url: String::new(),
    };
    let full = ai::chat_once(&cfg, &[Msg { role: "user".into(), content: "hi".into() }])
        .await
        .unwrap();
    assert_eq!(full, "整段回答");
}