//! OOXML 工作簿只读富预览。所有文档文本在写入 HTML 前转义，关系目标按 OPC
//! 路径规则解析；外链只通过 office::safe_href 白名单，图片只接受 pkg.image。

use super::*;
use std::collections::{HashMap, HashSet};

const MAX_SHEETS: usize = 20;
const MAX_ROWS: usize = 500;
const MAX_COLS: usize = 60;
const MAX_SHARED_STRINGS: usize = 100_000;
const MAX_IMAGES_PER_SHEET: usize = 100;

#[derive(Clone, Debug)]
struct Relationship {
    target: String,
    external: bool,
    kind: String,
}

type Relationships = HashMap<String, Relationship>;

#[derive(Clone, Copy, Debug, Default)]
struct Alignment {
    horizontal: Option<&'static str>,
    vertical: Option<&'static str>,
    wrap: bool,
    rotation: Option<u16>,
    indent: Option<u16>,
}

#[derive(Clone, Debug, Default)]
struct CellStyle {
    font: usize,
    fill: usize,
    border: usize,
    num_fmt: u32,
    alignment: Alignment,
}

#[derive(Clone, Debug, Default)]
struct Styles {
    fonts: Vec<Font>,
    fills: Vec<Fill>,
    borders: Vec<Border>,
    xfs: Vec<CellStyle>,
    formats: HashMap<u32, String>,
}

#[derive(Clone, Debug, Default)]
struct Font {
    name: Option<String>,
    size: Option<f64>,
    bold: bool,
    italic: bool,
    underline: Option<&'static str>,
    strike: bool,
    color: Option<String>,
}

#[derive(Clone, Debug, Default)]
struct Fill {
    foreground: Option<String>,
    pattern: Option<String>,
}

#[derive(Clone, Debug, Default)]
struct BorderSide {
    style: Option<&'static str>,
    color: Option<String>,
}

#[derive(Clone, Debug, Default)]
struct Border {
    left: BorderSide,
    right: BorderSide,
    top: BorderSide,
    bottom: BorderSide,
}

#[derive(Clone, Debug)]
struct RichText {
    text: String,
    font: Font,
}

#[derive(Clone, Debug)]
struct SharedString {
    text: String,
    html: String,
}

#[derive(Clone, Debug)]
struct Cell {
    value: String,
    formula: Option<String>,
    cached: bool,
    style: CellStyle,
    /// 共享字符串/inlineStr 已按 runs 渲染为安全 HTML。
    rich_html: Option<String>,
    numeric: bool,
}

#[derive(Clone, Debug)]
struct Row {
    height: Option<f64>,
    hidden: bool,
}

#[derive(Clone, Debug)]
struct Merge {
    row: usize,
    col: usize,
    row_span: usize,
    col_span: usize,
}

#[derive(Clone, Debug)]
struct Hyperlink {
    href: String,
    display: Option<String>,
}

#[derive(Clone, Copy, Debug)]
struct Point {
    row: usize,
    col: usize,
}

fn local_name(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

fn attr_local<'a>(node: &'a xml::Node, key: &str) -> Option<&'a str> {
    node.attrs
        .iter()
        .find(|(k, _)| local_name(k) == key)
        .map(|(_, v)| v.as_str())
}

fn child_local<'a>(node: &'a xml::Node, name: &str) -> Option<&'a xml::Node> {
    node.children.iter().find_map(|c| match c {
        xml::Content::Element(n) if local_name(&n.name) == name => Some(n),
        _ => None,
    })
}

fn children_local<'a>(node: &'a xml::Node, name: &'a str) -> impl Iterator<Item = &'a xml::Node> {
    node.children.iter().filter_map(move |c| match c {
        xml::Content::Element(n) if local_name(&n.name) == name => Some(n),
        _ => None,
    })
}

fn descendants_local<'a>(node: &'a xml::Node, name: &'a str) -> Vec<&'a xml::Node> {
    let mut out = Vec::new();
    let mut stack = vec![node];
    while let Some(n) = stack.pop() {
        if local_name(&n.name) == name {
            out.push(n);
        }
        stack.extend(n.children.iter().filter_map(|c| match c {
            xml::Content::Element(e) => Some(e),
            _ => None,
        }));
    }
    out
}

fn number_attr(node: &xml::Node, key: &str) -> Option<f64> {
    attr_local(node, key)
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite())
}

fn parse_usize(value: &str) -> Option<usize> {
    value.trim().parse().ok()
}

fn column_index(label: &str) -> Option<usize> {
    let mut n = 0usize;
    for b in label.bytes() {
        if !b.is_ascii_alphabetic() {
            return None;
        }
        n = n
            .saturating_mul(26)
            .saturating_add((b.to_ascii_uppercase() - b'A') as usize + 1);
    }
    (n > 0).then_some(n)
}

fn cell_position(reference: &str) -> Option<(usize, usize)> {
    let reference = reference.trim();
    let digits = reference.bytes().position(|b| b.is_ascii_digit())?;
    let row = parse_usize(&reference[digits..])?;
    let col = column_index(&reference[..digits])?;
    (row > 0 && col > 0).then_some((row, col))
}

/// A1:D10（也接受 A1），坐标均从 1 开始；不合法范围返回 None。
fn cell_range(reference: &str) -> Option<(Point, Point)> {
    let (start, end) = reference.split_once(':').unwrap_or((reference, reference));
    let (r1, c1) = cell_position(start)?;
    let (r2, c2) = cell_position(end)?;
    Some((
        Point { row: r1, col: c1 },
        Point {
            row: r1.max(r2),
            col: c1.max(c2),
        },
    ))
}

fn rels_path(part: &str) -> String {
    let (dir, file) = part.rsplit_once('/').unwrap_or(("", part));
    if dir.is_empty() {
        format!("_rels/{file}.rels")
    } else {
        format!("{dir}/_rels/{file}.rels")
    }
}

fn read_relationships(pkg: &mut Package, part: &str) -> Relationships {
    let mut out = Relationships::new();
    let Some(root) = pkg.xml(&rels_path(part)) else {
        return out;
    };
    for rel in descendants_local(&root, "Relationship") {
        let (Some(id), Some(target)) = (attr_local(rel, "Id"), attr_local(rel, "Target")) else {
            continue;
        };
        out.insert(
            id.to_string(),
            Relationship {
                target: target.replace("%20", " "),
                external: attr_local(rel, "TargetMode") == Some("External"),
                kind: attr_local(rel, "Type")
                    .unwrap_or_default()
                    .rsplit('/')
                    .next()
                    .unwrap_or_default()
                    .to_string(),
            },
        );
    }
    out
}

fn related_part(part: &str, rel: &Relationship) -> Option<String> {
    (!rel.external).then(|| resolve_part(part, &rel.target))
}

fn warn_once(warnings: &mut Vec<String>, message: &str) {
    if !warnings.iter().any(|w| w == message) {
        warnings.push(message.to_string());
    }
}

fn parse_color(node: Option<&xml::Node>) -> Option<String> {
    let node = node?;
    if let Some(rgb) = attr_local(node, "rgb") {
        let rgb = rgb.trim_start_matches('#');
        if rgb.len() == 6 && rgb.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Some(format!("#{}", rgb.to_ascii_lowercase()));
        }
        if rgb.len() == 8 && rgb.bytes().all(|b| b.is_ascii_hexdigit()) {
            // Excel ARGB 的 alpha 在预览中不重要，避免透明色导致内容消失。
            return Some(format!("#{}", rgb[2..].to_ascii_lowercase()));
        }
    }
    if let Some(indexed) = attr_local(node, "indexed").and_then(|v| v.parse::<usize>().ok()) {
        const COLORS: [&str; 16] = [
            "#000000", "#ffffff", "#ff0000", "#00ff00", "#0000ff", "#ffff00", "#ff00ff", "#00ffff",
            "#000000", "#ffffff", "#ff0000", "#00ff00", "#0000ff", "#ffff00", "#ff00ff", "#00ffff",
        ];
        if let Some(color) = COLORS.get(indexed) {
            return Some((*color).to_string());
        }
    }
    if let Some(theme) = attr_local(node, "theme").and_then(|v| v.parse::<usize>().ok()) {
        // OOXML 默认 Office 主题色。自定义主题仅近似显示，绝不把原始属性当 CSS。
        const THEME: [&str; 12] = [
            "#ffffff", "#000000", "#e7e6e6", "#44546a", "#4472c4", "#ed7d31", "#a5a5a5", "#ffc000",
            "#5b9bd5", "#70ad47", "#0563c1", "#954f72",
        ];
        if let Some(color) = THEME.get(theme) {
            return Some((*color).to_string());
        }
    }
    None
}

