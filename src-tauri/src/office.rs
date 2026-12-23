//! Office 富内容只读预览。ZIP/XML 在本地解析，不访问文档里的外部地址。
//!
//! Word 保留段落、常用文字格式、列表、书签、链接、图片、表格及合并单元格；
//! Excel 保留多工作表、格式、公式结果、链接、图片及合并单元格；PowerPoint
//! 保留每页文字/形状的大致位置、图片、表格及链接。分页、字体度量与 Office
//! 专属对象不做像素级还原，无法显示的对象会明确提示。

mod docx;
mod pptx;
mod xlsx;
mod xml;

use base64::Engine;
use serde::Serialize;
use std::collections::HashSet;
use std::io::{Cursor, Read};
use zip::ZipArchive;

const MAX_XML_BYTES: u64 = 32 * 1024 * 1024;
const MAX_IMAGE_BYTES: usize = 8 * 1024 * 1024;
const MAX_TOTAL_IMAGE_BYTES: usize = 24 * 1024 * 1024;
const MAX_HTML_CHARS: usize = 12 * 1024 * 1024;

#[derive(Serialize, Debug, Default, PartialEq)]
pub struct Sheet {
    pub name: String,
    pub html: String,
}

#[derive(Serialize, Debug, Default, PartialEq)]
pub struct OfficePreview {
    /// docx | xlsx | pptx
    pub kind: String,
    /// docx 正文；pptx 不用此字段
    pub html: String,
    /// xlsx / pptx 每张表或每页的独立 HTML
    pub sheets: Vec<Sheet>,
    /// 是否因安全上限截断
    pub truncated: bool,
    /// 需要用户知道的边界（图表、嵌入对象等）
    pub warnings: Vec<String>,
}

pub(crate) struct Package {
    archive: ZipArchive<Cursor<Vec<u8>>>,
    names: HashSet<String>,
    image_bytes: usize,
    pub warnings: Vec<String>,
    pub truncated: bool,
}

impl Package {
    pub fn open(bytes: &[u8]) -> Option<Self> {
        let archive = ZipArchive::new(Cursor::new(bytes.to_vec())).ok()?;
        let names = archive.file_names().map(|s| s.to_string()).collect();
        Some(Self {
            archive,
            names,
            image_bytes: 0,
            warnings: Vec::new(),
            truncated: false,
        })
    }

    pub fn contains(&self, name: &str) -> bool {
        self.names.contains(name)
    }

    pub fn names(&self) -> impl Iterator<Item = &String> {
        self.names.iter()
    }

    pub fn text(&mut self, name: &str) -> Option<String> {
        let mut f = self.archive.by_name(name).ok()?;
        if f.size() > MAX_XML_BYTES {
            self.truncated = true;
            self.warnings.push(format!("{name} 超过预览大小上限"));
            return None;
        }
        let mut out = String::new();
        f.read_to_string(&mut out).ok()?;
        Some(out)
    }

    pub fn xml(&mut self, name: &str) -> Option<xml::Node> {
        xml::parse(&self.text(name)?)
    }

    /// 文档内嵌图片转 data URI；只接受浏览器可安全显示的位图，不执行 SVG 脚本。
    pub fn image(&mut self, name: &str) -> Option<String> {
        let mut f = self.archive.by_name(name).ok()?;
        let size = f.size() as usize;
        if size == 0
            || size > MAX_IMAGE_BYTES
            || self.image_bytes.saturating_add(size) > MAX_TOTAL_IMAGE_BYTES
        {
            self.truncated = true;
            self.warnings
                .push("部分图片超过预览大小上限，未显示".into());
            return None;
        }
        let mut bytes = Vec::with_capacity(size);
        f.read_to_end(&mut bytes).ok()?;
        let mime = match name.rsplit('.').next()?.to_ascii_lowercase().as_str() {
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            "webp" => "image/webp",
            "bmp" => "image/bmp",
            _ => {
                self.warnings
                    .push("部分 SVG/特殊格式图片未显示，请用系统程序查看".into());
                return None;
            }
        };
        self.image_bytes += size;
        Some(format!(
            "data:{mime};base64,{}",
            base64::engine::general_purpose::STANDARD.encode(bytes)
        ))
    }
}

