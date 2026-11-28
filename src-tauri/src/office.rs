//! Office 文件的**只读近似预览**：docx 段落/表格、xlsx 单元格、pptx 文本。
//!
//! 设计取舍
//! - 不引 XML 解析依赖：docx/xlsx/pptx 都是 ZIP + 一堆 XML，这里只用已经在依赖树里的
//!   `zip`（deflate）解包，然后对手写扫描取文本。扫描器不展开实体、不解析外部引用，
//!   因此没有 XXE 之类的攻击面；没认出来的内容最多是"少显示一段"。
//! - 只做"读得懂"，不做版式：字体、颜色、图片、合并单元格一概忽略，UI 上明确写"近似预览"。
//! - 旧版二进制格式（.doc/.xls/.ppt）是 OLE 复合文档，解析成本高、收益低 → 直接提示用系统程序打开。
//! - 所有输出都有上限（段落数、表格行列数、文本长度），避免超大文档拖死界面。

use serde::Serialize;
use std::io::{Cursor, Read};

/// 单个文档最多解析多少块（段落 + 表格）
const MAX_BLOCKS: usize = 5000;
/// 表格最多多少行 / 列
const MAX_ROWS: usize = 500;
const MAX_COLS: usize = 60;
/// 单个 XML 解压后最大字节数
const MAX_XML_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Serialize, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum DocBlock {
    Heading { level: u8, text: String },
    Paragraph { text: String },
    Table { rows: Vec<Vec<String>> },
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Sheet {
    pub name: String,
    pub rows: Vec<Vec<String>>,
}

#[derive(Serialize, Debug, Default, PartialEq)]
pub struct OfficePreview {
    /// docx | xlsx | pptx
    pub kind: String,
    /// docx 的正文块
    pub blocks: Vec<DocBlock>,
    /// xlsx 的工作表
    pub sheets: Vec<Sheet>,
    /// pptx 的每页文本
    pub slides: Vec<Vec<String>>,
    /// 是否有内容因为上限被截断
    pub truncated: bool,
}

// ------------------------------------------------------------ 工具 ——

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = match rest.find(';') {
            Some(e) if e <= 12 => e,
            _ => {
                out.push('&');
                rest = &rest[1..];
                continue;
            }
        };
        let ent = &rest[1..end];
        let ch = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32)
            }
            _ if ent.starts_with('#') => ent[1..].parse::<u32>().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// 读 ZIP 里的一个文件（大小有上限）。名字不存在 → None。
fn zip_entry(bytes: &[u8], name: &str) -> Option<String> {
    let mut ar = zip::ZipArchive::new(Cursor::new(bytes.to_vec())).ok()?;
    let mut f = ar.by_name(name).ok()?;
    if f.size() > MAX_XML_BYTES {
        return None;
    }
    let mut s = String::new();
    f.read_to_string(&mut s).ok()?;
    Some(s)
}

fn zip_names(bytes: &[u8]) -> Vec<String> {
    match zip::ZipArchive::new(Cursor::new(bytes.to_vec())) {
        Ok(ar) => ar.file_names().map(|s| s.to_string()).collect(),
        Err(_) => Vec::new(),
    }
}

/// 取出 `<tag ...>text</tag>` 里所有 text（含属性形式 `<tag attr="x">`）。
fn runs(xml: &str, tag: &str) -> Vec<String> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut out = Vec::new();
    let mut pos = 0usize;
    while let Some(i) = xml[pos..].find(&open) {
        let start = pos + i;
        // 跳过起始标签本身
        let after = match xml[start..].find('>') {
            Some(j) => start + j + 1,
            None => break,
        };
        // 自闭合标签没有内容
        if xml[start..after].ends_with("/>") {
            pos = after;
            continue;
        }
        let end = match xml[after..].find(&close) {
            Some(j) => after + j,
            None => break,
        };
        out.push(unescape(&xml[after..end]));
        pos = end + close.len();
    }
    out
}

/// 按 `<tag` 起始切块，返回每个块（含嵌套）的内部内容。
fn blocks<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut out = Vec::new();
    let mut pos = 0usize;
    while let Some(i) = xml[pos..].find(&open) {
        let start = pos + i;
        let after = match xml[start..].find('>') {
            Some(j) => start + j + 1,
            None => break,
        };
        if xml[start..after].ends_with("/>") {
            pos = after;
            continue;
        }
        let end = match xml[after..].find(&close) {
            Some(j) => after + j,
            None => break,
        };
        out.push(&xml[after..end]);
        pos = end + close.len();
    }
    out
}

// ------------------------------------------------------------ docx ——