fn parse_font(node: Option<&xml::Node>) -> Font {
    let Some(node) = node else {
        return Font::default();
    };
    Font {
        name: child_local(node, "name")
            .and_then(|n| attr_local(n, "val"))
            .map(str::to_string),
        size: child_local(node, "sz")
            .and_then(|n| number_attr(n, "val"))
            .filter(|v| *v > 0.0 && *v <= 200.0),
        bold: child_local(node, "b").is_some(),
        italic: child_local(node, "i").is_some(),
        underline: child_local(node, "u").map(|n| match attr_local(n, "val").unwrap_or("single") {
            "double" => "double",
            "singleAccounting" => "single",
            "doubleAccounting" => "double",
            _ => "single",
        }),
        strike: child_local(node, "strike").is_some(),
        color: child_local(node, "color").and_then(|n| parse_color(Some(n))),
    }
}

fn border_side(node: Option<&xml::Node>) -> BorderSide {
    let Some(node) = node else {
        return BorderSide::default();
    };
    let style = attr_local(node, "style").and_then(|style| match style {
        "thin" => Some("1px solid"),
        "medium" => Some("2px solid"),
        "thick" => Some("3px solid"),
        "dashed" => Some("1px dashed"),
        "mediumDashed" => Some("2px dashed"),
        "dotted" => Some("1px dotted"),
        "double" => Some("3px double"),
        "hair" => Some("1px dotted"),
        "mediumDotted" => Some("2px dotted"),
        "dashDot" => Some("1px dashed"),
        "dashDotDot" => Some("1px dotted"),
        "mediumDashDot" => Some("2px dashed"),
        "mediumDashDotDot" => Some("2px dotted"),
        "slantDashDot" => Some("2px dashed"),
        _ => None,
    });
    BorderSide {
        style,
        color: child_local(node, "color").and_then(|n| parse_color(Some(n))),
    }
}

fn parse_alignment(node: Option<&xml::Node>) -> Alignment {
    let Some(node) = node else {
        return Alignment::default();
    };
    Alignment {
        horizontal: attr_local(node, "horizontal").and_then(|v| match v {
            "left" => Some("left"),
            "center" => Some("center"),
            "right" => Some("right"),
            "fill" => Some("left"),
            "justify" => Some("justify"),
            "centerContinuous" => Some("center"),
            "distributed" => Some("justify"),
            _ => None,
        }),
        vertical: attr_local(node, "vertical").and_then(|v| match v {
            "top" => Some("top"),
            "center" => Some("middle"),
            "bottom" => Some("bottom"),
            "justify" => Some("middle"),
            "distributed" => Some("middle"),
            _ => None,
        }),
        wrap: attr_local(node, "wrapText").is_some_and(|v| matches!(v, "1" | "true")),
        rotation: attr_local(node, "textRotation")
            .and_then(|v| v.parse().ok())
            .filter(|v| *v <= 180),
        indent: attr_local(node, "indent")
            .and_then(|v| v.parse().ok())
            .filter(|v| *v <= 50),
    }
}

fn parse_styles(pkg: &mut Package, workbook_rels: &Relationships) -> Styles {
    let path = workbook_rels
        .values()
        .find(|r| r.kind == "styles")
        .and_then(|r| related_part("xl/workbook.xml", r))
        .unwrap_or_else(|| "xl/styles.xml".to_string());
    let mut styles = Styles::default();
    let Some(root) = pkg.xml(&path) else {
        return styles;
    };
    if let Some(formats) = child_local(&root, "numFmts") {
        for fmt in children_local(formats, "numFmt") {
            if let (Some(id), Some(code)) =
                (number_attr(fmt, "numFmtId"), attr_local(fmt, "formatCode"))
            {
                if code.chars().count() <= 256 {
                    styles.formats.insert(id as u32, code.to_string());
                }
            }
        }
    }
    if let Some(fonts) = child_local(&root, "fonts") {
        styles.fonts = children_local(fonts, "font")
            .map(|n| parse_font(Some(n)))
            .collect();
    }
    if let Some(fills) = child_local(&root, "fills") {
        styles.fills = children_local(fills, "fill")
            .map(|fill| {
                let pattern = child_local(fill, "patternFill")
                    .map(|n| attr_local(n, "patternType").unwrap_or("none").to_string());
                Fill {
                    foreground: child_local(fill, "patternFill")
                        .and_then(|n| child_local(n, "fgColor"))
                        .and_then(|n| parse_color(Some(n))),
                    pattern,
                }
            })
            .collect();
    }
    if let Some(borders) = child_local(&root, "borders") {
        styles.borders = children_local(borders, "border")
            .map(|border| Border {
                left: border_side(child_local(border, "left")),
                right: border_side(child_local(border, "right")),
                top: border_side(child_local(border, "top")),
                bottom: border_side(child_local(border, "bottom")),
            })
            .collect();
    }
    if let Some(xfs) = child_local(&root, "cellXfs") {
        styles.xfs = children_local(xfs, "xf")
            .map(|xf| CellStyle {
                font: number_attr(xf, "fontId").unwrap_or(0.0) as usize,
                fill: number_attr(xf, "fillId").unwrap_or(0.0) as usize,
                border: number_attr(xf, "borderId").unwrap_or(0.0) as usize,
                num_fmt: number_attr(xf, "numFmtId").unwrap_or(0.0) as u32,
                alignment: parse_alignment(child_local(xf, "alignment")),
            })
            .collect();
    }
    styles
}

impl Styles {
    fn style(&self, index: usize) -> CellStyle {
        self.xfs.get(index).cloned().unwrap_or_default()
    }

    fn font(&self, style: &CellStyle) -> Font {
        self.fonts.get(style.font).cloned().unwrap_or_default()
    }
}

fn rich_runs(node: &xml::Node) -> Vec<RichText> {
    let mut out = Vec::new();
    let run_nodes = children_local(node, "r").collect::<Vec<_>>();
    if run_nodes.is_empty() {
        if let Some(t) = child_local(node, "t") {
            out.push(RichText {
                text: text(t),
                font: Font::default(),
            });
        }
    } else {
        for run in run_nodes {
            if let Some(t) = child_local(run, "t") {
                out.push(RichText {
                    text: text(t),
                    font: parse_font(child_local(run, "rPr")),
                });
            }
        }
    }
    out
}

fn push_font_css(css: &mut String, font: &Font) {
    if font.bold {
        css.push_str("font-weight:bold;");
    }
    if font.italic {
        css.push_str("font-style:italic;");
    }
    if let Some(name) = &font.name {
        // 属性值整体转义；名称只影响字体回退，不参与 URL 或脚本执行。
        let name = css_font_name(name);
        if !name.is_empty() {
            css.push_str(&format!("font-family:\"{}\";", escape(&name)));
        }
    }
    if let Some(size) = font.size {
        css.push_str(&format!("font-size:{size:.2}pt;"));
    }
    if let Some(underline) = font.underline {
        css.push_str("text-decoration-line:underline;");
        if underline == "double" {
            css.push_str("text-decoration-style:double;");
        }
    }
    if font.strike {
        css.push_str(if font.underline.is_some() {
            "text-decoration-line:underline line-through;"
        } else {
            "text-decoration-line:line-through;"
        });
    }
    if let Some(color) = &font.color {
        css.push_str(&format!("color:{color};"));
    }
}

fn css_font_name(name: &str) -> String {
    // 字体名只允许名称字符，避免文档借 CSS 字符串注入 url()/额外声明。
    name.chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'))
        .collect()
}

fn render_rich(node: &xml::Node, styles: &Styles, style: &CellStyle) -> String {
    let mut out = String::new();
    for run in rich_runs(node) {
        let mut css = String::new();
        push_font_css(&mut css, &run.font);
        if css.is_empty() {
            out.push_str(&escape(&run.text));
        } else {
            out.push_str(&format!(
                "<span style=\"{}\">{}</span>",
                escape(&css),
                escape(&run.text)
            ));
        }
    }
    // 保留空共享字符串单元格，同时让继承样式的粗斜体等在 runs 缺失时仍由 td 承担。
    if out.is_empty() && !styles.font(style).bold && !styles.font(style).italic {
        out.push_str("&nbsp;");
    }
    out
}

