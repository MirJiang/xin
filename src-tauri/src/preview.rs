//! 外部文件的"展示"能力：Markdown → 安全 HTML、CSV → 行列表。
//!
//! 两者都是**纯函数**（不碰工作区、不碰数据库），所以浏览器调试模式、桌面模式
//! 走的是同一份逻辑，也容易单测。
//!
//! 安全：外部 `.md` 是别人的文件，里面可能有 `<script>` 或 `javascript:` 链接，
//! 而 webview 的 CSP 是 null。这里做两件事：
//! 1. 丢掉所有原始 HTML 事件（只保留我们自己生成的标签）；
//! 2. 链接/图片地址只放行 http(s) / mailto / #锚点 / 相对路径，其余降级成纯文本。
//! 于是输出里不会出现任何未转义的第三方标记。

use pulldown_cmark::{html, CodeBlockKind, CowStr, Event, Options, Parser, Tag, TagEnd};

/// 链接地址白名单：不安全的一律换成空串（pulldown 会输出 `<a href="">`，
/// 再把它退化成文本更好——所以这里返回 None 表示"别当链接"）。
fn safe_url(url: &str) -> Option<String> {
    let u = url.trim();
    if u.is_empty() {
        return Some(String::new());
    }
    // 相对路径 / 锚点 / 协议相对
    if u.starts_with('#') || u.starts_with('/') || u.starts_with("./") || u.starts_with("../") {
        return Some(u.to_string());
    }
    if u.starts_with("//") {
        return Some(format!("https:{u}"));
    }
    match u.split_once(':') {
        // 没有冒号 = 相对路径（a.md、img/x.png）
        None => Some(u.to_string()),
        Some((scheme, _)) => {
            let s = scheme.to_ascii_lowercase();
            match s.as_str() {
                "http" | "https" | "mailto" => Some(u.to_string()),
                _ => None,
            }
        }
    }
}

/// 把 Markdown 渲染成可以 `dangerouslySetInnerHTML` 的 HTML（已过滤原始 HTML + 危险链接）。
pub fn md_to_html(md: &str) -> String {
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_TASKLISTS);
    opts.insert(Options::ENABLE_FOOTNOTES);

    // 处于原始 HTML 块内部时整段丢弃
    let mut in_html_block = 0usize;
    let parser = Parser::new_ext(md, opts).filter_map(|ev| match ev {
        Event::Html(_) | Event::InlineHtml(_) => None,
        Event::Start(Tag::HtmlBlock) => {
            in_html_block += 1;
            None
        }
        Event::End(TagEnd::HtmlBlock) => {
            in_html_block = in_html_block.saturating_sub(1);
            None
        }
        _ if in_html_block > 0 => None,
        Event::Start(Tag::Link { link_type, dest_url, title, id }) => match safe_url(&dest_url) {
            Some(u) => Some(Event::Start(Tag::Link {
                link_type,
                dest_url: CowStr::from(u),
                title,
                id,
            })),
            None => Some(Event::Start(Tag::Emphasis)), // 不安全链接退化成斜体文本
        },
        Event::End(TagEnd::Link) => Some(Event::End(TagEnd::Emphasis)),
        Event::Start(Tag::Image { link_type, dest_url, title, id }) => match safe_url(&dest_url) {
            Some(u) => Some(Event::Start(Tag::Image {
                link_type,
                dest_url: CowStr::from(u),
                title,
                id,
            })),
            None => None,
        },
        Event::End(TagEnd::Image) => None,
        Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(lang))) => {
            Some(Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(lang))))
        }
        other => Some(other),
    });

    let mut out = String::new();
    html::push_html(&mut out, parser);
    out
}

/// 解析 CSV/TSV。返回行 × 列的字符串矩阵（首行通常表头）。
/// `max_rows` / `max_cols` 防止超大文件把界面拖死。
pub fn csv_parse(text: &str, max_rows: usize, max_cols: usize) -> Vec<Vec<String>> {
    let delim = detect_delimiter(text);
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = text.chars().peekable();

    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(c);
            }
            continue;
        }
        match c {
            '"' if field.is_empty() => in_quotes = true,
            _ if c == delim => {
                row.push(std::mem::take(&mut field));
                if row.len() >= max_cols {
                    // 超宽：剩下的塞进最后一格，避免无限增长
                    row.truncate(max_cols);
                }
            }
            '\r' => { /* 由 \n 处理，兼容 CRLF */ }
            '\n' => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
                if rows.len() >= max_rows {
                    return rows;
                }
            }
            _ => field.push(c),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