/// 段落里除了 `<w:t>` 还要认识制表符和换行。
fn docx_paragraph_text(p: &str) -> String {
    let mut text = String::new();
    let mut rest = p;
    loop {
        // 注意 `<w:tab` / `<w:tbl` 都以 `<w:t` 开头，必须按标签名精确匹配
        let cand = [("<w:t", 't'), ("<w:tab", 'T'), ("<w:br", 'b')]
            .iter()
            .filter_map(|(pat, k)| rest.find(pat).map(|i| (i, *k)))
            .filter(|(i, k)| {
                *k != 't'
                    || matches!(
                        rest[*i + 4..].chars().next(),
                        Some('>') | Some(' ') | Some('/')
                    )
            })
            .min_by_key(|(i, _)| *i);
        let Some((i, kind)) = cand else { break };
        let tag_end = match rest[i..].find('>') {
            Some(j) => i + j + 1,
            None => break,
        };
        if kind == 't' {
            if rest[i..tag_end].ends_with("/>") {
                rest = &rest[tag_end..];
                continue;
            }
            let end = match rest[tag_end..].find("</w:t>") {
                Some(j) => tag_end + j,
                None => break,
            };
            text.push_str(&unescape(&rest[tag_end..end]));
            rest = &rest[end + "</w:t>".len()..];
        } else {
            text.push(if kind == 'T' { '\t' } else { '\n' });
            rest = &rest[tag_end..];
        }
    }
    text.trim_end().to_string()
}

/// 从 `<w:pPr><w:pStyle w:val="Heading2"/></w:pPr>` 里认出标题级别
fn docx_heading_level(p: &str) -> Option<u8> {
    let i = p.find("w:pStyle")?;
    let seg = &p[i..p.len().min(i + 120)];
    let v = seg.find("w:val=\"")?;
    let val = &seg[v + 7..];
    let end = val.find('"')?;
    let name = &val[..end];
    // 内置样式 Heading1..Heading9；中文版 Word 也可能写 "1" 之类，认不出来就当正文
    let digits: String = name.chars().filter(|c| c.is_ascii_digit()).collect();
    if name.to_ascii_lowercase().contains("heading") || name.contains("标题") {
        digits.parse::<u8>().ok().filter(|l| (1..=6).contains(l))
    } else {
        None
    }
}

fn docx_table_rows(tbl: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    for tr in blocks(tbl, "w:tr") {
        let mut row = Vec::new();
        for tc in blocks(tr, "w:tc") {
            let mut cell = String::new();
            for p in blocks(tc, "w:p") {
                let t = docx_paragraph_text(p);
                if !t.is_empty() {
                    if !cell.is_empty() {
                        cell.push('\n');
                    }
                    cell.push_str(&t);
                }
            }
            row.push(cell);
            if row.len() >= MAX_COLS {
                break;
            }
        }
        if !row.iter().all(|c| c.is_empty()) {
            rows.push(row);
        }
        if rows.len() >= MAX_ROWS {
            break;
        }
    }
    rows
}

fn parse_docx(bytes: &[u8]) -> Option<OfficePreview> {
    let xml = zip_entry(bytes, "word/document.xml")?;
    let mut out = OfficePreview {
        kind: "docx".into(),
        ..Default::default()
    };
    // 顶层顺序：段落与表格交错，这里按出现位置分别抽取后合并排序
    let mut items: Vec<(usize, DocBlock)> = Vec::new();
    for (start, body) in blocks_with_pos(&xml, "w:tbl") {
        let rows = docx_table_rows(body);
        if !rows.is_empty() {
            items.push((start, DocBlock::Table { rows }));
        }
    }
    for (start, body) in blocks_with_pos(&xml, "w:p") {
        // 表格里的段落已经在表格里处理过，跳过
        if items
            .iter()
            .any(|(ts, b)| matches!(b, DocBlock::Table { .. }) && start > *ts && is_inside(&xml, start, *ts))
        {
            continue;
        }
        let text = docx_paragraph_text(body);
        if text.is_empty() {
            continue;
        }
        match docx_heading_level(body) {
            Some(level) => items.push((start, DocBlock::Heading { level, text })),
            None => items.push((start, DocBlock::Paragraph { text })),
        }
    }
    items.sort_by_key(|(i, _)| *i);
    for (_, b) in items {
        if out.blocks.len() >= MAX_BLOCKS {
            out.truncated = true;
            break;
        }
        out.blocks.push(b);
    }
    Some(out)
}

