//! Markdown <-> BlockNote blocks conversion.
//! The .json sidecar (BlockNote blocks) is authoritative; .md is a readable mirror.
//! Conversions live here so UI saves and MCP writes share one implementation.
use serde_json::{json, Value};

fn inline_to_md(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(items) => {
            let mut out = String::new();
            for it in items {
                let t = it.get("type").and_then(|v| v.as_str()).unwrap_or("text");
                match t {
                    "link" => {
                        let href = it.get("href").and_then(|v| v.as_str()).unwrap_or("");
                        let inner = it
                            .get("content")
                            .map(inline_to_md)
                            .unwrap_or_default();
                        out.push_str(&format!("[{}]({})", inner, href));
                    }
                    _ => {
                        let text = it.get("text").and_then(|v| v.as_str()).unwrap_or("");
                        let styles = it.get("styles").cloned().unwrap_or(json!({}));
                        let mut s = text.to_string();
                        if styles.get("code").and_then(|v| v.as_bool()).unwrap_or(false) {
                            s = format!("`{}`", s);
                        }
                        if styles.get("bold").and_then(|v| v.as_bool()).unwrap_or(false) {
                            s = format!("**{}**", s);
                        }
                        if styles.get("italic").and_then(|v| v.as_bool()).unwrap_or(false) {
                            s = format!("*{}*", s);
                        }
                        if styles.get("strike").and_then(|v| v.as_bool()).unwrap_or(false) {
                            s = format!("~~{}~~", s);
                        }
                        out.push_str(&s);
                    }
                }
            }
            out
        }
        _ => String::new(),
    }
}

fn block_to_md(b: &Value, depth: usize, ordinal: &mut usize) -> String {
    let pad = "  ".repeat(depth);
    let ty = b.get("type").and_then(|v| v.as_str()).unwrap_or("paragraph");
    let content = b.get("content").cloned().unwrap_or(Value::Null);
    let props = b.get("props").cloned().unwrap_or(json!({}));
    let mut line = match ty {
        "heading" => {
            let level = props.get("level").and_then(|v| v.as_u64()).unwrap_or(1).clamp(1, 6);
            format!("{}{} {}", pad, "#".repeat(level as usize), inline_to_md(&content))
        }
        "bulletListItem" => {
            *ordinal = 0;
            format!("{}- {}", pad, inline_to_md(&content))
        }
        "numberedListItem" => {
            *ordinal += 1;
            format!("{}{}. {}", pad, ordinal, inline_to_md(&content))
        }
        "checkListItem" => {
            *ordinal = 0;
            let checked = props.get("checked").and_then(|v| v.as_bool()).unwrap_or(false);
            format!("{}- [{}] {}", pad, if checked { "x" } else { " " }, inline_to_md(&content))
        }
        "quote" => format!("{}> {}", pad, inline_to_md(&content)),
        "codeBlock" => {
            let lang = props.get("language").and_then(|v| v.as_str()).unwrap_or("");
            let code = match &content {
                Value::String(s) => s.clone(),
                _ => inline_to_md(&content),
            };
            format!("{}```{}\n{}\n{}```", pad, lang, code, pad)
        }
        "divider" => format!("{}---", pad),
        "image" => {
            let url = props.get("url").and_then(|v| v.as_str()).unwrap_or("");
            let alt = props.get("name").and_then(|v| v.as_str()).unwrap_or("");
            format!("{}![{}]({})", pad, alt, url)
        }
        _ => format!("{}{}", pad, inline_to_md(&content)),
    };
    if ty != "numberedListItem" && ty != "bulletListItem" && ty != "checkListItem" {
        *ordinal = 0;
    }
    if let Some(children) = b.get("children").and_then(|v| v.as_array()) {
        let mut ord = 0;
        for c in children {
            line.push('\n');
            line.push_str(&block_to_md(c, depth + 1, &mut ord));
        }
    }
    line
}

pub fn blocks_to_md(blocks: &Value) -> String {
    let arr = blocks.as_array().cloned().unwrap_or_default();
    let mut out: Vec<String> = Vec::new();
    let mut ord = 0;
    for b in &arr {
        out.push(block_to_md(b, 0, &mut ord));
    }
    out.join("\n\n") + "\n"
}