/// 逗号还是制表符：按第一行里哪个更多来猜。
fn detect_delimiter(text: &str) -> char {
    let first = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let tabs = first.matches('\t').count();
    let commas = first.matches(',').count();
    let semis = first.matches(';').count();
    if tabs > commas && tabs >= semis {
        '\t'
    } else if semis > commas {
        ';'
    } else {
        ','
    }
}

// ------------------------------------------------------------ 语法高亮 ——

/// 语言族：决定注释/字符串/关键字怎么认。
fn lang_family(fmt: &str) -> &'static str {
    match fmt {
        "js" | "mjs" | "cjs" | "jsx" | "ts" | "tsx" | "java" | "kt" | "cs" | "c" | "h" | "cpp"
        | "hpp" | "cc" | "rs" | "go" | "swift" | "dart" | "scss" | "less" | "css" | "php" => "csrc",
        "py" | "sh" | "ps1" | "bat" | "cmd" | "yaml" | "yml" | "toml" | "ini" | "conf" | "cfg"
        | "env" | "properties" | "r" | "rb" | "ls" => "hash",
        "sql" | "lua" => "dash",
        "html" | "htm" | "xml" | "vue" | "svelte" | "svg" => "markup",
        "json" => "json",
        _ => "plain",
    }
}

fn keywords(family: &str) -> &'static [&'static str] {
    match family {
        "csrc" => &[
            "abstract", "as", "async", "await", "break", "case", "catch", "class", "const",
            "continue", "crate", "default", "delete", "do", "else", "enum", "export", "extends",
            "extern", "false", "final", "finally", "fn", "for", "foreach", "from", "func", "fn",
            "if", "impl", "implements", "import", "in", "instanceof", "interface", "let", "loop",
            "match", "mod", "mut", "new", "null", "of", "package", "private", "protected", "pub",
            "public", "return", "self", "static", "struct", "super", "switch", "this", "throw",
            "trait", "true", "try", "type", "typeof", "undefined", "union", "unsafe", "use", "var",
            "void", "where", "while", "yield", "nullptr", "sizeof", "template", "namespace",
        ],
        "hash" => &[
            "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del",
            "elif", "else", "except", "False", "finally", "for", "from", "global", "if", "import",
            "in", "is", "lambda", "None", "nonlocal", "not", "or", "pass", "print", "raise",
            "return", "True", "try", "while", "with", "yield", "then", "fi", "do", "done", "case",
            "esac", "function", "local", "export", "echo", "cd", "echo", "set", "source", "true",
            "false",
        ],
        "dash" => &[
            "select", "from", "where", "insert", "into", "values", "update", "set", "delete",
            "create", "table", "index", "drop", "alter", "join", "left", "right", "inner", "on",
            "group", "by", "order", "having", "limit", "offset", "and", "or", "not", "null",
            "primary", "key", "foreign", "references", "default", "as", "distinct", "union",
            "function", "begin", "end", "declare", "local", "if", "then", "else", "while", "for",
            "return", "true", "false", "nil", "print",
        ],
        "markup" => &[
            "html", "head", "body", "div", "span", "script", "style", "link", "meta", "title",
            "p", "a", "img", "ul", "ol", "li", "table", "tr", "td", "th", "section", "header",
            "footer", "nav", "form", "input", "button", "template", "svg", "path", "g", "text",
        ],
        "json" => &["true", "false", "null"],
        _ => &[],
    }
}

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

fn span(cls: &str, text: &str) -> String {
    format!("<span class=\"{cls}\">{}</span>", esc(text))
}