pub(crate) fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// 只允许安全链接协议；文档里的 javascript:/file:/vbscript: 一律不生成可点击链接。
pub(crate) fn safe_href(raw: &str) -> Option<String> {
    let value = raw.trim();
    if value.is_empty() || value.chars().any(char::is_control) {
        return None;
    }
    let scheme = value.split_once(':').map(|(s, _)| s.to_ascii_lowercase());
    match scheme {
        Some(s) if matches!(s.as_str(), "http" | "https" | "mailto") => Some(escape(value)),
        Some(s) if s.starts_with('#') => None,
        None if value.starts_with('#') || value.starts_with('/') || value.starts_with('.') => {
            Some(escape(value))
        }
        None => Some(escape(value)),
        _ => None,
    }
}

pub(crate) fn attr<'a>(node: &'a xml::Node, key: &str) -> Option<&'a str> {
    node.attrs
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

pub(crate) fn descendants<'a>(node: &'a xml::Node, name: &'a str) -> Vec<&'a xml::Node> {
    let mut out = Vec::new();
    let mut stack = vec![node];
    while let Some(n) = stack.pop() {
        if n.name == *name {
            out.push(n);
        }
        stack.extend(n.children.iter().filter_map(|c| match c {
            xml::Content::Element(e) => Some(e),
            _ => None,
        }));
    }
    out
}

pub(crate) fn text(node: &xml::Node) -> String {
    let mut out = String::new();
    fn walk(node: &xml::Node, out: &mut String) {
        for c in &node.children {
            match c {
                xml::Content::Text(t) => out.push_str(t),
                xml::Content::Element(e) => walk(e, out),
            }
        }
    }
    walk(node, &mut out);
    out
}

/// Word 关系 ID → 目标。只解析包内关系，不发起网络请求。
pub(crate) fn relationships(
    pkg: &mut Package,
    path: &str,
) -> std::collections::HashMap<String, String> {
    let mut out = std::collections::HashMap::new();
    let Some(root) = pkg.xml(path) else {
        return out;
    };
    for rel in descendants(&root, "Relationship") {
        if let (Some(id), Some(target)) = (attr(rel, "Id"), attr(rel, "Target")) {
            if attr(rel, "TargetMode") != Some("External") {
                out.insert(id.to_string(), target.to_string());
            }
        }
    }
    out
}

