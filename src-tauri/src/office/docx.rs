use super::*;

const MAX_COLS: usize = 60;
const MAX_ROWS: usize = 500;

struct Docx<'a> {
    pkg: &'a mut Package,
    rels: std::collections::HashMap<String, String>,
    hyperlinks: std::collections::HashMap<String, String>,
    numbering: std::collections::HashMap<(String, usize), (String, bool)>,
    list_counts: std::collections::HashMap<String, usize>,
    notes: Vec<(String, String)>,
    list_count: usize,
}

pub(crate) fn parse(pkg: &mut Package) -> Option<OfficePreview> {
    let root = pkg.xml("word/document.xml")?;
    let rels = relationships(pkg, "word/_rels/document.xml.rels");
    let hyperlinks = pkg
        .text("word/_rels/document.xml.rels")
        .map(|xml| {
            let mut out = std::collections::HashMap::new();
            if let Some(root) = xml::parse(&xml) {
                for rel in descendants_l(&root, "Relationship") {
                    if attr_l(rel, "Type")
                        .is_some_and(|t| t.ends_with("/hyperlink") || t == "hyperlink")
                    {
                        if let (Some(id), Some(target)) = (attr_l(rel, "Id"), attr_l(rel, "Target"))
                        {
                            out.insert(id.to_string(), target.to_string());
                        }
                    }
                }
            }
            out
        })
        .unwrap_or_default();
    let numbering = parse_numbering(pkg);
    let mut doc = Docx {
        pkg,
        rels,
        hyperlinks,
        numbering,
        list_counts: std::collections::HashMap::new(),
        notes: Vec::new(),
        list_count: 0,
    };
    let body = child_l(&root, "body")?;
    let mut html = String::from("<article class=\"office-docx\">");
    let mut headers = Vec::new();
    let mut footers = Vec::new();
    for sect in descendants_l(body, "sectPr") {
        for ref_node in children_l(sect, "headerReference") {
            let Some(id) = attr_l(ref_node, "r:id") else {
                continue;
            };
            let Some(path) = doc.rels.get(id) else {
                continue;
            };
            let path = resolve_part("word/document.xml", path);
            if let Some(part) = render_part(&mut doc, &path) {
                headers.push(part);
            }
        }
        for ref_node in children_l(sect, "footerReference") {
            let Some(id) = attr_l(ref_node, "r:id") else {
                continue;
            };
            let Some(path) = doc.rels.get(id) else {
                continue;
            };
            let path = resolve_part("word/document.xml", path);
            if let Some(part) = render_part(&mut doc, &path) {
                footers.push(part);
            }
        }
    }
    if !headers.is_empty() {
        html.push_str("<header class=\"office-doc-header\">");
        html.push_str(&headers.join(""));
        html.push_str("</header>");
    }
    for (kind, path) in [
        ("footnote", "word/footnotes.xml"),
        ("endnote", "word/endnotes.xml"),
    ] {
        let Some(root) = doc.pkg.xml(path) else {
            continue;
        };
        for note in children_l(&root, kind) {
            if attr_l(note, "w:type").is_some_and(|t| t != "normal") {
                continue;
            }
            let mut content = String::new();
            doc.render_children(note, &mut content);
            let id = attr_l(note, "w:id").unwrap_or("0");
            doc.notes.push((format!("{kind}-{id}"), content));
        }
    }
    doc.render_children(body, &mut html);
    for object in descendants_l(body, "object") {
        if child_l(object, "OLEObject").is_some() {
            doc.warn("文档含嵌入对象，预览显示说明，内容请用系统程序打开");
            html.push_str("<p class=\"office-unsupported\">📎 嵌入对象</p>");
        }
    }
    if !doc.notes.is_empty() {
        html.push_str("<section class=\"office-notes\"><h2>注释</h2><ol>");
        for (idx, (_, note)) in doc.notes.iter().enumerate() {
            html.push_str(&format!("<li id=\"office-note-{idx}\">{note}</li>"));
        }
        html.push_str("</ol></section>");
    }
    if !footers.is_empty() {
        html.push_str("<footer class=\"office-doc-header\">");
        html.push_str(&footers.join(""));
        html.push_str("</footer>");
    }
    html.push_str("</article>");
    let truncated = doc.list_count > MAX_ROWS * 4;
    Some(OfficePreview {
        kind: "docx".into(),
        html,
        sheets: Vec::new(),
        truncated,
        warnings: doc.pkg.warnings.clone(),
    })
}

fn render_part(doc: &mut Docx<'_>, path: &str) -> Option<String> {
    let root = doc.pkg.xml(path)?;
    let mut html = String::new();
    doc.render_children(&root, &mut html);
    Some(html)
}