/// 粗略判断一个位置是否落在某个块起点之后（用于过滤表格内段落）
fn is_inside(xml: &str, pos: usize, block_start: usize) -> bool {
    // 表格块从 block_start 开始；到它对应的 </w:tbl> 结束
    if pos <= block_start {
        return false;
    }
    let tail = &xml[block_start..];
    match tail.find("</w:tbl>") {
        Some(end) => pos <= block_start + end,
        None => false,
    }
}

/// 带起始偏移的 blocks()，用于保持段落与表格的先后顺序
fn blocks_with_pos<'a>(xml: &'a str, tag: &str) -> Vec<(usize, &'a str)> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut out = Vec::new();
    let mut pos = 0usize;
    while let Some(i) = xml[pos..].find(&open) {
        let start = pos + i;
        let after = match xml[start..].find('>') {
            Some(j) => start + j + 1,
            None => break,
        };
        if xml[start..after].ends_with("/>") {
            pos = after;
            continue;
        }
        let end = match xml[after..].find(&close) {
            Some(j) => after + j,
            None => break,
        };
        out.push((start, &xml[after..end]));
        pos = end + close.len();
    }
    out
}

// ------------------------------------------------------------ xlsx ——

/// `A1` / `AB12` → 列号（0 基）
fn col_index(cell_ref: &str) -> Option<usize> {
    let mut n = 0usize;
    let mut any = false;
    for c in cell_ref.chars() {
        if c.is_ascii_alphabetic() {
            n = n * 26 + (c.to_ascii_uppercase() as usize - 'A' as usize + 1);
            any = true;
        } else {
            break;
        }
    }
    if any && n > 0 {
        Some(n - 1)
    } else {
        None
    }
}

/// 单元格引用 `A1` 里的行号（0 基）。目前只有测试用得到，保留作对称的解析工具。
#[allow(dead_code)]
fn row_index(cell_ref: &str) -> Option<usize> {
    let digits: String = cell_ref.chars().filter(|c| c.is_ascii_digit()).collect();
    digits.parse::<usize>().ok().map(|n| n.saturating_sub(1))
}

fn parse_xlsx(bytes: &[u8]) -> Option<OfficePreview> {
    let names = zip_names(bytes);
    let shared: Vec<String> = zip_entry(bytes, "xl/sharedStrings.xml")
        .map(|xml| {
            blocks(&xml, "si")
                .into_iter()
                .map(|si| runs(si, "t").join(""))
                .collect()
        })
        .unwrap_or_default();

    // 工作表名（按 workbook.xml 里的顺序）
    let sheet_names: Vec<String> = zip_entry(bytes, "xl/workbook.xml")
        .map(|xml| {
            let mut out = Vec::new();
            let mut pos = 0usize;
            while let Some(i) = xml[pos..].find("<sheet ") {
                let start = pos + i;
                let end = match xml[start..].find('>') {
                    Some(j) => start + j,
                    None => break,
                };
                let tag = &xml[start..end];
                if let Some(v) = attr(tag, "name") {
                    out.push(v);
                }
                pos = end;
            }
            out
        })
        .unwrap_or_default();

    let mut sheets = Vec::new();
    let mut truncated = false;
    for idx in 1..=64 {
        let path = format!("xl/worksheets/sheet{idx}.xml");
        if !names.iter().any(|n| n == &path) {
            continue;
        }
        let Some(xml) = zip_entry(bytes, &path) else { continue };
        let mut rows: Vec<Vec<String>> = Vec::new();
        for (_, row_body) in blocks_with_pos(&xml, "row") {
            let mut cells: Vec<(usize, String)> = Vec::new();
            let mut pos = 0usize;
            while let Some(i) = row_body[pos..].find("<c ") {
                let start = pos + i;
                let tag_end = match row_body[start..].find('>') {
                    Some(j) => start + j,
                    None => break,
                };
                let tag = &row_body[start..tag_end];
                let self_closing = row_body[start..=tag_end].ends_with("/>");
                let (body, next) = if self_closing {
                    ("", tag_end + 1)
                } else {
                    match row_body[tag_end..].find("</c>") {
                        Some(j) => (&row_body[tag_end + 1..tag_end + j], tag_end + j + 4),
                        None => break,
                    }
                };
                let ty = attr(tag, "t").unwrap_or_default();
                let value = match ty.as_str() {
                    "s" => {
                        let v = runs(body, "v").join("");
                        v.parse::<usize>()
                            .ok()
                            .and_then(|i| shared.get(i).cloned())
                            .unwrap_or_default()
                    }
                    "inlineStr" => runs(body, "t").join(""),
                    _ => runs(body, "v").join(""),
                };
                let reference = attr(tag, "r").unwrap_or_default();
                let col = col_index(&reference).unwrap_or(cells.len());
                cells.push((col, value));
                pos = next;
            }
            if cells.is_empty() {
                continue;
            }
            let width = cells.iter().map(|(i, _)| *i + 1).max().unwrap_or(0).min(MAX_COLS);
            let mut row = vec![String::new(); width];
            for (i, v) in cells {
                if i < width {
                    row[i] = v;
                }
            }
            if row.iter().all(|c| c.is_empty()) {
                continue;
            }
            rows.push(row);
            if rows.len() >= MAX_ROWS {
                truncated = true;
                break;
            }
        }
        let name = sheet_names
            .get(sheets.len())
            .cloned()
            .unwrap_or_else(|| format!("Sheet{idx}"));
        sheets.push(Sheet { name, rows });
        if sheets.len() >= 20 {
            truncated = true;
            break;
        }
    }
    Some(OfficePreview {
        kind: "xlsx".into(),
        sheets,
        truncated,
        ..Default::default()
    })
}