/// 把源码变成带 `<span class="hl-*">` 的 HTML。
/// **安全性**：所有原始字符都经过转义，标签全部是本函数自己生成的，
/// 所以可以直接 `dangerouslySetInnerHTML`。
pub fn highlight(code: &str, fmt: &str) -> String {
    let family = lang_family(fmt);
    let kws = keywords(family);
    let is_kw = |w: &str| kws.iter().any(|k| k.eq_ignore_ascii_case(w));

    // 注释起始符
    let (line_comment, block_comment) = match family {
        "hash" => (Some("#"), None),
        "dash" => (Some("--"), Some(("/*", "*/"))),
        "markup" => (None, Some(("<!--", "-->"))),
        "json" => (None, None),
        "plain" => (None, None),
        _ => (Some("//"), Some(("/*", "*/"))),
    };

    let chars: Vec<char> = code.chars().collect();
    let mut out = String::with_capacity(code.len() + code.len() / 4);
    let mut i = 0usize;
    let slice = |a: usize, b: usize| -> String { chars[a..b].iter().collect() };

    while i < chars.len() {
        let c = chars[i];

        // 行注释
        if let Some(lc) = line_comment {
            let lc_chars: Vec<char> = lc.chars().collect();
            if chars[i..].starts_with(&lc_chars) && lc_chars.len() <= chars.len() - i {
                let start = i;
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
                out.push_str(&span("hl-c", &slice(start, i)));
                continue;
            }
        }
        // 块注释
        if let Some((open, close)) = block_comment {
            let open_chars: Vec<char> = open.chars().collect();
            let close_chars: Vec<char> = close.chars().collect();
            if chars[i..].starts_with(&open_chars) {
                let start = i;
                i += open_chars.len();
                while i < chars.len() && !chars[i..].starts_with(&close_chars) {
                    i += 1;
                }
                i = (i + close_chars.len()).min(chars.len());
                out.push_str(&span("hl-c", &slice(start, i)));
                continue;
            }
        }
        // 字符串
        if c == '"' || c == '\'' || c == '`' {
            if family != "plain" {
                let quote = c;
                let start = i;
                i += 1;
                while i < chars.len() {
                    if chars[i] == '\\' {
                        i += 2;
                        continue;
                    }
                    if chars[i] == quote {
                        i += 1;
                        break;
                    }
                    if family != "markup" && chars[i] == '\n' && quote != '`' {
                        break; // 未闭合：到行尾为止，别把整篇吞掉
                    }
                    i += 1;
                }
                i = i.min(chars.len());
                out.push_str(&span("hl-s", &slice(start, i)));
                continue;
            }
        }
        // 数字
        if c.is_ascii_digit() {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '.' || chars[i] == '_') {
                i += 1;
            }
            out.push_str(&span("hl-n", &slice(start, i)));
            continue;
        }
        // 标识符 / 关键字
        if c.is_alphabetic() || c == '_' || c == '$' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '$') {
                i += 1;
            }
            let word = slice(start, i);
            if is_kw(&word) {
                out.push_str(&span("hl-k", &word));
            } else if family == "markup" && i < chars.len() && chars[i] == '>' {
                out.push_str(&span("hl-t", &word));
            } else {
                out.push_str(&esc(&word));
            }
            continue;
        }
        // 其它字符
        let buf: String = c.to_string();
        out.push_str(&esc(&buf));
        i += 1;
    }
    out
}