impl Docx<'_> {
    fn warn(&mut self, message: &str) {
        if !self.pkg.warnings.iter().any(|w| w == message) {
            self.pkg.warnings.push(message.into());
        }
    }

    fn render_children(&mut self, node: &xml::Node, out: &mut String) {
        for content in &node.children {
            let xml::Content::Element(child) = content else {
                continue;
            };
            match local_name(&child.name) {
                "p" => self.render_paragraph(child, out),
                "tbl" => self.render_table(child, out),
                "altChunk" => self.warn("文档含外部内容引用，请用系统程序查看"),
                _ => {}
            }
        }
    }

    fn render_paragraph(&mut self, node: &xml::Node, out: &mut String) {
        self.list_count += 1;
        if self.list_count > MAX_ROWS * 4 {
            self.pkg.truncated = true;
            return;
        }
        let style = child_l(node, "pPr")
            .and_then(|p| child_l(p, "pStyle"))
            .and_then(|s| attr_l(s, "w:val"))
            .unwrap_or_default();
        let heading = (1..=6).find(|level| {
            let s = style.to_ascii_lowercase();
            s.contains(&format!("heading{level}"))
                || s == format!("{level}")
                || style.contains(&format!("标题 {level}"))
                || style == format!("标题{level}")
        });
        let (tag, class) = match heading {
            Some(1) => ("h1", "office-h1"),
            Some(2) => ("h2", "office-h2"),
            Some(3) => ("h3", "office-h3"),
            Some(_) => ("h4", "office-h4"),
            None => ("p", ""),
        };
        let mut inline = String::new();
        self.render_inline_children(node, &mut inline);
        let align = child_l(node, "pPr")
            .and_then(|p| child_l(p, "jc"))
            .and_then(|n| attr_l(n, "w:val"));
        let align_css = match align {
            Some("center") => ";text-align:center",
            Some("right") => ";text-align:right",
            Some("both") => ";text-align:justify",
            _ => "",
        };
        let num = child_l(node, "pPr").and_then(|p| child_l(p, "numPr"));
        if let Some(num) = num {
            let level = child_l(num, "ilvl")
                .and_then(|n| attr_l(n, "w:val"))
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(0);
            let num_id = child_l(num, "numId")
                .and_then(|n| attr_l(n, "w:val"))
                .unwrap_or("0");
            let count = {
                let entry = self.list_counts.entry(num_id.to_string()).or_default();
                *entry += 1;
                *entry
            };
            let (label, ordered) = self.list_label(num_id, level, count);
            let ordered_tag = if ordered { "ol" } else { "ul" };
            out.push_str(&format!("<div class=\"office-list\"><span class=\"office-list-label\">{}</span><{ordered_tag} class=\"office-list-body\"><li style=\"margin-left:{}em{align_css}\">{inline}</li></{ordered_tag}></div>", escape(&label), level * 2));
        } else {
            out.push_str(&format!(
                "<{tag} class=\"{class}\" style=\"margin:0 0 .7em{align_css}\">{inline}</{tag}>"
            ));
        }
        for br in children_l(node, "r") {
            if descendants_l(br, "br")
                .iter()
                .any(|n| attr_l(n, "w:type") == Some("page"))
            {
                out.push_str("<hr class=\"office-page-break\">");
            }
        }
    }

    fn list_label(&self, num_id: &str, level: usize, count: usize) -> (String, bool) {
        let (mut label, ordered) = self
            .numbering
            .get(&(num_id.to_string(), level))
            .cloned()
            .unwrap_or_else(|| ("•".into(), false));
        if label.contains('%') {
            label = label.replace(&format!("%{}", level + 1), &count.to_string());
        }
        (label, ordered)
    }

    fn render_inline_children(&mut self, node: &xml::Node, out: &mut String) {
        for content in &node.children {
            let xml::Content::Element(child) = content else {
                continue;
            };
            match local_name(&child.name) {
                "r" => self.render_run(child, out),
                "hyperlink" => {
                    let label = text(child);
                    let rid = attr_l(child, "r:id").or_else(|| attr_l(child, "id"));
                    let anchor = attr_l(child, "w:anchor");
                    let body = self.render_inline(child);
                    let href = rid
                        .and_then(|id| self.hyperlinks.get(id))
                        .map(String::as_str)
                        .or(anchor);
                    match href.and_then(safe_href) {
                        Some(href) => out.push_str(&format!("<a class=\"office-link\" href=\"{href}\" target=\"_blank\" rel=\"noopener noreferrer\">{body}</a>")),
                        None => out.push_str(&body),
                    }
                    if label.is_empty() && body.is_empty() { /* 空链接不占位 */ }
                }
                "fldSimple" => {
                    let instr = attr_l(child, "w:instr").unwrap_or_default();
                    let body = self.render_inline(child);
                    if let Some(url) = instr
                        .strip_prefix(" HYPERLINK \"")
                        .and_then(|s| s.split_once('"').map(|(u, _)| u))
                    {
                        if let Some(href) = safe_href(url) {
                            out.push_str(&format!("<a class=\"office-link\" href=\"{href}\" target=\"_blank\" rel=\"noopener noreferrer\">{body}</a>"));
                        } else {
                            out.push_str(&body);
                        }
                    } else {
                        out.push_str(&body);
                    }
                }
                "bookmarkStart" => {
                    if let Some(name) = attr_l(child, "w:name") {
                        out.push_str(&format!("<span id=\"{}\"></span>", escape(name)));
                    }
                }
                "ins" | "smartTag" | "sdtContent" | "txbxContent" => {
                    self.render_inline_children(child, out)
                }
                _ => {}
            }
        }
    }

    fn render_inline(&mut self, node: &xml::Node) -> String {
        let mut out = String::new();
        self.render_inline_children(node, &mut out);
        out
    }

    fn render_run(&mut self, node: &xml::Node, out: &mut String) {
        let props = child_l(node, "rPr");
        let mut classes = Vec::new();
        let mut styles = Vec::new();
        if let Some(props) = props {
            if child_l(props, "b").is_some() {
                classes.push("office-bold");
            }
            if child_l(props, "i").is_some() {
                classes.push("office-italic");
            }
            if child_l(props, "strike").is_some() || child_l(props, "dstrike").is_some() {
                classes.push("office-strike");
            }
            if child_l(props, "u").is_some() {
                classes.push("office-underline");
            }
            if let Some(color) = child_l(props, "color")
                .and_then(|n| attr_l(n, "w:val"))
                .filter(|v| *v != "auto")
            {
                if color.chars().all(|c| c.is_ascii_hexdigit()) && color.len() == 6 {
                    styles.push(format!("color:#{color}"));
                }
            }
            if let Some(size) = child_l(props, "sz")
                .and_then(|n| attr_l(n, "w:val"))
                .and_then(|s| s.parse::<f64>().ok())
            {
                styles.push(format!("font-size:{}em", size / 24.0));
            }
            if let Some(shade) = child_l(props, "shd")
                .and_then(|n| attr_l(n, "w:fill"))
                .filter(|v| *v != "auto")
            {
                if shade.chars().all(|c| c.is_ascii_hexdigit()) && shade.len() == 6 {
                    styles.push(format!("background-color:#{shade}"));
                }
            }
        }
        let class = if classes.is_empty() {
            String::new()
        } else {
            format!(" class=\"{}\"", classes.join(" "))
        };
        let style = if styles.is_empty() {
            String::new()
        } else {
            format!(" style=\"{}\"", styles.join(";"))
        };
        out.push_str(&format!("<span{class}{style}>"));
        for content in &node.children {
            let xml::Content::Element(child) = content else {
                continue;
            };
            match local_name(&child.name) {
                "t" | "delText" => out.push_str(&escape(&text(child))),
                "tab" => out.push_str("<span class=\"office-tab\">\t</span>"),
                "br" | "cr" => out.push_str("<br>"),
                "noBreakHyphen" => out.push('‑'),
                "softHyphen" => out.push('\u{ad}'),
                "sym" => {
                    if let Some(code) = attr_l(child, "w:char")
                        .and_then(|s| u32::from_str_radix(s.trim_start_matches("F0"), 16).ok())
                        .and_then(char::from_u32)
                    {
                        out.push(code);
                    }
                }
                "drawing" | "pict" => self.render_drawing(child, out),
                "footnoteReference" => {
                    if let Some(id) = attr_l(child, "w:id") {
                        let Some(number) = id.parse::<usize>().ok() else {
                            continue;
                        };
                        let idx = self
                            .notes
                            .iter()
                            .position(|(key, _)| key == &format!("footnote-{number}"))
                            .unwrap_or(0);
                        out.push_str(&format!("<sup class=\"office-note-ref\"><a href=\"#office-note-{idx}\">{}</a></sup>", escape(id)));
                    }
                }
                "endnoteReference" => {
                    if let Some(id) = attr_l(child, "w:id") {
                        out.push_str(&format!(
                            "<sup class=\"office-note-ref\">[{}]</sup>",
                            escape(id)
                        ));
                    }
                }
                "instrText" | "fldChar" | "lastRenderedPageBreak" => {}
                _ => {}
            }
        }
        out.push_str("</span>");
    }

    fn render_drawing(&mut self, node: &xml::Node, out: &mut String) {
        for blip in descendants_l(node, "blip") {
            let rid = attr_l(blip, "r:embed").or_else(|| attr_l(blip, "r:link"));
            let Some(src) = rid.and_then(|id| self.rels.get(id)).and_then(|path| {
                let full = resolve_part("word/document.xml", path);
                self.pkg.image(&full)
            }) else {
                continue;
            };
            let doc_pr = descendants_l(node, "docPr").into_iter().next();
            let alt = doc_pr
                .and_then(|n| attr_l(n, "descr").or_else(|| attr_l(n, "name")))
                .unwrap_or("文档图片");
            let size = descendants_l(node, "extent")
                .into_iter()
                .next()
                .and_then(|n| {
                    let cx = attr_l(n, "cx")?.parse::<f64>().ok()?;
                    let cy = attr_l(n, "cy")?.parse::<f64>().ok()?;
                    Some((cx, cy))
                });
            let ratio = size
                .map(|(cx, cy)| format!(";aspect-ratio:{}/{}", cx.max(1.0), cy.max(1.0)))
                .unwrap_or_default();
            out.push_str(&format!("<img class=\"office-image\" src=\"{src}\" alt=\"{}\" style=\"max-width:100%;height:auto{ratio}\">", escape(alt)));
        }
        for chart in descendants_l(node, "chart") {
            if attr_l(chart, "r:id").is_some() {
                self.warn("文档含图表，预览显示位置，图表数据请用系统程序查看");
                out.push_str("<span class=\"office-unsupported\">📊 图表</span>");
            }
        }
    }

    fn render_table(&mut self, node: &xml::Node, out: &mut String) {
        let rows: Vec<_> = children_l(node, "tr").take(MAX_ROWS).collect();
        if children_l(node, "tr").count() > MAX_ROWS {
            self.pkg.truncated = true;
        }
        let mut grid: Vec<Vec<Option<Cell>>> = Vec::new();
        let mut vertical = vec![vec![false; MAX_COLS]; rows.len()];
        for (ri, row) in rows.iter().enumerate() {
            let mut cells = Vec::new();
            let mut col = 0;
            for tc in children_l(row, "tc").take(MAX_COLS) {
                let props = child_l(tc, "tcPr");
                let colspan = props
                    .and_then(|p| child_l(p, "gridSpan"))
                    .and_then(|n| attr_l(n, "w:val"))
                    .and_then(|s| s.parse::<usize>().ok())
                    .unwrap_or(1)
                    .clamp(1, MAX_COLS);
                let vmerge = props.and_then(|p| child_l(p, "vMerge"));
                let mut html = String::new();
                self.render_children(tc, &mut html);
                let shade = props
                    .and_then(|p| child_l(p, "shd"))
                    .and_then(|n| attr_l(n, "w:fill"))
                    .filter(|v| *v != "auto")
                    .filter(|v| v.len() == 6 && v.chars().all(|c| c.is_ascii_hexdigit()))
                    .map(|v| format!("background:#{v};"))
                    .unwrap_or_default();
                let cell = Cell {
                    html: format!("<div style=\"{shade}\">{html}</div>"),
                    colspan,
                    rowspan: 1,
                };
                cells.push((
                    col,
                    vmerge.is_some(),
                    attr_l(vmerge.unwrap_or(&xml::Node::default()), "w:val") == Some("restart"),
                    cell,
                ));
                col += colspan;
            }
            let width = cells
                .iter()
                .map(|(col, _, _, c)| col + c.colspan)
                .max()
                .unwrap_or(0)
                .min(MAX_COLS);
            while grid.len() <= ri {
                grid.push(vec![None; width]);
            }
            if grid[ri].len() < width {
                grid[ri].resize(width, None);
            }
            for (start, continuing, restart, cell) in cells {
                let mut col = start;
                while col < width && (grid[ri][col].is_some() || vertical[ri][col]) {
                    col += 1;
                }
                if col >= width {
                    break;
                }
                if continuing && !restart {
                    continue;
                }
                let mut rowspan = 1;
                if restart {
                    for next in ri + 1..rows.len().min(ri + 100) {
                        let mut scan_col = 0;
                        let mut cont = false;
                        for tc in children_l(rows[next], "tc") {
                            let span = child_l(tc, "tcPr")
                                .and_then(|p| child_l(p, "gridSpan"))
                                .and_then(|n| attr_l(n, "w:val"))
                                .and_then(|s| s.parse::<usize>().ok())
                                .unwrap_or(1);
                            if scan_col == col
                                && child_l(tc, "tcPr")
                                    .and_then(|p| child_l(p, "vMerge"))
                                    .is_some_and(|n| attr_l(n, "w:val") != Some("restart"))
                            {
                                cont = true;
                            }
                            scan_col += span;
                            if scan_col > col {
                                break;
                            }
                        }
                        if cont {
                            rowspan += 1;
                        } else {
                            break;
                        }
                    }
                    for next in ri..ri + rowspan {
                        for c in col..(col + cell.colspan).min(MAX_COLS) {
                            vertical[next][c] = true;
                        }
                    }
                }
                for c in col..(col + cell.colspan).min(width) {
                    grid[ri][c] = Some(Cell {
                        html: String::new(),
                        colspan: 1,
                        rowspan: 0,
                    });
                }
                grid[ri][col] = Some(Cell { rowspan, ..cell });
            }
        }
        out.push_str("<div class=\"office-table-wrap\"><table class=\"office-table\"><tbody>");
        for row in grid {
            out.push_str("<tr>");
            for cell in row.into_iter().flatten() {
                if cell.rowspan == 0 {
                    continue;
                }
                out.push_str(&format!(
                    "<td colspan=\"{}\" rowspan=\"{}\">{}</td>",
                    cell.colspan, cell.rowspan, cell.html
                ));
            }
            out.push_str("</tr>");
        }
        out.push_str("</tbody></table></div>");
    }
}

