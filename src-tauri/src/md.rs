//! Markdown <-> BlockNote blocks conversion.
//! The .json sidecar (BlockNote blocks) is authoritative; .md is a readable mirror.
//! Conversions live here so UI saves and MCP writes share one implementation.
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use serde_json::{json, Map, Value};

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
                    "image" => {
                        let href = it.get("href").and_then(|v| v.as_str()).unwrap_or("");
                        let inner = it
                            .get("content")
                            .map(inline_to_md)
                            .unwrap_or_default();
                        out.push_str(&format!("![{}]({})", inner, href));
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
        "table" => {
            let rows = content
                .get("rows")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let header_rows = content
                .get("headerRows")
                .and_then(|v| v.as_u64())
                .unwrap_or(1) as usize;
            let mut lines: Vec<String> = Vec::new();
            for (i, row) in rows.iter().enumerate() {
                let cells = row
                    .get("cells")
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_default();
                let text = cells
                    .iter()
                    .map(|c| {
                        c.get("content")
                            .map(inline_to_md)
                            .unwrap_or_default()
                            .replace('|', "\\|")
                    })
                    .collect::<Vec<_>>()
                    .join(" | ");
                lines.push(format!("{pad}| {text} |"));
                if i + 1 == header_rows.max(1) {
                    let sep = cells.iter().map(|_| "---").collect::<Vec<_>>().join(" | ");
                    lines.push(format!("{pad}| {sep} |"));
                }
            }
            lines.join("\n")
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
        if b.get("type").and_then(|v| v.as_str()) == Some("table") {
            if let Some(rows) = b
                .get("content")
                .and_then(|v| v.get("rows"))
                .and_then(|v| v.as_array())
            {
                for row in rows {
                    if let Some(cells) = row.get("cells").and_then(|v| v.as_array()) {
                        for cell in cells {
                            if let Some(content) = cell.get("content") {
                                let t = inline_to_md(content);
                                if !t.trim().is_empty() {
                                    out.push(t);
                                }
                            }
                        }
                    }
                }
            }
            return;
        }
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

// ---------------------------------------------------------------------------
// Markdown -> BlockNote
// ---------------------------------------------------------------------------

struct Ctx {
    next_id: u64,
}

impl Ctx {
    fn id(&mut self) -> String {
        self.next_id += 1;
        format!("mcp-{}", self.next_id)
    }

    fn block(&mut self, ty: &str, props: Value, content: Value) -> Value {
        json!({
            "id": self.id(),
            "type": ty,
            "props": props,
            "content": content,
            "children": []
        })
    }
}

fn style_object(name: &str) -> Value {
    let mut m = Map::new();
    m.insert(name.to_string(), Value::Bool(true));
    Value::Object(m)
}

fn push_text(out: &mut Vec<Value>, text: &str, style: Option<&str>) {
    if text.is_empty() {
        return;
    }
    let styles = style.map(style_object).unwrap_or_else(|| json!({}));
    if let Some(Value::Object(last)) = out.last_mut() {
        if last.get("type").and_then(|v| v.as_str()) == Some("text")
            && last.get("styles") == Some(&styles)
        {
            let old = last
                .get("text")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            last.insert("text".into(), json!(format!("{old}{text}")));
            return;
        }
    }
    out.push(json!({ "type": "text", "text": text, "styles": styles }));
}

fn apply_style(items: &mut [Value], name: &str) {
    for item in items.iter_mut() {
        match item.get("type").and_then(|v| v.as_str()) {
            Some("text") => {
                if let Some(styles) = item.get_mut("styles").and_then(|v| v.as_object_mut()) {
                    styles.insert(name.to_string(), Value::Bool(true));
                } else {
                    item["styles"] = style_object(name);
                }
            }
            Some("link") => {
                if let Some(content) = item.get_mut("content").and_then(|v| v.as_array_mut()) {
                    apply_style(content, name);
                }
            }
            Some("image") => {
                if let Some(content) = item.get_mut("content").and_then(|v| v.as_array_mut()) {
                    apply_style(content, name);
                }
            }
            _ => {}
        }
    }
}

fn inline_text(items: &[Value]) -> String {
    let mut out = String::new();
    for item in items {
        match item.get("type").and_then(|v| v.as_str()) {
            Some("link") => {
                if let Some(c) = item.get("content").and_then(|v| v.as_array()) {
                    out.push_str(&inline_text(c));
                }
            }
            Some("image") => {
                if let Some(c) = item.get("content").and_then(|v| v.as_array()) {
                    out.push_str(&inline_text(c));
                }
            }
            _ => {
                if let Some(t) = item.get("text").and_then(|v| v.as_str()) {
                    out.push_str(t);
                }
            }
        }
    }
    out
}

fn normalize_inline(items: &mut [Value]) {
    for item in items {
        match item.get("type").and_then(|v| v.as_str()) {
            Some("image") => {
                item["type"] = json!("link");
            }
            Some("link") => {
                if let Some(content) = item.get_mut("content").and_then(|v| v.as_array_mut()) {
                    normalize_inline(content);
                }
            }
            _ => {}
        }
    }
}

fn paragraph_block(ctx: &mut Ctx, mut content: Vec<Value>) -> Value {
    if content.len() == 1 && content[0]["type"] == "image" {
        let href = content[0]["href"].as_str().unwrap_or_default().to_string();
        let name = content[0]
            .get("content")
            .and_then(|v| v.as_array())
            .map(|v| inline_text(v))
            .unwrap_or_default();
        return ctx.block("image", json!({ "url": href, "name": name }), Value::Null);
    }
    normalize_inline(&mut content);
    ctx.block("paragraph", json!({}), Value::Array(content))
}

fn end_matches(expected: TagEnd, actual: TagEnd) -> bool {
    match (expected, actual) {
        (TagEnd::BlockQuote(_), TagEnd::BlockQuote(_)) => true,
        (TagEnd::List(_), TagEnd::List(_)) => true,
        (TagEnd::Heading(_), TagEnd::Heading(_)) => true,
        _ => expected == actual,
    }
}

/// Inline events until `end`. `block_stops` makes list/paragraph starts and the end tag
/// (for list items) stop without consuming, so the block parser can take over.
fn parse_inline(
    events: &[Event],
    pos: &mut usize,
    end: TagEnd,
    block_stops: bool,
    ctx: &mut Ctx,
) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    while *pos < events.len() {
        match &events[*pos] {
            Event::End(t) if end_matches(end, *t) => {
                if !block_stops {
                    *pos += 1;
                }
                break;
            }
            Event::End(_) => *pos += 1,
            Event::Start(Tag::Strong) => {
                *pos += 1;
                let mut inner = parse_inline(events, pos, TagEnd::Strong, false, ctx);
                apply_style(&mut inner, "bold");
                out.extend(inner);
            }
            Event::Start(Tag::Emphasis) => {
                *pos += 1;
                let mut inner = parse_inline(events, pos, TagEnd::Emphasis, false, ctx);
                apply_style(&mut inner, "italic");
                out.extend(inner);
            }
            Event::Start(Tag::Strikethrough) => {
                *pos += 1;
                let mut inner = parse_inline(events, pos, TagEnd::Strikethrough, false, ctx);
                apply_style(&mut inner, "strike");
                out.extend(inner);
            }
            Event::Start(Tag::Link { dest_url, .. }) => {
                let href = dest_url.to_string();
                *pos += 1;
                let inner = parse_inline(events, pos, TagEnd::Link, false, ctx);
                out.push(json!({ "type": "link", "href": href, "content": inner }));
            }
            Event::Start(Tag::Image { dest_url, .. }) => {
                // BlockNote has no inline image; keep it navigable as a link.
                let href = dest_url.to_string();
                *pos += 1;
                let mut alt = parse_inline(events, pos, TagEnd::Image, false, ctx);
                if alt.is_empty() {
                    alt.push(json!({ "type": "text", "text": href.clone(), "styles": {} }));
                }
                out.push(json!({ "type": "image", "href": href, "content": alt }));
            }
            Event::Start(Tag::List(_))
                if block_stops => break,
            Event::Start(Tag::Paragraph) if block_stops => break,
            Event::Start(_) => *pos += 1,
            Event::Text(t) => {
                push_text(&mut out, t, None);
                *pos += 1;
            }
            Event::Code(c) => {
                push_text(&mut out, c, Some("code"));
                *pos += 1;
            }
            Event::InlineMath(m) | Event::DisplayMath(m) => {
                push_text(&mut out, m, Some("code"));
                *pos += 1;
            }
            Event::Html(h) | Event::InlineHtml(h) => {
                push_text(&mut out, h, None);
                *pos += 1;
            }
            Event::FootnoteReference(label) => {
                push_text(&mut out, &format!("[^{label}]"), None);
                *pos += 1;
            }
            Event::SoftBreak => {
                push_text(&mut out, " ", None);
                *pos += 1;
            }
            Event::HardBreak => {
                push_text(&mut out, "\n", None);
                *pos += 1;
            }
            Event::TaskListMarker(_) | Event::Rule => *pos += 1,
        }
    }
    out
}

fn parse_list(
    events: &[Event],
    pos: &mut usize,
    ordered: bool,
    ctx: &mut Ctx,
) -> Vec<Value> {
    let mut items = Vec::new();
    while *pos < events.len() {
        match &events[*pos] {
            Event::Start(Tag::Item) => {
                *pos += 1;
                items.push(parse_item(events, pos, ordered, ctx));
            }
            Event::End(TagEnd::List(_)) => {
                *pos += 1;
                break;
            }
            Event::End(_) => *pos += 1,
            _ => *pos += 1,
        }
    }
    items
}

fn parse_item(
    events: &[Event],
    pos: &mut usize,
    ordered: bool,
    ctx: &mut Ctx,
) -> Value {
    let mut content: Vec<Value> = Vec::new();
    let mut children: Vec<Value> = Vec::new();
    let mut checked: Option<bool> = None;
    while *pos < events.len() {
        match &events[*pos] {
            Event::End(TagEnd::Item) => {
                *pos += 1;
                break;
            }
            Event::TaskListMarker(b) => {
                checked = Some(*b);
                *pos += 1;
            }
            Event::Start(Tag::List(start)) => {
                let nested_ordered = start.is_some();
                *pos += 1;
                children.extend(parse_list(events, pos, nested_ordered, ctx));
            }
            Event::Start(Tag::Paragraph) => {
                *pos += 1;
                let c = parse_inline(events, pos, TagEnd::Paragraph, false, ctx);
                if content.is_empty() && children.is_empty() {
                    content = c;
                } else {
                    children.push(paragraph_block(ctx, c));
                }
            }
            Event::End(_) => *pos += 1,
            _ => {
                let c = parse_inline(events, pos, TagEnd::Item, true, ctx);
                if content.is_empty() && children.is_empty() {
                    content = c;
                } else if !c.is_empty() {
                    children.push(paragraph_block(ctx, c));
                }
            }
        }
    }
    normalize_inline(&mut content);
    let (ty, props) = match checked {
        Some(b) => ("checkListItem", json!({ "checked": b })),
        None if ordered => ("numberedListItem", json!({})),
        None => ("bulletListItem", json!({})),
    };
    let mut block = ctx.block(ty, props, Value::Array(content));
    block["children"] = Value::Array(children);
    block
}

fn parse_table_cells(
    events: &[Event],
    pos: &mut usize,
    end: TagEnd,
    ctx: &mut Ctx,
) -> Value {
    let mut cells = Vec::new();
    while *pos < events.len() {
        match &events[*pos] {
            Event::End(t) if end_matches(end, *t) => {
                *pos += 1;
                break;
            }
            Event::Start(Tag::TableCell) => {
                *pos += 1;
                let mut content = parse_inline(events, pos, TagEnd::TableCell, false, ctx);
                normalize_inline(&mut content);
                cells.push(json!({
                    "type": "tableCell",
                    "props": {
                        "backgroundColor": "default",
                        "textColor": "default",
                        "textAlignment": "left",
                        "colspan": 1,
                        "rowspan": 1
                    },
                    "content": content
                }));
            }
            Event::End(_) => *pos += 1,
            _ => *pos += 1,
        }
    }
    json!({ "cells": cells })
}

fn parse_table(events: &[Event], pos: &mut usize, ctx: &mut Ctx) -> Value {
    *pos += 1; // Start(Table)
    let mut rows = Vec::new();
    let mut header_rows = 0u64;
    while *pos < events.len() {
        match &events[*pos] {
            Event::End(TagEnd::Table) => {
                *pos += 1;
                break;
            }
            Event::Start(Tag::TableHead) => {
                *pos += 1;
                header_rows = 1;
                rows.push(parse_table_cells(events, pos, TagEnd::TableHead, ctx));
            }
            Event::Start(Tag::TableRow) => {
                *pos += 1;
                rows.push(parse_table_cells(events, pos, TagEnd::TableRow, ctx));
            }
            Event::End(_) => *pos += 1,
            _ => *pos += 1,
        }
    }
    ctx.block(
        "table",
        json!({ "textColor": "default" }),
        json!({
            "type": "tableContent",
            "columnWidths": [],
            "headerRows": header_rows,
            "headerCols": 0,
            "rows": rows
        }),
    )
}

fn parse_blocks(
    events: &[Event],
    pos: &mut usize,
    end: Option<TagEnd>,
    ctx: &mut Ctx,
) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    while *pos < events.len() {
        if let Event::End(t) = &events[*pos] {
            if end.map(|e| end_matches(e, *t)).unwrap_or(false) {
                *pos += 1;
                return out;
            }
            *pos += 1;
            continue;
        }
        match &events[*pos] {
            Event::Start(Tag::Paragraph) => {
                *pos += 1;
                let content = parse_inline(events, pos, TagEnd::Paragraph, false, ctx);
                out.push(paragraph_block(ctx, content));
            }
            Event::Start(Tag::Heading { level, .. }) => {
                let level_num = *level as u8;
                *pos += 1;
                let content = parse_inline(events, pos, TagEnd::Heading(*level), false, ctx);
                let mut content = content;
                normalize_inline(&mut content);
                out.push(ctx.block(
                    "heading",
                    json!({ "level": level_num }),
                    Value::Array(content),
                ));
            }
            Event::Start(Tag::BlockQuote(_)) => {
                *pos += 1;
                let mut children = parse_blocks(events, pos, Some(TagEnd::BlockQuote(None)), ctx);
                let content = match children.first() {
                    Some(first)
                        if matches!(
                            first.get("type").and_then(|v| v.as_str()),
                            Some("paragraph") | Some("heading")
                        ) =>
                    {
                        let c = first
                            .get("content")
                            .cloned()
                            .unwrap_or_else(|| json!([]));
                        children.remove(0);
                        c
                    }
                    _ => json!([]),
                };
                let mut content = content;
                if let Some(items) = content.as_array_mut() {
                    normalize_inline(items);
                }
                let mut block = ctx.block("quote", json!({}), content);
                block["children"] = Value::Array(children);
                out.push(block);
            }
            Event::Start(Tag::List(start)) => {
                let ordered = start.is_some();
                *pos += 1;
                out.extend(parse_list(events, pos, ordered, ctx));
            }
            Event::Start(Tag::Item) => {
                *pos += 1;
                out.push(parse_item(events, pos, false, ctx));
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                let lang = match kind {
                    CodeBlockKind::Fenced(l) => l.to_string(),
                    CodeBlockKind::Indented => String::new(),
                };
                *pos += 1;
                let mut text = String::new();
                while *pos < events.len() {
                    match &events[*pos] {
                        Event::End(TagEnd::CodeBlock) => {
                            *pos += 1;
                            break;
                        }
                        Event::Text(t) => text.push_str(t),
                        Event::Code(c) => text.push_str(c),
                        Event::SoftBreak | Event::HardBreak => text.push('\n'),
                        _ => {}
                    }
                    *pos += 1;
                }
                let mut block = ctx.block(
                    "codeBlock",
                    json!({ "language": lang }),
                    Value::String(text),
                );
                block["children"] = Value::Array(vec![]);
                out.push(block);
            }
            Event::Start(Tag::Image { dest_url, .. }) => {
                let url = dest_url.to_string();
                *pos += 1;
                let alt = parse_inline(events, pos, TagEnd::Image, false, ctx);
                out.push(ctx.block(
                    "image",
                    json!({ "url": url, "name": inline_text(&alt) }),
                    Value::Null,
                ));
            }
            Event::Start(Tag::HtmlBlock) => {
                *pos += 1;
                let mut text = String::new();
                while *pos < events.len() {
                    match &events[*pos] {
                        Event::End(TagEnd::HtmlBlock) => {
                            *pos += 1;
                            break;
                        }
                        Event::Text(t) | Event::Html(t) => text.push_str(t),
                        _ => {}
                    }
                    *pos += 1;
                }
                if !text.trim().is_empty() {
                    out.push(ctx.block(
                        "paragraph",
                        json!({}),
                        Value::Array(vec![json!({ "type": "text", "text": text.trim(), "styles": {} })]),
                    ));
                }
            }
            Event::Start(Tag::Table(_)) => {
                out.push(parse_table(events, pos, ctx));
            }
            Event::Start(_) => *pos += 1,
            Event::Rule => {
                *pos += 1;
                out.push(ctx.block("divider", json!({}), Value::Null));
            }
            Event::Text(t) => {
                let mut content = Vec::new();
                push_text(&mut content, t, None);
                *pos += 1;
                out.push(ctx.block("paragraph", json!({}), Value::Array(content)));
            }
            _ => *pos += 1,
        }
    }
    out
}