/// 关系目标按 OPC 规则相对关系文件所在目录解析。
pub(crate) fn resolve_part(base: &str, target: &str) -> String {
    if target.starts_with('/') {
        return target.trim_start_matches('/').to_string();
    }
    let dir = base.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
    let mut parts: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();
    for seg in target.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

/// 解析入口。旧版 OLE 格式明确提示用系统程序打开。
pub fn parse(fmt: &str, bytes: &[u8]) -> Result<OfficePreview, String> {
    if matches!(fmt, "doc" | "xls" | "ppt") {
        return Err(format!("EXT_UNSUPPORTED:{fmt}"));
    }
    if !matches!(fmt, "docx" | "xlsx" | "pptx") {
        return Err(format!("EXT_UNSUPPORTED:{fmt}"));
    }
    let mut pkg = Package::open(bytes)
        .ok_or_else(|| "EXT_BAD_FILE:解不开这个文件（不是有效的 Office 文档？）".to_string())?;
    let mut out = match fmt {
        "docx" => docx::parse(&mut pkg),
        "xlsx" => xlsx::parse(&mut pkg),
        "pptx" => pptx::parse(&mut pkg),
        _ => unreachable!(),
    }
    .ok_or_else(|| "EXT_BAD_FILE:文档结构不完整或已损坏".to_string())?;
    out.truncated |= pkg.truncated;
    out.warnings.extend(pkg.warnings);
    if out.html.chars().count() > MAX_HTML_CHARS
        || out
            .sheets
            .iter()
            .any(|s| s.html.chars().count() > MAX_HTML_CHARS)
    {
        out.truncated = true;
        out.warnings.push("预览内容超过安全上限，已截断".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    use zip::write::ZipWriter;

    fn make_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut buf = Cursor::new(Vec::new());
        {
            let mut zw = ZipWriter::new(&mut buf);
            for (name, content) in entries {
                zw.start_file(*name, SimpleFileOptions::default()).unwrap();
                zw.write_all(content).unwrap();
            }
            zw.finish().unwrap();
        }
        buf.into_inner()
    }

    #[test]
    fn docx_rich_content_links_images_and_merged_cells() {
        let zip = make_zip(&[
            ("word/document.xml", r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><w:body>
            <w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>标题</w:t></w:r><w:hyperlink r:id="rId1"><w:r><w:t>官网</w:t></w:r></w:hyperlink></w:p>
            <w:p><w:r><w:t>粗体</w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>加粗</w:t></w:r><w:r><w:drawing><wp:inline xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"><a:blip xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" r:embed="rId2"/></wp:inline></w:drawing></w:r></w:p>
            <w:tbl><w:tr><w:tc><w:tcPr><w:gridSpan w:val="2"/></w:tcPr><w:p><w:r><w:t>合并表头</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:p><w:r><w:t>A</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>B</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
            </w:body></w:document>"#.as_bytes()),
            ("word/_rels/document.xml.rels", r#"<Relationships><Relationship Id="rId1" Type="hyperlink" Target="https://example.com" TargetMode="External"/><Relationship Id="rId2" Type="image" Target="media/a.png"/></Relationships>"#.as_bytes()),
            ("word/media/a.png", b"\x89PNG\r\n\x1a\nfake"),
        ]);
        let p = parse("docx", &zip).unwrap();
        assert!(p.html.contains("<h1"));
        assert!(
            p.html.contains("href=\"https://example.com\""),
            "{}",
            p.html
        );
        assert!(p.html.contains("data:image/png;base64,"));
        assert!(p.html.contains("colspan=\"2\""));
        assert!(p.html.contains("office-bold"));
    }

    #[test]
    fn xlsx_rich_content_merges_hyperlinks_and_images() {
        let zip = make_zip(&[
            ("xl/workbook.xml", r#"<workbook xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="销售" sheetId="1" r:id="rId1"/></sheets></workbook>"#.as_bytes()),
            ("xl/_rels/workbook.xml.rels", r#"<Relationships><Relationship Id="rId1" Type="worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#.as_bytes()),
            ("xl/worksheets/sheet1.xml", r#"<worksheet><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>合并</t></is></c></row><row r="2"><c r="A2" t="inlineStr"><is><t>42</t></is></c></row></sheetData><mergeCells count="1"><mergeCell ref="A1:B1"/></mergeCells><hyperlinks><hyperlink ref="A2" r:id="rId2"/></hyperlinks></worksheet>"#.as_bytes()),
            ("xl/worksheets/_rels/sheet1.xml.rels", r#"<Relationships><Relationship Id="rId2" Type="hyperlink" Target="https://example.com" TargetMode="External"/></Relationships>"#.as_bytes()),
        ]);
        let p = parse("xlsx", &zip).unwrap();
        assert_eq!(p.sheets.len(), 1);
        assert!(
            p.sheets[0].html.contains("rowspan=\"1\"")
                || p.sheets[0].html.contains("colspan=\"2\"")
        );
        assert!(p.sheets[0].html.contains("href=\"https://example.com\""));
    }

    #[test]
    fn pptx_images_tables_and_links() {
        let zip = make_zip(&[
            ("ppt/slides/slide1.xml", r#"<p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><p:cSld><p:spTree><p:sp><p:txBody><a:p><a:r><a:t>标题</a:t></a:r><a:r><a:rPr><a:hlinkClick r:id="rId1"/></a:rPr><a:t>链接</a:t></a:r></a:p></p:txBody></p:sp><p:pic><p:blipFill><a:blip r:embed="rId2"/></p:blipFill></p:pic><p:graphicFrame><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table"><a:tbl><a:tr><a:tc><a:txBody><a:p><a:r><a:t>单元格</a:t></a:r></a:p></a:txBody></a:tc></a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame></p:spTree></p:cSld></p:sld>"#.as_bytes()),
            ("ppt/slides/_rels/slide1.xml.rels", r#"<Relationships><Relationship Id="rId1" Type="hyperlink" Target="https://example.com" TargetMode="External"/><Relationship Id="rId2" Type="image" Target="../media/a.png"/></Relationships>"#.as_bytes()),
            ("ppt/media/a.png", b"\x89PNG\r\n\x1a\nfake"),
        ]);
        let p = parse("pptx", &zip).unwrap();
        assert_eq!(p.sheets.len(), 1);
        assert!(p.sheets[0].html.contains("data:image/png;base64,"));
        assert!(p.sheets[0].html.contains("<table"));
        assert!(p.sheets[0].html.contains("href=\"https://example.com\""));
    }

    #[test]
    fn safe_links_and_relationships() {
        assert_eq!(
            safe_href("https://example.com"),
            Some("https://example.com".into())
        );
        assert_eq!(safe_href("javascript:alert(1)"), None);
        assert_eq!(safe_href("#bookmark"), Some("#bookmark".into()));
        assert_eq!(
            resolve_part("word/document.xml", "media/a.png"),
            "word/media/a.png"
        );
        assert_eq!(
            resolve_part("ppt/slides/slide1.xml", "../media/a.png"),
            "ppt/media/a.png"
        );
        assert_eq!(escape("<a&b>"), "&lt;a&amp;b&gt;");
    }

    #[test]
    fn legacy_and_garbage() {
        for fmt in ["doc", "xls", "ppt"] {
            assert!(parse(fmt, b"x").unwrap_err().starts_with("EXT_UNSUPPORTED"));
        }
        assert!(parse("docx", b"not a zip")
            .unwrap_err()
            .starts_with("EXT_BAD_FILE"));
    }

    #[test]
    fn docx_vertical_merge_order_and_dangerous_link() {
        let zip = make_zip(&[
            ("word/document.xml", r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><w:body>
            <w:p><w:r><w:t>前文</w:t></w:r></w:p>
            <w:tbl><w:tr><w:tc><w:tcPr><w:vMerge w:val="restart"/></w:tcPr><w:p><w:r><w:t>跨行</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>B1</w:t></w:r></w:p></w:tc></w:tr>
            <w:tr><w:tc><w:tcPr><w:vMerge/></w:tcPr><w:p/></w:tc><w:tc><w:p><w:r><w:t>B2</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
            <w:p><w:hyperlink r:id="bad"><w:r><w:t>危险链接文字</w:t></w:r></w:hyperlink><w:r><w:t>后文</w:t></w:r></w:p>
            </w:body></w:document>"#.as_bytes()),
            ("word/_rels/document.xml.rels", r#"<Relationships><Relationship Id="bad" Type="hyperlink" Target="javascript:alert(1)" TargetMode="External"/></Relationships>"#.as_bytes()),
        ]);
        let p = parse("docx", &zip).unwrap();
        assert!(p.html.contains("rowspan=\"2\""));
        assert!(p.html.find("前文").unwrap() < p.html.find("跨行").unwrap());
        assert!(p.html.find("跨行").unwrap() < p.html.find("后文").unwrap());
        assert!(!p.html.contains("javascript:"));
        assert!(p.html.contains("危险链接文字"));
    }
}