#[derive(Clone)]
struct Cell {
    html: String,
    colspan: usize,
    rowspan: usize,
}

fn local_name(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

fn attr_l<'a>(node: &'a xml::Node, key: &'a str) -> Option<&'a str> {
    node.attrs
        .iter()
        .find(|(k, _)| local_name(k) == local_name(key))
        .map(|(_, v)| v.as_str())
}

fn child_l<'a>(node: &'a xml::Node, name: &'a str) -> Option<&'a xml::Node> {
    node.children.iter().find_map(|c| match c {
        xml::Content::Element(n) if local_name(&n.name) == local_name(name) => Some(n),
        _ => None,
    })
}

fn children_l<'a>(
    node: &'a xml::Node,
    name: &'a str,
) -> impl Iterator<Item = &'a xml::Node> + use<'a> {
    node.children.iter().filter_map(move |c| match c {
        xml::Content::Element(n) if local_name(&n.name) == local_name(name) => Some(n),
        _ => None,
    })
}

fn descendants_l<'a>(node: &'a xml::Node, name: &'a str) -> Vec<&'a xml::Node> {
    let mut out = Vec::new();
    let mut stack = vec![node];
    while let Some(n) = stack.pop() {
        if local_name(&n.name) == local_name(name) {
            out.push(n);
        }
        stack.extend(n.children.iter().filter_map(|c| match c {
            xml::Content::Element(e) => Some(e),
            _ => None,
        }));
    }
    out
}