/// Markdown -> BlockNote blocks. Supports headings, paragraphs, inline styles/links,
/// nested bullet/ordered/task lists, quotes, fenced code, images and rules.
pub fn md_to_blocks(md: &str) -> Value {
    let options = Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS | Options::ENABLE_TABLES;
    let events: Vec<Event> = Parser::new_ext(md, options).collect();
    let mut pos = 0usize;
    let mut ctx = Ctx { next_id: 0 };
    Value::Array(parse_blocks(&events, &mut pos, None, &mut ctx))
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

    #[test]
    fn rich_inline_and_nested_lists() {
        let md = "**粗体** 与 *斜体* 和 `code` 以及 [链接](https://example.com)\n\n- 父\n  - 子\n- [x] 完成\n\n> 引用\n\n---\n\n![图](https://example.com/a.png)\n";
        let blocks = md_to_blocks(md);
        let arr = blocks.as_array().unwrap();
        let flat = serde_json::to_string(&blocks).unwrap();
        assert!(flat.contains("\"bold\":true"), "{flat}");
        assert!(flat.contains("\"italic\":true"), "{flat}");
        assert!(flat.contains("\"code\":true"), "{flat}");
        assert!(flat.contains("\"type\":\"link\""), "{flat}");
        let list = arr
            .iter()
            .find(|b| b["type"] == "bulletListItem")
            .expect("bullet list");
        assert_eq!(list["children"].as_array().unwrap().len(), 1, "nested child");
        assert_eq!(list["children"][0]["content"][0]["text"], "子");
        let task = arr
            .iter()
            .find(|b| b["type"] == "checkListItem")
            .expect("task item");
        assert_eq!(task["props"]["checked"], true);
        let quote = arr.iter().find(|b| b["type"] == "quote").expect("quote");
        assert_eq!(quote["content"][0]["text"], "引用");
        assert!(arr.iter().any(|b| b["type"] == "divider"));
        assert!(arr.iter().any(|b| b["type"] == "image"));
        let back = blocks_to_md(&blocks);
        assert!(back.contains("**粗体**"), "{back}");
        assert!(back.contains("[链接](https://example.com)"), "{back}");
        assert!(back.contains("  - 子"), "{back}");
    }

    #[test]
    fn table_roundtrip() {
        let md = "| A | B |\n|---|---|\n| 1 | **2** |\n";
        let blocks = md_to_blocks(md);
        let table = blocks
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["type"] == "table")
            .expect("table block");
        assert_eq!(table["content"]["headerRows"], 1);
        assert_eq!(table["content"]["rows"].as_array().unwrap().len(), 2);
        let bold =
            serde_json::to_string(&table["content"]["rows"][1]["cells"][1]["content"]).unwrap();
        assert!(bold.contains("\"bold\":true"), "{bold}");
        let back = blocks_to_md(&blocks);
        assert!(back.contains("| A | B |"), "{back}");
        assert!(back.contains("| --- | --- |"), "{back}");
    }
}