/// Plain-text extraction for search indexing.
pub fn blocks_to_text(blocks: &Value) -> String {
    let arr = blocks.as_array().cloned().unwrap_or_default();
    let mut out: Vec<String> = Vec::new();
    fn walk(b: &Value, out: &mut Vec<String>) {
        let c = b.get("content").cloned().unwrap_or(Value::Null);
        let t = inline_to_md(&c);
        if !t.trim().is_empty() {
            out.push(t);
        }
        if let Some(ch) = b.get("children").and_then(|v| v.as_array()) {
            for x in ch {
                walk(x, out);
            }
        }
    }
    for b in &arr {
        walk(b, &mut out);
    }
    out.join("\n")
}

fn text_content(s: &str) -> Value {
    json!(s)
}

/// Minimal markdown -> BlockNote blocks (flat, MVP). Used by MCP create/update.
/// Nested indentation and inline styles are not reconstructed (sidecar stays authoritative
/// for UI-authored docs; agent-authored docs round-trip through this parser).
pub fn md_to_blocks(md: &str) -> Value {
    let mut blocks: Vec<Value> = Vec::new();
    let mut lines = md.lines().peekable();
    let mut id = 0u64;
    let mut mk = |ty: &str, props: Value, content: Value| -> Value {
        id += 1;
        json!({ "id": format!("mcp-{}", id), "type": ty, "props": props, "content": content, "children": [] })
    };
    while let Some(line) = lines.next() {
        let t = line.trim_end();
        let s = t.trim_start();
        if s.is_empty() {
            continue;
        }
        if s.starts_with("```") {
            let lang = s[3..].trim().to_string();
            let mut code = String::new();
            for l in lines.by_ref() {
                if l.trim_start().starts_with("```") {
                    break;
                }
                if !code.is_empty() {
                    code.push('\n');
                }
                code.push_str(l);
            }
            blocks.push(mk("codeBlock", json!({ "language": lang }), text_content(&code)));
            continue;
        }
        if s == "---" || s == "***" {
            blocks.push(mk("divider", json!({}), Value::Null));
            continue;
        }
        if let Some(rest) = s.strip_prefix("### ") {
            blocks.push(mk("heading", json!({ "level": 3 }), text_content(rest)));
            continue;
        }
        if let Some(rest) = s.strip_prefix("## ") {
            blocks.push(mk("heading", json!({ "level": 2 }), text_content(rest)));
            continue;
        }
        if let Some(rest) = s.strip_prefix("# ") {
            blocks.push(mk("heading", json!({ "level": 1 }), text_content(rest)));
            continue;
        }
        if let Some(rest) = s.strip_prefix("- [x] ").or_else(|| s.strip_prefix("- [X] ")) {
            blocks.push(mk("checkListItem", json!({ "checked": true }), text_content(rest)));
            continue;
        }
        if let Some(rest) = s.strip_prefix("- [ ] ") {
            blocks.push(mk("checkListItem", json!({ "checked": false }), text_content(rest)));
            continue;
        }
        if let Some(rest) = s.strip_prefix("- ").or_else(|| s.strip_prefix("* ")) {
            blocks.push(mk("bulletListItem", json!({}), text_content(rest)));
            continue;
        }
        if let Some(rest) = s.strip_prefix("> ") {
            blocks.push(mk("quote", json!({}), text_content(rest)));
            continue;
        }
        if let Some(dot) = s.find(". ") {
            let num = &s[..dot];
            if !num.is_empty() && num.chars().all(|c| c.is_ascii_digit()) {
                blocks.push(mk("numberedListItem", json!({}), text_content(&s[dot + 2..])));
                continue;
            }
        }
        if s.starts_with("![") {
            if let Some(close) = s.find("](") {
                let alt = &s[2..close];
                let url = s[close + 2..].trim_end_matches(')');
                blocks.push(mk("image", json!({ "url": url, "name": alt }), Value::Null));
                continue;
            }
        }
        blocks.push(mk("paragraph", json!({}), text_content(s)));
    }
    Value::Array(blocks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_basic() {
        let md = "# 标题\n\n一段中文。\n\n- 项目一\n- [x] 已完成\n\n> 引用\n\n```rust\nfn main() {}\n```\n";
        let blocks = md_to_blocks(md);
        let arr = blocks.as_array().unwrap();
        assert_eq!(arr.len(), 6);
        assert_eq!(arr[0]["type"], "heading");
        assert_eq!(arr[3]["type"], "checkListItem");
        assert_eq!(arr[3]["props"]["checked"], true);
        let back = blocks_to_md(&blocks);
        assert!(back.contains("# 标题"));
        assert!(back.contains("- [x] 已完成"));
        assert!(back.contains("```rust"));
        let text = blocks_to_text(&blocks);
        assert!(text.contains("一段中文"));
    }
}