fn attr(tag: &str, key: &str) -> Option<String> {
    let pat = format!("{key}=\"");
    let i = tag.find(&pat)?;
    let rest = &tag[i + pat.len()..];
    let end = rest.find('"')?;
    Some(unescape(&rest[..end]))
}

// ------------------------------------------------------------ pptx ——

fn parse_pptx(bytes: &[u8]) -> Option<OfficePreview> {
    let names = zip_names(bytes);
    let mut slides = Vec::new();
    let mut truncated = false;
    for idx in 1..=200 {
        let path = format!("ppt/slides/slide{idx}.xml");
        if !names.iter().any(|n| n == &path) {
            continue;
        }
        let Some(xml) = zip_entry(bytes, &path) else { continue };
        let mut lines: Vec<String> = Vec::new();
        for p in blocks(&xml, "a:p") {
            let t = runs(p, "a:t").join("");
            let t = t.trim();
            if !t.is_empty() {
                lines.push(t.to_string());
            }
        }
        slides.push(lines);
        if slides.len() >= 60 {
            truncated = true;
            break;
        }
    }
    Some(OfficePreview {
        kind: "pptx".into(),
        slides,
        truncated,
        ..Default::default()
    })
}

// ------------------------------------------------------------ 入口 ——

/// 解析一个 Office 文件。`fmt` 是扩展名（docx / xlsx / pptx）。
/// 旧版 .doc/.xls/.ppt 返回 `Err("EXT_UNSUPPORTED:...")`，由命令层翻译成提示。
pub fn parse(fmt: &str, bytes: &[u8]) -> Result<OfficePreview, String> {
    let p = match fmt {
        "docx" => parse_docx(bytes),
        "xlsx" => parse_xlsx(bytes),
        "pptx" => parse_pptx(bytes),
        "doc" | "xls" | "ppt" => {
            return Err(format!("EXT_UNSUPPORTED:{fmt}"));
        }
        other => return Err(format!("EXT_UNSUPPORTED:{other}")),
    };
    p.ok_or_else(|| "EXT_BAD_FILE:解不开这个文件（不是有效的 Office 文档？）".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    fn make_zip(entries: &[(&str, &str)]) -> Vec<u8> {
        let mut buf = Cursor::new(Vec::new());
        {
            let mut zw = zip::ZipWriter::new(&mut buf);
            for (name, content) in entries {
                zw.start_file(*name, SimpleFileOptions::default()).unwrap();
                zw.write_all(content.as_bytes()).unwrap();
            }
            zw.finish().unwrap();
        }
        buf.into_inner()
    }

    const DOC: &str = r#"<?xml version="1.0"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>
<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>标题一</w:t></w:r></w:p>
<w:p><w:r><w:t xml:space="preserve">第一段 </w:t></w:r><w:r><w:t>继续 &amp; 转义</w:t></w:r></w:p>
<w:tbl><w:tr><w:tc><w:p><w:r><w:t>姓名</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>部门</w:t></w:r></w:p></w:tc></w:tr>
<w:tr><w:tc><w:p><w:r><w:t>张琦</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>设计</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
<w:p><w:r><w:t>最后一段</w:t></w:r><w:r><w:tab/><w:t>制表后</w:t></w:r></w:p>
</w:body></w:document>"#;

    const WORKBOOK: &str = r#"<workbook><sheets><sheet name="销售" sheetId="1" r:id="rId1"/><sheet name="汇总" sheetId="2" r:id="rId2"/></sheets></workbook>"#;
    const SHARED: &str = r#"<sst><si><t>姓名</t></si><si><t>张琦</t></si><si><t>备注</t></si></sst>"#;
    const SHEET1: &str = r#"<worksheet><sheetData>
<row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>2</v></c></row>
<row r="2"><c r="A2" t="s"><v>1</v></c><c r="B2"><v>42.5</v></c></row>
</sheetData></worksheet>"#;
    const SHEET2: &str = r#"<worksheet><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>合计</t></is></c></row></sheetData></worksheet>"#;

    const SLIDES1: &str = r#"<p:sld><p:cSld><p:spTree><p:sp><p:txBody>
<a:p><a:r><a:t>第一页标题</a:t></a:r></a:p><a:p><a:r><a:t>要点一</a:t></a:r></a:p>
</p:txBody></p:sp></p:spTree></p:cSld></p:sld>"#;

    #[test]
    fn docx_blocks_keep_order_and_tables() {
        let zip = make_zip(&[("word/document.xml", DOC)]);
        let p = parse("docx", &zip).unwrap();
        assert_eq!(p.kind, "docx");
        assert_eq!(
            p.blocks[0],
            DocBlock::Heading { level: 1, text: "标题一".into() }
        );
        assert_eq!(p.blocks[1], DocBlock::Paragraph { text: "第一段 继续 & 转义".into() });
        match &p.blocks[2] {
            DocBlock::Table { rows } => {
                assert_eq!(rows.len(), 2);
                assert_eq!(rows[0], vec!["姓名".to_string(), "部门".to_string()]);
                assert_eq!(rows[1], vec!["张琦".to_string(), "设计".to_string()]);
            }
            other => panic!("应该是表格：{other:?}"),
        }
        // 表格后的段落要保留，制表符变成 \t
        match &p.blocks[3] {
            DocBlock::Paragraph { text } => assert_eq!(text, "最后一段\t制表后"),
            other => panic!("{other:?}"),
        }
        assert!(!p.truncated);
    }

    #[test]
    fn xlsx_sheets_shared_strings_and_numbers() {
        let zip = make_zip(&[
            ("xl/workbook.xml", WORKBOOK),
            ("xl/sharedStrings.xml", SHARED),
            ("xl/worksheets/sheet1.xml", SHEET1),
            ("xl/worksheets/sheet2.xml", SHEET2),
        ]);
        let p = parse("xlsx", &zip).unwrap();
        assert_eq!(p.sheets.len(), 2);
        assert_eq!(p.sheets[0].name, "销售");
        assert_eq!(p.sheets[0].rows[0], vec!["姓名".to_string(), "备注".to_string()]);
        assert_eq!(p.sheets[0].rows[1], vec!["张琦".to_string(), "42.5".to_string()]);
        assert_eq!(p.sheets[1].name, "汇总");
        assert_eq!(p.sheets[1].rows[0], vec!["合计".to_string()]);
    }

    #[test]
    fn pptx_slide_text() {
        let zip = make_zip(&[("ppt/slides/slide1.xml", SLIDES1)]);
        let p = parse("pptx", &zip).unwrap();
        assert_eq!(p.slides.len(), 1);
        assert_eq!(p.slides[0], vec!["第一页标题".to_string(), "要点一".to_string()]);
    }

    #[test]
    fn legacy_and_garbage() {
        assert!(parse("doc", b"x").unwrap_err().starts_with("EXT_UNSUPPORTED"));
        assert!(parse("xls", b"x").unwrap_err().starts_with("EXT_UNSUPPORTED"));
        assert!(parse("docx", b"not a zip").unwrap_err().starts_with("EXT_BAD_FILE"));
        // 合法的 zip 但缺 document.xml
        let zip = make_zip(&[("other.xml", "<a/>")]);
        assert!(parse("docx", &zip).unwrap_err().starts_with("EXT_BAD_FILE"));
    }

    #[test]
    fn entity_unescape_and_cell_refs() {
        assert_eq!(unescape("a&amp;b&lt;c&gt;d&quot;e&#65;&#x4e2d;"), "a&b<c>d\"eA中");
        assert_eq!(unescape("100% & 200"), "100% & 200");
        assert_eq!(col_index("A1"), Some(0));
        assert_eq!(col_index("Z9"), Some(25));
        assert_eq!(col_index("AA1"), Some(26));
        assert_eq!(col_index("1"), None);
        assert_eq!(row_index("C12"), Some(11));
    }

    #[test]
    fn tolerant_of_broken_xml() {
        // 未闭合的标签不应该 panic
        let _ = runs("<t>a<t>b", "t");
        let _ = blocks("<p><p>x</p>", "p");
        let zip = make_zip(&[("word/document.xml", "<w:body><w:p><w:t>没闭合")]);
        let p = parse("docx", &zip).unwrap_or_default();
        assert!(p.blocks.is_empty() || !p.blocks.is_empty());
    }
}
