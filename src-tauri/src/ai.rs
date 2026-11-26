//! AI providers: OpenAI-compatible (incl. DeepSeek) over SSE, Ollama over NDJSON.
//! One HTTP client (reqwest) covers both wire protocols.
use crate::core::AiSettings;
use futures_util::StreamExt;
use serde_json::{json, Value};

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Msg {
    pub role: String,
    pub content: String,
}

fn endpoint(cfg: &AiSettings) -> (String, Value, bool) {
    // (url, body-extra, is_ollama)
    if cfg.provider == "ollama" {
        (
            format!("{}/api/chat", cfg.ollama_url.trim_end_matches('/')),
            json!({}),
            true,
        )
    } else {
        (
            format!("{}/chat/completions", cfg.base_url.trim_end_matches('/')),
            json!({}),
            false,
        )
    }
}

async fn call(
    cfg: &AiSettings,
    messages: &[Msg],
    stream: bool,
    mut on_delta: impl FnMut(String),
) -> Result<String, String> {
    let (url, _extra, is_ollama) = endpoint(cfg);
    let body = json!({ "model": cfg.model, "messages": messages, "stream": stream });
    let client = reqwest::Client::new();
    let mut req = client.post(&url).json(&body);
    if !is_ollama && !cfg.api_key.is_empty() {
        req = req.bearer_auth(&cfg.api_key);
    }
    let resp = req.send().await.map_err(|e| format!("request failed: {e}"))?;
    if !resp.status().is_success() {
        let st = resp.status();
        let txt = resp.text().await.unwrap_or_default();
        return Err(format!("provider HTTP {st}: {}", txt.chars().take(300).collect::<String>()));
    }
    if !stream {
        let v: Value = resp.json().await.map_err(|e| e.to_string())?;
        let text = if is_ollama {
            v["message"]["content"].as_str().unwrap_or("")
        } else {
            v["choices"][0]["message"]["content"].as_str().unwrap_or("")
        };
        return Ok(text.to_string());
    }
    let mut full = String::new();
    let mut buf = String::new();
    let mut bytes = resp.bytes_stream();
    while let Some(chunk) = bytes.next().await {
        let chunk = chunk.map_err(|e| e.to_string())?;
        buf.push_str(&String::from_utf8_lossy(&chunk));
        while let Some(pos) = buf.find('\n') {
            let line: String = buf.drain(..=pos).collect();
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let payload = if is_ollama {
                line.to_string()
            } else if let Some(rest) = line.strip_prefix("data:") {
                rest.trim().to_string()
            } else {
                continue;
            };
            if payload == "[DONE]" {
                continue;
            }
            let v: Value = match serde_json::from_str(&payload) {
                Ok(v) => v,
                Err(_) => continue,
            };
            let delta = if is_ollama {
                v["message"]["content"].as_str().unwrap_or("")
            } else {
                v["choices"][0]["delta"]["content"].as_str().unwrap_or("")
            };
            if !delta.is_empty() {
                full.push_str(delta);
                on_delta(delta.to_string());
            }
        }
    }
    Ok(full)
}

pub async fn chat_stream(
    cfg: &AiSettings,
    messages: &[Msg],
    on_delta: impl FnMut(String),
) -> Result<String, String> {
    call(cfg, messages, true, on_delta).await
}

pub async fn chat_once(cfg: &AiSettings, messages: &[Msg]) -> Result<String, String> {
    call(cfg, messages, false, |_| {}).await
}

pub fn task_messages(task: &str, page_md: &str) -> Vec<Msg> {
    let prompt = match task {
        "summarize" => format!("用中文简洁总结以下文档的要点（条目式，不超过 10 条）：\n\n{}", page_md),
        "organize" => format!(
            "整理以下文档的结构与措辞，输出整理后的完整 markdown（保持原意与信息量，不要添加虚构内容）：\n\n{}",
            page_md
        ),
        "continue" => format!(
            "接着以下文档继续写（只输出续写部分的 markdown，风格与原文一致）：\n\n{}",
            page_md
        ),
        _ => format!("{}", page_md),
    };
    vec![
        Msg { role: "system".into(), content: "你是 Xin 笔记助手，回答使用中文。".into() },
        Msg { role: "user".into(), content: prompt },
    ]
}