fn parse_numbering(
    pkg: &mut Package,
) -> std::collections::HashMap<(String, usize), (String, bool)> {
    let mut out = std::collections::HashMap::new();
    let Some(root) = pkg.xml("word/numbering.xml") else {
        return out;
    };
    let mut abstracts = std::collections::HashMap::new();
    for abstract_num in children_l(&root, "abstractNum") {
        let Some(id) = attr_l(abstract_num, "w:abstractNumId") else {
            continue;
        };
        for level in children_l(abstract_num, "lvl") {
            let index = attr_l(level, "w:ilvl")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(0);
            let format = child_l(level, "numFmt")
                .and_then(|n| attr_l(n, "w:val"))
                .unwrap_or("bullet");
            let text = child_l(level, "lvlText")
                .and_then(|n| attr_l(n, "w:val"))
                .unwrap_or("•")
                .to_string();
            let ordered = !matches!(format, "bullet" | "none");
            abstracts.insert((id.to_string(), index), (text, ordered));
        }
    }
    for num in children_l(&root, "num") {
        let Some(id) = attr_l(num, "w:numId") else {
            continue;
        };
        let Some(abstract_id) = child_l(num, "abstractNumId").and_then(|n| attr_l(n, "w:val"))
        else {
            continue;
        };
        for level in 0..9 {
            if let Some(label) = abstracts.get(&(abstract_id.to_string(), level)) {
                out.insert((id.to_string(), level), label.clone());
            }
        }
    }
    out
}