fn push_border(css: &mut String, side: &str, border: &BorderSide) {
    if let Some(style) = border.style {
        let color = border.color.as_deref().unwrap_or("#808080");
        css.push_str(&format!("border-{side}:{style} {color};"));
    }
}

fn cell_css(styles: &Styles, style: &CellStyle, numeric: bool) -> String {
    let mut css = String::new();
    push_font_css(&mut css, &styles.font(style));
    if let Some(fill) = styles.fills.get(style.fill) {
        if matches!(fill.pattern.as_deref(), Some("solid")) {
            if let Some(color) = &fill.foreground {
                css.push_str(&format!("background-color:{color};"));
            }
        }
    }
    if let Some(border) = styles.borders.get(style.border) {
        push_border(&mut css, "left", &border.left);
        push_border(&mut css, "right", &border.right);
        push_border(&mut css, "top", &border.top);
        push_border(&mut css, "bottom", &border.bottom);
    }
    let align = style.alignment;
    css.push_str(&format!(
        "text-align:{};",
        align
            .horizontal
            .unwrap_or(if numeric { "right" } else { "left" })
    ));
    css.push_str(&format!(
        "vertical-align:{};",
        align.vertical.unwrap_or("bottom")
    ));
    css.push_str(if align.wrap {
        "white-space:pre-wrap;"
    } else {
        "white-space:pre;"
    });
    if let Some(indent) = align.indent {
        css.push_str(&format!("padding-left:{}px;", 4 + indent * 8));
    }
    if let Some(rotation) = align.rotation {
        if rotation > 0 && rotation <= 180 {
            css.push_str(&format!(
                "writing-mode:vertical-rl;transform:rotate({}deg);",
                if rotation > 90 {
                    180 - rotation
                } else {
                    rotation
                }
            ));
        }
    }
    css
}

fn builtin_format(id: u32) -> Option<&'static str> {
    Some(match id {
        0 => "General",
        1 => "0",
        2 => "0.00",
        3 => "#,##0",
        4 => "#,##0.00",
        5 => "\"$\"#,##0_);(\"$\"#,##0)",
        6 => "\"$\"#,##0_);[Red](\"$\"#,##0)",
        7 => "\"¥\"#,##0.00_);(\"¥\"#,##0.00)",
        8 => "\"¥\"#,##0.00_);[Red](\"¥\"#,##0.00)",
        9 => "0%",
        10 => "0.00%",
        11 => "0.00E+00",
        12 => "# ?/?",
        13 => "# ??/??",
        14 => "mm-dd-yy",
        15 => "d-mmm-yy",
        16 => "d-mmm",
        17 => "mmm-yy",
        18 => "h:mm AM/PM",
        19 => "h:mm:ss AM/PM",
        20 => "h:mm",
        21 => "h:mm:ss",
        22 => "m/d/yy h:mm",
        37 => "#,##0 ;(#,##0)",
        38 => "#,##0 ;[Red](#,##0)",
        39 => "#,##0.00;(#,##0.00)",
        40 => "#,##0.00;[Red](##,##0.00)",
        45 => "mm:ss",
        46 => "[h]:mm:ss",
        47 => "mmss.0",
        48 => "##0.0E+0",
        49 => "@",
        _ => return None,
    })
}

fn format_code<'a>(styles: &'a Styles, id: u32) -> &'a str {
    styles
        .formats
        .get(&id)
        .map(String::as_str)
        .or_else(|| builtin_format(id))
        .unwrap_or("General")
}

fn unquoted_format(code: &str) -> String {
    let mut out = String::new();
    let mut quoted = false;
    let mut escaped = false;
    for ch in code.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
            continue;
        }
        if ch == '"' {
            quoted = !quoted;
            continue;
        }
        if !quoted {
            out.push(ch);
        }
    }
    out
}

fn is_date_format(code: &str) -> bool {
    let stripped = unquoted_format(code).to_ascii_lowercase();
    let significant = stripped
        .chars()
        .filter(|c| {
            !matches!(
                c,
                '[' | ']' | '$' | '+' | '-' | '/' | '(' | ')' | ' ' | '#' | '0' | '?' | '.'
            )
        })
        .collect::<String>();
    significant.contains('y')
        || significant.contains('d')
        || significant.contains('h')
        || significant.contains('s')
        || (significant.contains('m') && !significant.contains('e'))
}

fn split_sections(code: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut quoted = false;
    let mut escaped = false;
    for (i, ch) in code.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
            continue;
        }
        if ch == '"' {
            quoted = !quoted;
        }
        if ch == ';' && !quoted {
            out.push(&code[start..i]);
            start = i + 1;
        }
    }
    out.push(&code[start..]);
    out
}

fn select_section<'a>(code: &'a str, value: f64) -> (&'a str, bool) {
    let sections = split_sections(code);
    if sections.len() == 1 {
        return (sections[0], false);
    }
    if value < 0.0 {
        (sections.get(1).copied().unwrap_or(sections[0]), true)
    } else if value == 0.0 && sections.get(2).is_some() {
        (sections[2], false)
    } else {
        (sections[0], false)
    }
}

fn strip_format_noise(section: &str) -> String {
    let mut out = String::new();
    let mut chars = section.chars().peekable();
    let mut quoted = false;
    while let Some(ch) = chars.next() {
        if ch == '"' {
            quoted = !quoted;
            continue;
        }
        if quoted {
            out.push(ch);
            continue;
        }
        if ch == '\\' {
            if let Some(next) = chars.next() {
                out.push(next);
            }
            continue;
        }
        if ch == '[' {
            let mut bracket = String::new();
            for next in chars.by_ref() {
                if next == ']' {
                    break;
                }
                bracket.push(next);
            }
            // 保留 elapsed-time 占位符；去掉条件、颜色、货币 locale、单位等。
            if matches!(
                bracket.to_ascii_lowercase().as_str(),
                "h" | "hh" | "m" | "mm" | "s" | "ss"
            ) {
                out.push('[');
                out.push_str(&bracket);
                out.push(']');
            } else if bracket.starts_with('$') {
                // [$￥-804] -> ￥；[$€-407] -> €。
                if let Some(symbol) = bracket.get(1..).and_then(|s| s.split('-').next()) {
                    if !symbol.is_empty() && symbol.chars().count() <= 3 {
                        out.push_str(symbol);
                    }
                }
            }
            continue;
        }
        if ch == '_' || ch == '*' {
            if chars.next().is_some() {}
            continue;
        }
        out.push(ch);
    }
    out
}

fn literal_number_format(section: &str) -> (String, String) {
    let cleaned = strip_format_noise(section);
    let first = cleaned.find(['0', '#', '?']).unwrap_or(cleaned.len());
    let (prefix, rest) = cleaned.split_at(first);
    let last = rest.rfind(['0', '#', '?']).map(|i| i + 1).unwrap_or(0);
    let suffix = rest.get(last..).unwrap_or("");
    (prefix.to_string(), suffix.to_string())
}