/// 这个扩展名值得给一个只读高亮视图吗（短文件、代码/配置类）
pub fn highlightable(fmt: &str) -> bool {
    !matches!(lang_family(fmt), "plain")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_basic_blocks() {
        let html = md_to_html("# 标题\n\n正文 **粗体** 和 `代码`\n\n- a\n- b\n");
        assert!(html.contains("<h1>标题</h1>"));
        assert!(html.contains("<strong>粗体</strong>"));
        assert!(html.contains("<code>代码</code>"));
        assert!(html.contains("<li>a</li>"));
    }

    #[test]
    fn markdown_tables_tasks_and_footnotes() {
        let html = md_to_html(
            "| 名称 | 数量 |\n| --- | ---: |\n| 苹果 | 2 |\n\n- [x] 完成\n- [ ] 未完成\n\n脚注[^1]\n\n[^1]: 说明\n",
        );
        assert!(html.contains("<table>"), "{html}");
        assert!(html.contains("type=\"checkbox\""), "{html}");
        assert!(html.contains("脚注"), "{html}");
        assert!(html.contains("footnote"), "{html}");
    }

    #[test]
    fn unterminated_fence_does_not_panic() {
        let html = md_to_html("```rust\nfn main() {}\n");
        assert!(html.contains("rust"));
    }

    #[test]
    fn raw_html_is_stripped() {
        let html = md_to_html("开头\n\n<script>alert(1)</script>\n\n<div onclick=\"x\">hi</div>\n\n结尾");
        assert!(!html.contains("<script"), "原始 HTML 必须被丢掉: {html}");
        assert!(!html.contains("onclick"));
        assert!(html.contains("结尾"));
        // 行内 HTML 也不能漏
        let inline = md_to_html("点这里 <img src=x onerror=alert(1)> 看");
        assert!(!inline.contains("onerror"), "{inline}");
    }

    #[test]
    fn dangerous_links_are_neutralised() {
        let html = md_to_html("[点我](javascript:alert(1))");
        assert!(!html.contains("javascript:"), "{html}");
        let data = md_to_html("![x](data:text/html;base64,PHNjcmlwdD4=)");
        assert!(!data.contains("data:text/html"), "{data}");
        let ok = md_to_html("[ok](https://example.com/a?b=1)");
        assert!(ok.contains("https://example.com/a?b=1"), "{ok}");
        let rel = md_to_html("[rel](./other.md)");
        assert!(rel.contains("./other.md"));
    }

    #[test]
    fn csv_handles_quotes_and_crlf() {
        let rows = csv_parse("a,b\r\n\"x,1\",\"y\"\"z\"\r\n", 100, 20);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0], vec!["a", "b"]);
        assert_eq!(rows[1], vec!["x,1", "y\"z"]);
    }

    #[test]
    fn csv_handles_newline_in_quotes_and_delimiter_detection() {
        let rows = csv_parse("h1,h2\n\"line1\nline2\",v\n", 100, 20);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1][0], "line1\nline2");

        let tsv = csv_parse("a\tb\n1\t2\n", 100, 20);
        assert_eq!(tsv[0], vec!["a", "b"]);

        let semi = csv_parse("a;b\n1;2\n", 100, 20);
        assert_eq!(semi[0], vec!["a", "b"]);
    }

    #[test]
    fn csv_respects_row_cap() {
        let text = (0..50).map(|i| format!("{i}\n")).collect::<String>();
        let rows = csv_parse(&text, 10, 20);
        assert_eq!(rows.len(), 10);
    }

    #[test]
    fn highlight_escapes_everything() {
        let html = highlight("const x = \"<script>alert(1)</script>\";", "js");
        assert!(!html.contains("<script"), "必须转义: {html}");
        assert!(html.contains("&lt;script&gt;"), "{html}");
        // 只应出现我们自己生成的 span 标签
        let opened = html.matches("<span").count();
        let closed = html.matches("</span>").count();
        assert_eq!(opened, closed);
        assert!(html.contains("hl-k"), "关键字要高亮: {html}");
    }

    #[test]
    fn highlight_marks_comments_strings_numbers() {
        let js = highlight("// note\nlet n = 42; // tail\nconst s = 'hi';", "ts");
        assert!(js.contains("hl-c"), "{js}");
        assert!(js.contains("hl-n"), "{js}");
        assert!(js.contains("hl-s"), "{js}");
        let py = highlight("# py comment\ndef f():\n    return 1", "py");
        assert!(py.contains("hl-c") && py.contains("hl-k"), "{py}");
        let sql = highlight("-- sql\nSELECT 1 FROM t", "sql");
        assert!(sql.contains("hl-c") && sql.contains("hl-k"), "{sql}");
        let html = highlight("<div class=\"a\">hi</div>", "html");
        assert!(!html.contains("<div"), "标签必须转义: {html}");
    }

    #[test]
    fn highlight_survives_unbalanced_input() {
        for input in [
            "let s = \"never closed",
            "/* never closed",
            "a",
            "",
            "\u{4e2d}\u{6587} \u{1f600}",
        ] {
            let html = highlight(input, "js");
            assert_eq!(html.matches("<span").count(), html.matches("</span>").count());
        }
    }

    #[test]
    fn highlightable_by_family() {
        assert!(highlightable("ts"));
        assert!(highlightable("py"));
        assert!(highlightable("sql"));
        assert!(highlightable("json"));
        assert!(!highlightable("txt"));
        assert!(!highlightable("")); // 无扩展名 = 纯文本
    }
}