fn format_numeric(value: f64, code: &str) -> String {
    if !value.is_finite() {
        return String::new();
    }
    if code.eq_ignore_ascii_case("General") || code.is_empty() {
        if value == 0.0 {
            return "0".into();
        }
        let rendered = format!("{value:.12}");
        if rendered.contains('.') {
            return rendered
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_string();
        }
        return rendered;
    }
    let (section, negative_section) = select_section(code, value);
    let negative_value = value < 0.0;
    let cleaned = strip_format_noise(section);
    let scientific = cleaned.char_indices().any(|(i, ch)| {
        ch.eq_ignore_ascii_case(&'e')
            && cleaned[..i].chars().any(|c| matches!(c, '0' | '#' | '?'))
            && cleaned[i + 1..]
                .chars()
                .any(|c| c.is_ascii_digit() || matches!(c, '0' | '#' | '?'))
    });
    if scientific {
        let mantissa = cleaned.split(['e', 'E']).next().unwrap_or(&cleaned);
        let decimal_part = mantissa
            .split_once('.')
            .map(|(_, frac)| {
                frac.chars()
                    .take_while(|c| matches!(c, '0' | '#' | '?'))
                    .count()
            })
            .unwrap_or(0);
        let mut result = format!("{:.decimal_part$E}", value.abs());
        if let Some((mantissa, exponent)) = result.split_once('E') {
            let exp = exponent.parse::<i32>().unwrap_or(0);
            let width = exponent.len();
            result = format!(
                "{mantissa}E{}{:0width$}",
                if exp < 0 {
                    "-"
                } else if cleaned.contains("E-") || code.contains("E-") {
                    "-"
                } else {
                    "+"
                },
                exp.abs()
            );
        }
        return if negative_value && !negative_section {
            format!("-{result}")
        } else {
            result
        };
    }
    let (prefix, suffix) = literal_number_format(section);
    let number_part = cleaned
        .get(prefix.len()..cleaned.len().saturating_sub(suffix.len()))
        .unwrap_or(&cleaned);
    let decimals = number_part
        .split_once('.')
        .map(|(_, frac)| {
            frac.chars()
                .take_while(|c| matches!(c, '0' | '#' | '?'))
                .count()
        })
        .unwrap_or(0);
    let grouping = number_part.contains(',') && number_part.contains(['0', '#']);
    let percent = number_part.contains('%');
    let mut value = value.abs() * if percent { 100.0 } else { 1.0 };
    if code.contains('%') && !number_part.contains('%') {
        value *= 100.0;
    }
    let rendered = format!("{value:.decimals$}");
    let (integer, fraction) = rendered.split_once('.').unwrap_or((&rendered, ""));
    let mut grouped = String::new();
    for (i, ch) in integer.chars().enumerate() {
        if grouping && i > 0 && (integer.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    let number = if fraction.is_empty() {
        grouped
    } else {
        format!("{grouped}.{fraction}")
    };
    let negative = negative_section || (negative_value && prefix.is_empty());
    let prefix = if negative && prefix.is_empty() {
        "-".to_string()
    } else {
        prefix
    };
    format!("{prefix}{number}{suffix}")
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    year += if month <= 2 { 1 } else { 0 };
    (year, month, day)
}

fn two(value: u32) -> String {
    format!("{value:02}")
}

fn format_date(serial: f64, code: &str, date1904: bool) -> String {
    if !serial.is_finite() || serial < 0.0 {
        return String::new();
    }
    let total_seconds = (serial * 86400.0).round() as i64;
    let offset = if date1904 {
        24107
    } else if serial >= 60.0 {
        25569
    } else {
        25568
    };
    let days = total_seconds.div_euclid(86400) - offset;
    let seconds = total_seconds.rem_euclid(86400);
    let (year, month, day) = civil_from_days(days);
    let (hour, minute, second) = (seconds / 3600, (seconds % 3600) / 60, seconds % 60);
    let chars = code.chars().collect::<Vec<_>>();
    let mut out = String::new();
    let mut i = 0;
    let mut twelve_hour = false;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '"' {
            i += 1;
            while i < chars.len() && chars[i] != '"' {
                out.push(chars[i]);
                i += 1;
            }
            i += 1;
            continue;
        }
        if ch == '\\' {
            if i + 1 < chars.len() {
                out.push(chars[i + 1]);
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if ch == '[' {
            let start = i + 1;
            while i < chars.len() && chars[i] != ']' {
                i += 1;
            }
            if i < chars.len() {
                let inner = chars[start..i]
                    .iter()
                    .collect::<String>()
                    .to_ascii_lowercase();
                let value = match inner.as_str() {
                    "h" | "hh" => (days * 24 + i64::from(hour)).to_string(),
                    "m" | "mm" => (days * 1440 + i64::from(minute)).to_string(),
                    "s" | "ss" => (days * 86400 + i64::from(seconds)).to_string(),
                    _ => String::new(),
                };
                out.push_str(&value);
            }
            i += 1;
            continue;
        }
        if ch == '_' || ch == '*' {
            i += 2;
            continue;
        }
        if matches!(
            ch,
            'y' | 'Y' | 'm' | 'M' | 'd' | 'D' | 'h' | 'H' | 's' | 'S'
        ) {
            let mut count = 1;
            while i + count < chars.len()
                && chars[i + count].to_ascii_lowercase() == ch.to_ascii_lowercase()
            {
                count += 1;
            }
            let lower = ch.to_ascii_lowercase();
            if lower == 'y' {
                if count >= 3 {
                    out.push_str(&format!("{year:04}"));
                } else {
                    out.push_str(&two((year.rem_euclid(100)) as u32));
                }
            } else if lower == 'd' {
                if count >= 4 {
                    out.push_str("星期");
                    out.push_str(match (days + 4).rem_euclid(7) {
                        0 => "日",
                        1 => "一",
                        2 => "二",
                        3 => "三",
                        4 => "四",
                        5 => "五",
                        _ => "六",
                    });
                } else if count == 3 {
                    out.push_str("日");
                } else if count == 2 {
                    out.push_str(&two(day as u32));
                } else {
                    out.push_str(&day.to_string());
                }
            } else if lower == 'h' {
                let h = if chars.iter().any(|c| c.eq_ignore_ascii_case(&'m'))
                    && code.to_ascii_lowercase().contains("am/pm")
                {
                    twelve_hour = true;
                    if hour % 12 == 0 {
                        12
                    } else {
                        hour % 12
                    }
                } else {
                    hour
                };
                if count == 2 {
                    out.push_str(&two(h as u32));
                } else {
                    out.push_str(&h.to_string());
                }
            } else if lower == 's' {
                if count == 2 {
                    out.push_str(&two(second as u32));
                } else {
                    out.push_str(&second.to_string());
                }
            } else {
                // m 在 h 之后或紧邻 :s 时是分钟，否则是月份。
                let previous_hour = i > 0
                    && chars[..i]
                        .iter()
                        .rev()
                        .find(|c| c.is_ascii_alphabetic())
                        .is_some_and(|c| c.eq_ignore_ascii_case(&'h'));
                let next_second = chars
                    .get(i + count..)
                    .and_then(|rest| {
                        rest.iter()
                            .copied()
                            .find(|c| !matches!(c, ':' | ' ' | '0' | ';'))
                    })
                    .is_some_and(|c| c.eq_ignore_ascii_case(&'s'));
                if previous_hour || next_second {
                    if count == 2 {
                        out.push_str(&two(minute as u32));
                    } else {
                        out.push_str(&minute.to_string());
                    }
                } else if count >= 5 {
                    out.push_str(match month {
                        1 => "一月",
                        2 => "二月",
                        3 => "三月",
                        4 => "四月",
                        5 => "五月",
                        6 => "六月",
                        7 => "七月",
                        8 => "八月",
                        9 => "九月",
                        10 => "十月",
                        11 => "十一月",
                        _ => "十二月",
                    });
                } else if count >= 4 {
                    out.push('1');
                } else if count == 3 {
                    out.push_str(&format!("{month}月"));
                } else if count == 2 {
                    out.push_str(&two(month as u32));
                } else {
                    out.push_str(&month.to_string());
                }
            }
            i += count;
            continue;
        }
        if (ch == 'A' || ch == 'a')
            && chars
                .get(i..i + 5)
                .is_some_and(|s| s.iter().collect::<String>().eq_ignore_ascii_case("AM/PM"))
        {
            out.push_str(if twelve_hour && hour >= 12 {
                "PM"
            } else {
                "AM"
            });
            i += 5;
            continue;
        }
        out.push(ch);
        i += 1;
    }
    out
}

fn display_value(raw: &str, kind: &str, code: &str, date1904: bool) -> (String, bool) {
    match kind {
        "b" => (
            (match raw.trim() {
                "1" | "true" => "TRUE",
                "0" | "false" => "FALSE",
                _ => raw,
            })
            .to_string(),
            false,
        ),
        "e" | "str" => (raw.to_string(), false),
        _ => {
            if is_date_format(code) {
                if let Ok(serial) = raw.parse::<f64>() {
                    let result = format_date(serial, code, date1904);
                    if !result.is_empty() {
                        return (result, false);
                    }
                }
            }
            match raw.parse::<f64>() {
                Ok(value) => (format_numeric(value, code), true),
                Err(_) => (raw.to_string(), false),
            }
        }
    }
}

fn internal_href(location: &str) -> Option<String> {
    let location = location.trim();
    if location.is_empty() {
        return None;
    }
    if location.starts_with('#') {
        safe_href(location)
    } else {
        safe_href(&format!("#{location}"))
    }
}

fn parse_hyperlinks(
    root: &xml::Node,
    rels: &Relationships,
    warnings: &mut Vec<String>,
) -> HashMap<String, Hyperlink> {
    let mut out = HashMap::new();
    let Some(node) = child_local(root, "hyperlinks") else {
        return out;
    };
    for (index, link) in children_local(node, "hyperlink").enumerate() {
        if index >= 2000 {
            warn_once(warnings, "超链接数量超过预览上限，仅显示前 2000 个");
            break;
        }
        let Some(reference) = attr_local(link, "ref") else {
            continue;
        };
        let Some((start, end)) = cell_range(reference) else {
            continue;
        };
        let href = if let Some(location) = attr_local(link, "location") {
            internal_href(location)
        } else {
            attr_local(link, "id")
                .and_then(|id| rels.get(id))
                .filter(|r| r.external)
                .and_then(|r| safe_href(&r.target))
        };
        let Some(href) = href else { continue };
        if end.row - start.row >= MAX_ROWS || end.col - start.col >= MAX_COLS {
            warn_once(warnings, "部分超链接范围超过预览上限，已截断");
        }
        let display = attr_local(link, "display").map(str::to_string);
        for row in start.row..=end.row.min(MAX_ROWS) {
            for col in start.col..=end.col.min(MAX_COLS) {
                out.insert(
                    format!("{row}:{col}"),
                    Hyperlink {
                        href: href.clone(),
                        display: display.clone(),
                    },
                );
            }
        }
    }
    out
}

fn parse_merges(root: &xml::Node, warnings: &mut Vec<String>) -> (Vec<Merge>, usize) {
    let mut merges = Vec::new();
    let Some(node) = child_local(root, "mergeCells") else {
        return (merges, 0);
    };
    for merge in children_local(node, "mergeCell") {
        if merges.len() >= 5000 {
            warn_once(warnings, "合并区域数量超过预览上限，仅显示前 5000 个");
            break;
        }
        let Some(reference) = attr_local(merge, "ref") else {
            continue;
        };
        let Some((start, end)) = cell_range(reference) else {
            continue;
        };
        if start.row > MAX_ROWS || start.col > MAX_COLS {
            continue;
        }
        if end.row > MAX_ROWS || end.col > MAX_COLS {
            warn_once(warnings, "部分合并区域超过预览上限，已截断");
        }
        let row_span = end.row.min(MAX_ROWS) - start.row + 1;
        let col_span = end.col.min(MAX_COLS) - start.col + 1;
        if row_span > 1 || col_span > 1 {
            merges.push(Merge {
                row: start.row,
                col: start.col,
                row_span,
                col_span,
            });
        }
    }
    merges.sort_by_key(|m| (m.row, m.col));
    (merges, 1)
}

fn parse_comments(
    pkg: &mut Package,
    sheet_part: &str,
    rels: &Relationships,
    warnings: &mut Vec<String>,
) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let Some(path) = rels
        .values()
        .find(|r| r.kind == "comments")
        .and_then(|r| related_part(sheet_part, r))
    else {
        return out;
    };
    let Some(root) = pkg.xml(&path) else {
        return out;
    };
    for comment in descendants_local(&root, "comment") {
        let Some(reference) = attr_local(comment, "ref") else {
            continue;
        };
        let value = text(comment).trim().to_string();
        if !value.is_empty() {
            out.insert(reference.to_ascii_uppercase(), value);
        }
    }
    if descendants_local(&root, "comment").len() > 2000 {
        warn_once(warnings, "批注数量较多，部分内容可能未显示");
    }
    out
}

fn anchor_point(anchor: &xml::Node) -> Option<Point> {
    let from = child_local(anchor, "from")?;
    let row = child_local(from, "row")
        .map(text)
        .and_then(|s| s.trim().parse::<usize>().ok())?
        + 1;
    let col = child_local(from, "col")
        .map(text)
        .and_then(|s| s.trim().parse::<usize>().ok())?
        + 1;
    Some(Point { row, col })
}

fn render_drawings(
    pkg: &mut Package,
    sheet_part: &str,
    root: &xml::Node,
    rels: &Relationships,
    warnings: &mut Vec<String>,
) -> String {
    let Some(drawing) = child_local(root, "drawing") else {
        return String::new();
    };
    let Some(id) = attr_local(drawing, "id").or_else(|| attr_local(drawing, "embed")) else {
        return String::new();
    };
    let Some(drawing_part) = rels.get(id).and_then(|r| related_part(sheet_part, r)) else {
        return String::new();
    };
    let Some(drawing_root) = pkg.xml(&drawing_part) else {
        return String::new();
    };
    let drawing_rels = read_relationships(pkg, &drawing_part);
    let anchors = ["twoCellAnchor", "oneCellAnchor", "absoluteAnchor"];
    let mut images = Vec::new();
    for anchor_name in anchors {
        for anchor in children_local(&drawing_root, anchor_name) {
            let point = anchor_point(anchor);
            for blip in descendants_local(anchor, "blip") {
                let Some(embed) = attr_local(blip, "embed").or_else(|| attr_local(blip, "link"))
                else {
                    continue;
                };
                let Some(rel) = drawing_rels.get(embed) else {
                    continue;
                };
                let Some(part) = related_part(&drawing_part, rel) else {
                    continue;
                };
                let Some(uri) = pkg.image(&part) else {
                    continue;
                };
                let caption = match point {
                    Some(p) => format!("嵌入图片（约第 {} 行、第 {} 列）", p.row, p.col),
                    None => "嵌入图片".into(),
                };
                images.push(format!("<figure class=\"xlsx-image\"><img src=\"{}\" alt=\"{}\" loading=\"lazy\" style=\"max-width:100%;max-height:640px;\"><figcaption>{}</figcaption></figure>", uri, escape(&caption), escape(&caption)));
                if images.len() >= MAX_IMAGES_PER_SHEET {
                    pkg.truncated = true;
                    warn_once(warnings, "嵌入图片数量超过预览上限，仅显示前 100 张");
                    return format!("<div class=\"xlsx-drawings\">{}</div>", images.join(""));
                }
            }
            for chart in descendants_local(anchor, "chart") {
                let _ = chart;
                warn_once(warnings, "图表未显示，请用 Excel/LibreOffice 查看");
            }
        }
    }
    if images.is_empty() {
        String::new()
    } else {
        format!("<div class=\"xlsx-drawings\">{}</div>", images.join(""))
    }
}

fn parse_shared_strings(
    pkg: &mut Package,
    workbook_rels: &Relationships,
    styles: &Styles,
) -> Vec<SharedString> {
    let Some(path) = workbook_rels
        .values()
        .find(|r| r.kind == "sharedStrings")
        .and_then(|r| related_part("xl/workbook.xml", r))
        .or_else(|| {
            pkg.contains("xl/sharedStrings.xml")
                .then(|| "xl/sharedStrings.xml".to_string())
        })
    else {
        return Vec::new();
    };
    let Some(root) = pkg.xml(&path) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for si in children_local(&root, "si") {
        if out.len() >= MAX_SHARED_STRINGS {
            pkg.truncated = true;
            pkg.warnings
                .push("共享字符串数量超过预览上限，已截断".into());
            break;
        }
        out.push(SharedString {
            text: rich_runs(si).into_iter().map(|run| run.text).collect(),
            html: render_rich(si, styles, &CellStyle::default()),
        });
    }
    out
}

fn read_cell(
    node: &xml::Node,
    styles: &Styles,
    shared: &[SharedString],
    date1904: bool,
    warnings: &mut Vec<String>,
) -> Cell {
    let kind = attr_local(node, "t").unwrap_or("n");
    let style = styles.style(number_attr(node, "s").unwrap_or(0.0) as usize);
    let formula_node = child_local(node, "f");
    let formula = formula_node.map(text);
    let cached_node = child_local(node, "v");
    let mut rich_html = None;
    let mut cached = cached_node.is_some();
    let value = match kind {
        "inlineStr" => {
            cached = true;
            match child_local(node, "is") {
                Some(is) => {
                    rich_html = Some(render_rich(is, styles, &style));
                    String::new()
                }
                None => String::new(),
            }
        }
        "s" => {
            let index = cached_node.and_then(|n| text(n).trim().parse::<usize>().ok());
            if let Some(value) = index.and_then(|i| shared.get(i)) {
                rich_html = Some(value.html.clone());
                value.text.clone()
            } else {
                warnings.push("共享字符串索引无效，对应单元格未显示".into());
                cached = false;
                String::new()
            }
        }
        _ => cached_node.map(text).unwrap_or_default(),
    };
    let display = if cached && !value.is_empty() {
        display_value(&value, kind, format_code(styles, style.num_fmt), date1904)
    } else if let Some(formula) = &formula {
        cached = false;
        (formula.clone(), false)
    } else if cached {
        display_value(&value, kind, format_code(styles, style.num_fmt), date1904)
    } else {
        (String::new(), false)
    };
    // rich_html 已转义；普通值在 render_sheet 中转义。
    Cell {
        value: display.0,
        formula,
        cached,
        style,
        rich_html,
        numeric: display.1,
    }
}

fn sheet_html(
    pkg: &mut Package,
    part: &str,
    root: &xml::Node,
    styles: &Styles,
    shared: &[SharedString],
    date1904: bool,
    warnings: &mut Vec<String>,
) -> String {
    let rels = read_relationships(pkg, part);
    let mut hyperlinks = parse_hyperlinks(root, &rels, warnings);
    let comments = parse_comments(pkg, part, &rels, warnings);
    let (merges, _) = parse_merges(root, warnings);
    let mut columns = HashMap::new();
    let mut max_col = 0usize;
    if let Some(cols) = child_local(root, "cols") {
        for col in children_local(cols, "col") {
            let (Some(min), Some(max)) = (number_attr(col, "min"), number_attr(col, "max")) else {
                continue;
            };
            let width = number_attr(col, "width").unwrap_or(8.43);
            let hidden = attr_local(col, "hidden").is_some_and(|v| matches!(v, "1" | "true"));
            let min = min.max(1.0) as usize;
            let max = max.max(min as f64) as usize;
            if min > MAX_COLS {
                continue;
            }
            if max > MAX_COLS {
                pkg.truncated = true;
            }
            for index in min..=max.min(MAX_COLS) {
                columns.insert(index, (width, hidden));
            }
        }
    }
    let mut rows: HashMap<usize, Row> = HashMap::new();
    let mut cells: HashMap<(usize, usize), Cell> = HashMap::new();
    let mut max_row = 0usize;
    let Some(data) = child_local(root, "sheetData") else {
        let drawings = render_drawings(pkg, part, root, &rels, warnings);
        return if drawings.is_empty() {
            "<div class=\"xlsx-preview\"><p>此工作表为空</p></div>".into()
        } else {
            format!("<div class=\"xlsx-preview\">{drawings}</div>")
        };
    };
    for row_node in children_local(data, "row") {
        let row = number_attr(row_node, "r").unwrap_or(rows.len() as f64 + 1.0) as usize;
        if row == 0 {
            continue;
        }
        if row > MAX_ROWS {
            pkg.truncated = true;
            continue;
        }
        max_row = max_row.max(row);
        rows.insert(
            row,
            Row {
                height: number_attr(row_node, "ht").filter(|v| *v > 0.0 && *v <= 500.0),
                hidden: attr_local(row_node, "hidden").is_some_and(|v| matches!(v, "1" | "true")),
            },
        );
        let mut count = 0usize;
        let mut inferred_col = 0usize;
        for cell_node in children_local(row_node, "c") {
            count += 1;
            let col = cell_position(attr_local(cell_node, "r").unwrap_or_default())
                .and_then(|(r, c)| (r == row).then_some(c))
                .unwrap_or_else(|| inferred_col + 1);
            inferred_col = col;
            if col == 0 || col > MAX_COLS {
                pkg.truncated = true;
                continue;
            }
            if count > MAX_COLS {
                pkg.truncated = true;
                break;
            }
            max_col = max_col.max(col);
            let cell = read_cell(cell_node, styles, shared, date1904, warnings);
            cells.insert((row, col), cell);
        }
        if count > MAX_COLS {
            pkg.truncated = true;
        }
    }
    // 链接区域也应撑开表格，即使其单元格没有存储值。
    for key in hyperlinks.keys() {
        let mut parts = key.split(':');
        if let (Some(r), Some(c)) = (
            parts.next().and_then(|v| v.parse::<usize>().ok()),
            parts.next().and_then(|v| v.parse::<usize>().ok()),
        ) {
            max_row = max_row.max(r);
            max_col = max_col.max(c);
        }
    }
    for merge in &merges {
        max_row = max_row.max(merge.row + merge.row_span - 1);
        max_col = max_col.max(merge.col + merge.col_span - 1);
    }
    max_row = max_row.min(MAX_ROWS);
    max_col = max_col.min(MAX_COLS);
    let mut covered = vec![vec![false; MAX_COLS + 1]; MAX_ROWS + 1];
    let mut merge_at = HashMap::new();
    for merge in &merges {
        merge_at.insert((merge.row, merge.col), merge);
        for r in merge.row..merge.row + merge.row_span {
            for c in merge.col..merge.col + merge.col_span {
                if (r, c) != (merge.row, merge.col) {
                    covered[r][c] = true;
                }
            }
        }
    }
    let mut html = String::from("<div class=\"xlsx-preview\"><div class=\"xlsx-table-wrap\"><table class=\"xlsx-table\"><colgroup>");
    for col in 1..=max_col {
        let (width, hidden) = columns.get(&col).copied().unwrap_or((8.43, false));
        let px = (width * 7.0 + 5.0).round().clamp(20.0, 600.0);
        html.push_str(&format!(
            "<col style=\"width:{px:.0}px;{}\">",
            if hidden { "display:none;" } else { "" }
        ));
    }
    html.push_str("</colgroup><tbody>");
    for row in 1..=max_row {
        let info = rows.get(&row);
        let mut row_css = String::new();
        if let Some(height) = info.and_then(|r| r.height) {
            row_css.push_str(&format!("height:{height:.2}pt;"));
        }
        if info.is_some_and(|r| r.hidden) {
            row_css.push_str("display:none;");
        }
        html.push_str(&format!("<tr style=\"{}\">", escape(&row_css)));
        for col in 1..=max_col {
            if covered[row][col] {
                continue;
            }
            let merge = merge_at.get(&(row, col)).copied();
            let cell = cells.get(&(row, col));
            let hyperlink = hyperlinks.get(&format!("{row}:{col}"));
            if cell.is_none() && hyperlink.is_none() && merge.is_none() {
                continue;
            }
            let mut css = cell
                .map(|c| cell_css(styles, &c.style, c.numeric))
                .unwrap_or_default();
            if cell.is_none() {
                css.push_str(
                    "border:1px solid #d0d0d0;white-space:pre-wrap;vertical-align:bottom;",
                );
            }
            let mut title = String::new();
            if let Some(formula) = cell.and_then(|c| c.formula.as_deref()) {
                title.push_str(&format!("公式: {formula}\n"));
            }
            if let Some(comment) = comments.get(&format!("{}{}", column_label(col), row)) {
                title.push_str(&format!("批注: {comment}"));
            }
            let title_attr = if title.is_empty() {
                String::new()
            } else {
                format!(" title=\"{}\"", escape(title.trim_end()))
            };
            let spans = if let Some(merge) = merge {
                format!(
                    " rowspan=\"{}\" colspan=\"{}\"",
                    merge.row_span, merge.col_span
                )
            } else {
                String::new()
            };
            html.push_str(&format!(
                "<td style=\"{}\"{spans}{title_attr}>",
                escape(&css)
            ));
            let content = cell
                .map(|c| c.rich_html.clone().unwrap_or_else(|| escape(&c.value)))
                .unwrap_or_default();
            if let Some(link) = hyperlink {
                let label = cell
                    .map(|c| c.rich_html.clone().unwrap_or_else(|| escape(&c.value)))
                    .unwrap_or_else(|| link.display.as_deref().map(escape).unwrap_or_default());
                html.push_str(&format!(
                    "<a href=\"{}\" rel=\"noopener noreferrer\">{}</a>",
                    link.href, label
                ));
            } else if !content.is_empty() {
                if cell.is_some_and(|c| c.cached && c.rich_html.is_none())
                    && cell.is_some_and(|c| c.style.num_fmt == 0 || !c.numeric)
                {
                    html.push_str(&content);
                } else if cell.is_some_and(|c| !c.cached) {
                    html.push_str(&format!("<code>{content}</code>"));
                } else {
                    html.push_str(&content);
                }
            }
            html.push_str("</td>");
        }
        html.push_str("</tr>");
    }
    html.push_str("</tbody></table></div>");
    let drawings = render_drawings(pkg, part, root, &rels, warnings);
    if !drawings.is_empty() {
        html.push_str(&drawings);
    }
    html.push_str("</div>");
    // 没有存储值的链接占位在 content 为空时仍有意义；此处不重复渲染。
    let _ = &mut hyperlinks;
    html
}

fn column_label(mut col: usize) -> String {
    let mut out = String::new();
    while col > 0 {
        col -= 1;
        out.push((b'A' + (col % 26) as u8) as char);
        col /= 26;
    }
    out.chars().rev().collect()
}

pub(crate) fn parse(pkg: &mut Package) -> Option<OfficePreview> {
    let workbook = pkg.xml("xl/workbook.xml")?;
    let workbook_rels = read_relationships(pkg, "xl/workbook.xml");
    let styles = parse_styles(pkg, &workbook_rels);
    let shared = parse_shared_strings(pkg, &workbook_rels, &styles);
    let mut warnings = Vec::new();
    for name in pkg.names() {
        let warning = if name.starts_with("xl/charts/") {
            Some("图表未显示，请用 Excel/LibreOffice 查看")
        } else if name.starts_with("xl/pivotTables/") || name.starts_with("xl/pivotCache/") {
            Some("数据透视表未显示，请用 Excel/LibreOffice 查看")
        } else if name.starts_with("xl/embeddings/")
            || name.starts_with("xl/activeX/")
            || name.starts_with("xl/ctrlProps/")
        {
            Some("嵌入对象/ActiveX 控件未显示，请用系统程序查看")
        } else if name.eq_ignore_ascii_case("xl/vbaProject.bin") || name.starts_with("xl/vba/") {
            Some("文档包含宏，预览不会执行宏")
        } else if name.starts_with("xl/externalLinks/") {
            Some("外部工作簿链接不会在预览中访问")
        } else if name.starts_with("xl/threadedComments/") {
            Some("新版 threaded comments 未显示，请用 Office 查看")
        } else if name.starts_with("xl/queryTables/") || name.starts_with("xl/connections.xml") {
            Some("数据连接/查询不会在预览中刷新")
        } else if name.starts_with("xl/slicers/") {
            Some("切片器未显示")
        } else {
            None
        };
        if let Some(warning) = warning {
            warn_once(&mut warnings, warning);
        }
    }
    let date1904 = child_local(&workbook, "workbookPr")
        .is_some_and(|n| matches!(attr_local(n, "date1904"), Some("1" | "true")));
    let mut sheets = Vec::new();
    let mut seen = HashSet::new();
    if let Some(sheet_nodes) = child_local(&workbook, "sheets") {
        for (index, sheet) in children_local(sheet_nodes, "sheet").enumerate() {
            if index >= MAX_SHEETS {
                pkg.truncated = true;
                warn_once(&mut warnings, "工作表数量超过预览上限，仅显示前 20 张");
                break;
            }
            let name = attr_local(sheet, "name").unwrap_or("工作表").to_string();
            let Some(rel) = attr_local(sheet, "id")
                .or_else(|| attr_local(sheet, "Id"))
                .and_then(|id| workbook_rels.get(id))
            else {
                warn_once(&mut warnings, "部分工作表关系缺失，未显示");
                continue;
            };
            let Some(part) = related_part("xl/workbook.xml", rel) else {
                continue;
            };
            if !seen.insert(part.clone()) {
                warn_once(&mut warnings, "工作簿包含重复工作表目标，已跳过");
                continue;
            }
            let Some(root) = pkg.xml(&part) else {
                warn_once(&mut warnings, "部分工作表 XML 无法读取，未显示");
                continue;
            };
            let html = sheet_html(pkg, &part, &root, &styles, &shared, date1904, &mut warnings);
            sheets.push(Sheet { name, html });
        }
    }
    Some(OfficePreview {
        kind: "xlsx".into(),
        html: String::new(),
        sheets,
        truncated: pkg.truncated,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    fn package(entries: &[(&str, &[u8])]) -> Package {
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut buf);
            for (name, content) in entries {
                writer
                    .start_file(*name, SimpleFileOptions::default())
                    .unwrap();
                writer.write_all(content).unwrap();
            }
            writer.finish().unwrap();
        }
        Package::open(&buf.into_inner()).unwrap()
    }

    fn workbook(sheets: &str) -> String {
        format!(
            r#"<workbook xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets>{sheets}</sheets></workbook>"#
        )
    }

    fn worksheet(data: &str, extra: &str) -> String {
        format!(
            r#"<worksheet xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheetData>{data}</sheetData>{extra}</worksheet>"#
        )
    }

    #[test]
    fn workbook_relationships_preserve_sheet_order_and_real_paths() {
        let mut pkg = package(&[
            ("xl/workbook.xml", workbook(r#"<sheet name="Second" sheetId="2" r:id="rB"/><sheet name="First" sheetId="1" r:id="rA"/>"#).as_bytes()),
            ("xl/_rels/workbook.xml.rels", br#"<Relationships><Relationship Id="rA" Type="worksheet" Target="worksheets/custom-a.xml"/><Relationship Id="rB" Type="worksheet" Target="worksheets/custom-b.xml"/></Relationships>"#),
            ("xl/worksheets/custom-a.xml", worksheet(r#"<row r="1"><c r="A1" t="inlineStr"><is><t>A</t></is></c></row>"#, "").as_bytes()),
            ("xl/worksheets/custom-b.xml", worksheet(r#"<row r="1"><c r="A1" t="inlineStr"><is><t>B</t></is></c></row>"#, "").as_bytes()),
        ]);
        let out = parse(&mut pkg).unwrap();
        assert_eq!(out.kind, "xlsx");
        assert_eq!(
            out.sheets
                .iter()
                .map(|s| s.name.as_str())
                .collect::<Vec<_>>(),
            ["Second", "First"]
        );
        assert!(out.sheets[0].html.contains(">B</td>"));
        assert!(out.sheets[1].html.contains(">A</td>"));
    }

    #[test]
    fn shared_strings_preserve_rich_runs_and_inline_strings() {
        let mut pkg = package(&[
            ("xl/workbook.xml", workbook(r#"<sheet name="Rich" sheetId="1" r:id="rId1"/>"#).as_bytes()),
            ("xl/_rels/workbook.xml.rels", br#"<Relationships><Relationship Id="rId1" Type="worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="sharedStrings" Target="sharedStrings.xml"/></Relationships>"#),
            ("xl/sharedStrings.xml", r#"<sst><si><r><rPr><b/><color rgb="FFFF0000"/></rPr><t>A &amp; B</t></r><r><rPr><i/></rPr><t> 斜体</t></r></si></sst>"#.as_bytes()),
            ("xl/worksheets/sheet1.xml", worksheet(r#"<row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="inlineStr"><is><r><rPr><u/></rPr><t>&lt;inline&gt;</t></r></is></c></row>"#, "").as_bytes()),
        ]);
        let out = parse(&mut pkg).unwrap();
        let html = &out.sheets[0].html;
        assert!(html.contains("font-weight:bold"));
        assert!(html.contains("A &amp; B"), "{html}");
        assert!(html.contains("font-style:italic"));
        assert!(html.contains("text-decoration-line:underline"));
        assert!(html.contains("&lt;inline&gt;"));
        assert!(!html.contains("<inline>"));
    }

    #[test]
    fn merges_cover_cells_across_rows_without_duplicates() {
        let mut pkg = package(&[
            ("xl/workbook.xml", workbook(r#"<sheet name="Merge" sheetId="1" r:id="rId1"/>"#).as_bytes()),
            ("xl/_rels/workbook.xml.rels", br#"<Relationships><Relationship Id="rId1" Type="worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#),
            ("xl/worksheets/sheet1.xml", worksheet(r#"<row r="1"><c r="A1" t="inlineStr"><is><t>跨行</t></is></c><c r="B1" t="inlineStr"><is><t>covered1</t></is></c><c r="C1" t="inlineStr"><is><t>C</t></is></c></row><row r="2"><c r="A2" t="inlineStr"><is><t>covered2</t></is></c><c r="B2" t="inlineStr"><is><t>covered3</t></is></c><c r="C2" t="inlineStr"><is><t>B</t></is></c></row>"#, r#"<mergeCells><mergeCell ref="A1:B2"/></mergeCells>"#).as_bytes()),
        ]);
        let out = parse(&mut pkg).unwrap();
        let html = &out.sheets[0].html;
        assert_eq!(html.matches("rowspan=\"2\" colspan=\"2\"").count(), 1);
        assert!(!html.contains("covered1"));
        assert!(!html.contains("covered2"));
        assert!(!html.contains("covered3"));
        assert!(html.contains(">B</td>"));
    }

    #[test]
    fn formulas_number_formats_dates_booleans_and_errors() {
        let mut pkg = package(&[
            ("xl/workbook.xml", workbook(r#"<sheet name="Values" sheetId="1" r:id="rId1"/>"#).as_bytes()),
            ("xl/_rels/workbook.xml.rels", br#"<Relationships><Relationship Id="rId1" Type="worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="styles" Target="styles.xml"/></Relationships>"#),
            ("xl/styles.xml", r##"<styleSheet><numFmts count="3"><numFmt numFmtId="164" formatCode="#,##0.00"/><numFmt numFmtId="165" formatCode="0.0%"/><numFmt numFmtId="166" formatCode="yyyy-mm-dd"/></numFmts><fonts count="1"><font><b/></font></fonts><fills count="1"><fill><patternFill patternType="none"/></fill></fills><borders count="1"><border/></borders><cellXfs count="4"><xf numFmtId="0" fontId="0"/><xf numFmtId="164" fontId="0" applyNumberFormat="1"/><xf numFmtId="165" fontId="0" applyNumberFormat="1"/><xf numFmtId="166" fontId="0" applyNumberFormat="1"/></cellXfs></styleSheet>"##.as_bytes()),
            ("xl/worksheets/sheet1.xml", worksheet(r#"<row r="1"><c r="A1" s="1"><v>1234.5</v></c><c r="B1" s="2"><v>0.125</v></c><c r="C1" s="3"><v>45293</v></c><c r="D1"><f>SUM(A1:A2)</f><v>42</v></c><c r="E1"><f>A1*2</f></c><c r="F1" t="b"><v>1</v></c><c r="G1" t="e"><v>#DIV/0!</v></c></row>"#, "").as_bytes()),
        ]);
        let out = parse(&mut pkg).unwrap();
        let html = &out.sheets[0].html;
        assert!(html.contains("1,234.50"));
        assert!(html.contains("12.5%"));
        assert!(html.contains("2024-01-02"), "{html}");
        assert!(html.contains(">42</td>"));
        assert!(html.contains("title=\"公式: SUM(A1:A2)\""));
        assert!(html.contains("<code>A1*2</code>"));
        assert!(html.contains("TRUE"));
        assert!(html.contains("#DIV/0!"));
    }

    #[test]
    fn hyperlinks_comments_and_drawing_images_are_safe() {
        let mut pkg = package(&[
            ("xl/workbook.xml", workbook(r#"<sheet name="Links" sheetId="1" r:id="rId1"/>"#).as_bytes()),
            ("xl/_rels/workbook.xml.rels", br#"<Relationships><Relationship Id="rId1" Type="worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#),
            ("xl/worksheets/sheet1.xml", worksheet(r#"<row r="1"><c r="A1" t="inlineStr"><is><t>外链</t></is></c><c r="B1" t="inlineStr"><is><t>内部</t></is></c><c r="C1" t="inlineStr"><is><t>恶意</t></is></c></row>"#, r#"<hyperlinks><hyperlink ref="A1" r:id="rId2"/><hyperlink ref="B1" location="&quot;Other Sheet&quot;!A1"/><hyperlink ref="C1" r:id="rId3"/></hyperlinks><drawing r:id="rId4"/>"#).as_bytes()),
            ("xl/worksheets/_rels/sheet1.xml.rels", br#"<Relationships><Relationship Id="rId2" Type="hyperlink" Target="https://example.com?a=1&amp;b=2" TargetMode="External"/><Relationship Id="rId3" Type="hyperlink" Target="javascript:alert(1)" TargetMode="External"/><Relationship Id="rId4" Type="drawing" Target="../drawings/drawing1.xml"/><Relationship Id="rId5" Type="comments" Target="../comments1.xml"/></Relationships>"#),
            ("xl/comments1.xml", r#"<comments xmlns="x"><authors><author>author</author></authors><commentList><comment ref="A1" authorId="0"><text><r><t>批注 &amp; 说明</t></r></text></comment></commentList></comments>"#.as_bytes()),
            ("xl/drawings/drawing1.xml", br#"<xdr:wsDr xmlns:xdr="x" xmlns:a="a" xmlns:r="r"><xdr:oneCellAnchor><xdr:from><xdr:col>0</xdr:col><xdr:row>0</xdr:row></xdr:from><xdr:pic><xdr:blipFill><a:blip r:embed="img1"/></xdr:blipFill></xdr:pic></xdr:oneCellAnchor></xdr:wsDr>"#),
            ("xl/drawings/_rels/drawing1.xml.rels", br#"<Relationships><Relationship Id="img1" Type="image" Target="../media/a.png"/></Relationships>"#),
            ("xl/media/a.png", b"\x89PNG\r\n\x1a\nfake"),
        ]);
        let out = parse(&mut pkg).unwrap();
        let html = &out.sheets[0].html;
        assert!(html.contains("href=\"https://example.com?a=1&amp;b=2\""));
        assert!(html.contains("href=\"#&quot;Other Sheet&quot;!A1\""));
        assert!(!html.contains("javascript:"));
        assert!(html.contains("data:image/png;base64,"));
        assert!(html.contains("<figure"));
        assert!(html.contains("title=\"批注: 批注 &amp; 说明\""), "{html}");
    }

    #[test]
    fn warnings_and_hard_limits_are_reported() {
        let mut pkg = package(&[
            ("xl/workbook.xml", workbook(r#"<sheet name="Cap" sheetId="1" r:id="rId1"/>"#).as_bytes()),
            ("xl/_rels/workbook.xml.rels", br#"<Relationships><Relationship Id="rId1" Type="worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#),
            ("xl/worksheets/sheet1.xml", worksheet(r#"<row r="501"><c r="A501" t="inlineStr"><is><t>past limit</t></is></c></row>"#, "").as_bytes()),
            ("xl/charts/chart1.xml", b"<chart/>"),
            ("xl/embeddings/object1.bin", b"obj"),
            ("xl/vbaProject.bin", b"vba"),
        ]);
        let out = parse(&mut pkg).unwrap();
        assert!(pkg.truncated);
        assert!(!out.sheets[0].html.contains("past limit"));
        assert!(out.warnings.iter().any(|w| w.contains("图表")));
        assert!(out.warnings.iter().any(|w| w.contains("嵌入对象")));
        assert!(out.warnings.iter().any(|w| w.contains("宏")));
    }

    #[test]
    fn styles_dimensions_and_hidden_rows_columns_are_preserved() {
        let mut pkg = package(&[
            ("xl/workbook.xml", workbook(r#"<sheet name="Style" sheetId="1" r:id="rId1"/>"#).as_bytes()),
            ("xl/_rels/workbook.xml.rels", br#"<Relationships><Relationship Id="rId1" Type="worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="styles" Target="styles.xml"/></Relationships>"#),
            ("xl/styles.xml", br##"<styleSheet><fonts count="1"><font><name val="Arial&quot;;background:url(https://evil)"/><b/><i/><u/><color rgb="FF112233"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="solid"><fgColor rgb="FFFFFF00"/></patternFill></fill></fills><borders count="2"><border/><border><left style="thin"><color rgb="FF000000"/></left><bottom style="double"><color rgb="FF000000"/></bottom></border></borders><cellXfs count="2"><xf numFmtId="0"/><xf numFmtId="0" fontId="0" fillId="1" borderId="1" applyAlignment="1"><alignment horizontal="center" vertical="top" wrapText="1"/></xf></cellXfs></styleSheet>"##),
            ("xl/worksheets/sheet1.xml", worksheet(r#"<row r="1" ht="30" customHeight="1"><c r="A1" s="1" t="inlineStr"><is><t>样式</t></is></c></row><row r="2" hidden="1"><c r="A2" t="inlineStr"><is><t>隐藏行</t></is></c></row>"#, r#"<cols><col min="1" max="1" width="20" customWidth="1"/><col min="2" max="2" width="10" hidden="1"/></cols>"#).as_bytes()),
        ]);
        let out = parse(&mut pkg).unwrap();
        let html = &out.sheets[0].html;
        assert!(html.contains("height:30.00pt"));
        assert!(html.contains("width:145px"));
        assert!(html.contains("display:none"));
        assert!(html.contains("font-weight:bold"));
        assert!(html.contains("font-style:italic"));
        assert!(
            html.contains("font-family:&quot;Arialbackgroundurlhttpsevil&quot;"),
            "{html}"
        );
        assert!(!html.contains("background:url"));
        assert!(html.contains("color:#112233"));
        assert!(html.contains("background-color:#ffff00"));
        assert!(html.contains("border-left:1px solid #000000"));
        assert!(html.contains("border-bottom:3px double #000000"));
        assert!(html.contains("text-align:center"));
        assert!(html.contains("vertical-align:top"));
        assert!(html.contains("white-space:pre-wrap"));
    }
}
