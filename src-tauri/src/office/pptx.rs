use super::*;
use std::collections::{HashMap, HashSet};

fn local_name(name: &str) -> &str {
    name.rsplit_once(':').map_or(name, |(_, local)| local)
}

fn child_local<'a>(node: &'a xml::Node, name: &str) -> Option<&'a xml::Node> {
    node.children.iter().find_map(|content| match content {
        xml::Content::Element(child) if local_name(&child.name) == name => Some(child),
        _ => None,
    })
}

fn children_local<'a>(node: &'a xml::Node, name: &'a str) -> impl Iterator<Item = &'a xml::Node> {
    node.children
        .iter()
        .filter_map(move |content| match content {
            xml::Content::Element(child) if local_name(&child.name) == name => Some(child),
            _ => None,
        })
}

const MAX_SLIDES: usize = 60;
const MAX_SHAPES: usize = 500;
const MAX_TABLE_ROWS: usize = 200;
const MAX_TABLE_COLS: usize = 60;
const MAX_TEXT_CHARS: usize = 20_000;

#[derive(Clone, Copy, Debug)]
struct Rect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

#[derive(Clone, Copy, Debug)]
struct GroupTransform {
    rect: Rect,
    child_x: f64,
    child_y: f64,
    child_w: f64,
    child_h: f64,
}

impl GroupTransform {
    fn map(self, rect: Rect) -> Rect {
        let sx = if self.child_w > 0.0 {
            self.rect.w / self.child_w
        } else {
            1.0
        };
        let sy = if self.child_h > 0.0 {
            self.rect.h / self.child_h
        } else {
            1.0
        };
        Rect {
            x: self.rect.x + (rect.x - self.child_x) * sx,
            y: self.rect.y + (rect.y - self.child_y) * sy,
            w: rect.w * sx,
            h: rect.h * sy,
        }
    }

    fn bounds(self) -> Rect {
        self.rect
    }
}

#[derive(Default)]
struct Relations {
    internal: HashMap<String, String>,
    external: HashMap<String, String>,
}

impl Relations {
    fn read(pkg: &mut Package, part: &str) -> Self {
        let mut out = Self::default();
        let Some(root) = pkg.xml(&rels_path(part)) else {
            return out;
        };
        for rel in descendants(&root, "Relationship") {
            let (Some(id), Some(target)) = (attr(rel, "Id"), attr(rel, "Target")) else {
                continue;
            };
            if attr(rel, "TargetMode") == Some("External") {
                out.external.insert(id.to_string(), target.to_string());
            } else {
                out.internal.insert(id.to_string(), target.to_string());
            }
        }
        out
    }

    fn part(&self, source: &str, id: &str) -> Option<String> {
        self.internal
            .get(id)
            .map(|target| resolve_part(source, target))
    }
}

struct Renderer<'a> {
    pkg: &'a mut Package,
    part: String,
    rels: Relations,
    width: f64,
    height: f64,
    shape_count: usize,
}

pub(crate) fn parse(pkg: &mut Package) -> Option<OfficePreview> {
    let presentation = pkg.xml("ppt/presentation.xml");
    let slide_size = presentation
        .as_ref()
        .and_then(|root| child_local(root, "sldSz"))
        .and_then(|node| attr(node, "cx").zip(attr(node, "cy")))
        .and_then(|(cx, cy)| {
            let w = cx.parse::<f64>().ok()?;
            let h = cy.parse::<f64>().ok()?;
            (w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0).then_some((w, h))
        })
        .unwrap_or((12_192_000.0, 6_858_000.0));
    let presentation_rels = Relations::read(pkg, "ppt/presentation.xml");
    let mut paths = Vec::new();
    if let Some(root) = &presentation {
        if let Some(list) = child_local(root, "sldIdLst") {
            for id in children_local(list, "sldId") {
                let Some(rid) = attr(id, "r:id") else {
                    continue;
                };
                if let Some(path) = presentation_rels.part("ppt/presentation.xml", rid) {
                    if pkg.contains(&path) {
                        paths.push(path);
                    }
                }
            }
        }
    }
    // 精简/损坏文件可能没有 presentation.xml，或缺少 sldIdLst；仅在这种情况下按数字顺序发现页面。
    if paths.is_empty() {
        let mut fallback: Vec<_> = pkg
            .names()
            .filter(|name| {
                name.starts_with("ppt/slides/slide")
                    && name.ends_with(".xml")
                    && !name.contains("/_rels/")
            })
            .cloned()
            .collect();
        fallback.sort_by(|a, b| slide_number(a).cmp(&slide_number(b)).then_with(|| a.cmp(b)));
        paths = fallback;
    }
    let mut seen = HashSet::new();
    paths.retain(|path| seen.insert(path.clone()));
    if paths.len() > MAX_SLIDES {
        paths.truncate(MAX_SLIDES);
        pkg.truncated = true;
        pkg.warnings
            .push("演示文稿超过 60 页，仅预览前 60 页".into());
    }
    if paths.is_empty() {
        return None;
    }

    let mut sheets = Vec::with_capacity(paths.len());
    for (index, path) in paths.into_iter().enumerate() {
        let Some(root) = pkg.xml(&path) else { continue };
        let rels = Relations::read(pkg, &path);
        let mut renderer = Renderer {
            pkg,
            part: path.clone(),
            rels,
            width: slide_size.0,
            height: slide_size.1,
            shape_count: 0,
        };
        let mut html = format!(
            "<section class=\"office-pptx-slide\" style=\"position:relative;width:100%;aspect-ratio:{} / {};overflow:hidden;isolation:isolate;background:#fff;color:#111\">",
            fmt_num(slide_size.0), fmt_num(slide_size.1)
        );
        renderer.render_background(&root, &mut html);
        if let Some(tree) = child_local(&root, "cSld").and_then(|node| child_local(node, "spTree"))
        {
            renderer.render_tree(tree, &mut html, None, None);
        } else {
            renderer.render_unhandled(&root, &mut html);
        }
        renderer.render_notes(&path, &mut html);
        html.push_str("</section>");
        sheets.push(Sheet {
            name: format!("第 {} 页", index + 1),
            html,
        });
    }
    Some(OfficePreview {
        kind: "pptx".into(),
        html: String::new(),
        sheets,
        truncated: pkg.truncated,
        warnings: pkg.warnings.clone(),
    })
}

fn rels_path(part: &str) -> String {
    let (dir, file) = part.rsplit_once('/').unwrap_or(("", part));
    if dir.is_empty() {
        format!("_rels/{file}.rels")
    } else {
        format!("{dir}/_rels/{file}.rels")
    }
}

fn slide_number(path: &str) -> u64 {
    path.rsplit_once("slide")
        .map(|(_, n)| n.trim_end_matches(".xml").parse().unwrap_or(0))
        .unwrap_or(0)
}

fn fmt_num(value: f64) -> String {
    let value = if value.is_finite() { value } else { 0.0 };
    format!("{value:.3}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_string()
}

fn number_attr(node: &xml::Node, key: &str) -> Option<f64> {
    attr(node, key)
        .and_then(|value| value.parse().ok())
        .filter(|value: &f64| value.is_finite())
}

fn xfrm(node: &xml::Node) -> Option<&xml::Node> {
    child_local(node, "spPr")
        .and_then(|n| child_local(n, "xfrm"))
        .or_else(|| child_local(node, "xfrm"))
        .or_else(|| child_local(node, "grpSpPr").and_then(|n| child_local(n, "xfrm")))
}

fn elements(node: &xml::Node) -> Vec<&xml::Node> {
    let mut out = Vec::new();
    let mut stack = vec![node];
    while let Some(node) = stack.pop() {
        out.push(node);
        stack.extend(node.children.iter().filter_map(|content| match content {
            xml::Content::Element(child) => Some(child),
            _ => None,
        }));
    }
    out
}

fn rect_from(node: &xml::Node) -> Option<Rect> {
    let transform = xfrm(node)?;
    let off = child_local(transform, "off")?;
    let ext = child_local(transform, "ext")?;
    Some(Rect {
        x: number_attr(off, "x")?,
        y: number_attr(off, "y")?,
        w: number_attr(ext, "cx")?,
        h: number_attr(ext, "cy")?,
    })
}

fn percent(value: f64, total: f64) -> String {
    let value = if value.is_finite() { value } else { 0.0 };
    let value = (value / total * 100.0).clamp(-100_000.0, 100_000.0);
    fmt_num(value)
}

fn rect_style(rect: Rect, width: f64, height: f64) -> String {
    format!(
        "position:absolute;left:{}%;top:{}%;width:{}%;height:{}%;box-sizing:border-box",
        percent(rect.x, width),
        percent(rect.y, height),
        percent(rect.w, width),
        percent(rect.h, height)
    )
}

impl Renderer<'_> {
    fn warn(&mut self, message: &str) {
        if !self.pkg.warnings.iter().any(|warning| warning == message) {
            self.pkg.warnings.push(message.into());
        }
    }

    fn render_background(&mut self, slide: &xml::Node, out: &mut String) {
        let Some(bg) = child_local(slide, "cSld").and_then(|node| child_local(node, "bg")) else {
            return;
        };
        if let Some(color) =
            elements(bg)
                .into_iter()
                .find_map(|node| match local_name(&node.name) {
                    "srgbClr" | "sysClr" => attr(node, "val").or_else(|| attr(node, "lastClr")),
                    _ => None,
                })
        {
            if let Some(color) = css_color(color) {
                out.push_str(&format!("<div class=\"office-pptx-background\" style=\"position:absolute;inset:0;background:{color}\"></div>"));
            }
        }
        if let Some(src) = elements(bg)
            .into_iter()
            .find_map(|node| child_local(node, "blip"))
            .and_then(|blip| self.image_source(blip))
        {
            out.push_str(&format!("<div class=\"office-pptx-background\" style=\"position:absolute;inset:0;background-image:url(&quot;{src}&quot;);background-size:cover;background-position:center\"></div>"));
        }
    }

    fn render_tree(
        &mut self,
        tree: &xml::Node,
        out: &mut String,
        group: Option<GroupTransform>,
        inherited: Option<Rect>,
    ) {
        if self.shape_count > MAX_SHAPES {
            return;
        }
        let fallback = inherited.or_else(|| group.map(GroupTransform::bounds));
        for content in &tree.children {
            let xml::Content::Element(node) = content else {
                continue;
            };
            let raw_rect = rect_from(node).or(fallback);
            let mapped_rect =
                raw_rect.map(|rect| group.map_or(rect, |transform| transform.map(rect)));
            match local_name(&node.name) {
                "sp" => self.render_shape(node, mapped_rect, out),
                "pic" => self.render_picture(node, mapped_rect, out),
                "graphicFrame" => self.render_graphic_frame(node, mapped_rect, out),
                "grpSp" => self.render_group(node, raw_rect, group, out),
                "cxnSp" => self.render_shape(node, mapped_rect, out),
                "contentPart" => self.unsupported(node, "嵌入内容（请用系统程序查看）", out),
                _ => self.render_unhandled(node, out),
            }
        }
    }

    fn render_shape(&mut self, node: &xml::Node, rect: Option<Rect>, out: &mut String) {
        if !self.take_shape(node, out) {
            return;
        }
        if !elements(node)
            .into_iter()
            .all(|node| local_name(&node.name) != "oleObj")
        {
            self.unsupported(node, "嵌入对象（请用系统程序查看）", out);
            return;
        }
        let style = rect
            .map(|rect| rect_style(rect, self.width, self.height))
            .unwrap_or_else(|| "position:absolute;left:0;top:0;width:100%".into());
        out.push_str(&format!(
            "<div class=\"office-pptx-shape\" style=\"{style}\">"
        ));
        if let Some(body) = child_local(node, "txBody") {
            self.render_text_body(body, out);
        }
        self.render_unhandled(node, out);
        out.push_str("</div>");
    }

    fn render_group(
        &mut self,
        node: &xml::Node,
        rect: Option<Rect>,
        parent: Option<GroupTransform>,
        out: &mut String,
    ) {
        if !self.take_shape(node, out) {
            return;
        }
        let Some(rect) = rect else {
            self.render_unhandled(node, out);
            return;
        };
        let rect = parent.map_or(rect, |group| group.map(rect));
        let group_xfrm = xfrm(node);
        let mut transform = GroupTransform {
            rect,
            child_x: 0.0,
            child_y: 0.0,
            child_w: rect.w,
            child_h: rect.h,
        };
        if let Some(group_xfrm) = group_xfrm {
            if let Some(ch_off) = child_local(group_xfrm, "chOff") {
                transform.child_x = number_attr(ch_off, "x").unwrap_or(0.0);
                transform.child_y = number_attr(ch_off, "y").unwrap_or(0.0);
            }
            if let Some(ch_ext) = child_local(group_xfrm, "chExt") {
                transform.child_w = number_attr(ch_ext, "cx").unwrap_or(transform.child_w);
                transform.child_h = number_attr(ch_ext, "cy").unwrap_or(transform.child_h);
            }
        }
        if let Some(tree) = child_local(node, "spTree") {
            self.render_tree(tree, out, Some(transform), None);
        } else {
            self.render_tree(node, out, Some(transform), None);
        }
    }

    fn take_shape(&mut self, _node: &xml::Node, out: &mut String) -> bool {
        self.shape_count += 1;
        if self.shape_count > MAX_SHAPES {
            self.pkg.truncated = true;
            self.warn("单页形状超过 500 个，超出的形状未显示");
            if self.shape_count == MAX_SHAPES + 1 {
                out.push_str(
                    "<div class=\"office-unsupported\">此页后续形状因预览上限未显示</div>",
                );
            }
            return false;
        }
        true
    }

    fn render_picture(&mut self, node: &xml::Node, rect: Option<Rect>, out: &mut String) {
        if !self.take_shape(node, out) {
            return;
        }
        let style = rect
            .map(|rect| rect_style(rect, self.width, self.height))
            .unwrap_or_else(|| "position:absolute;left:0;top:0;width:40%;height:30%".into());
        let Some(src) = elements(node)
            .into_iter()
            .find_map(|n| child_local(n, "blip"))
            .and_then(|blip| self.image_source(blip))
        else {
            out.push_str(&format!("<div class=\"office-unsupported\" style=\"{style}\">图片无法显示（格式、大小或外部资源受限）</div>"));
            return;
        };
        let alt = elements(node)
            .into_iter()
            .find_map(|n| child_local(n, "cNvPr"))
            .and_then(|n| attr(n, "descr").or_else(|| attr(n, "name")))
            .unwrap_or("演示文稿图片");
        let crop = elements(node)
            .into_iter()
            .find_map(|n| child_local(n, "srcRect"))
            .map(|crop| {
                let top =
                    number_attr(crop, "t").unwrap_or(0.0).clamp(0.0, 100_000.0) / 100_000.0 * 100.0;
                let right =
                    number_attr(crop, "r").unwrap_or(0.0).clamp(0.0, 100_000.0) / 100_000.0 * 100.0;
                let bottom =
                    number_attr(crop, "b").unwrap_or(0.0).clamp(0.0, 100_000.0) / 100_000.0 * 100.0;
                let left =
                    number_attr(crop, "l").unwrap_or(0.0).clamp(0.0, 100_000.0) / 100_000.0 * 100.0;
                format!(
                    ";clip-path:inset({}% {}% {}% {}%)",
                    fmt_num(top),
                    fmt_num(right),
                    fmt_num(bottom),
                    fmt_num(left)
                )
            })
            .unwrap_or_default();
        out.push_str(&format!("<div class=\"office-pptx-picture\" style=\"{style};overflow:hidden\"><img src=\"{src}\" alt=\"{}\" style=\"display:block;width:100%;height:100%;object-fit:fill{crop}\"></div>", escape(alt)));
    }

    fn image_source(&mut self, blip: &xml::Node) -> Option<String> {
        let rid = attr(blip, "r:embed")?;
        let path = self.rels.part(&self.part, rid)?;
        if path
            .rsplit('.')
            .next()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("svg"))
        {
            self.warn("部分 SVG/特殊格式图片未显示，请用系统程序查看");
        }
        self.pkg.image(&path)
    }

    fn render_graphic_frame(&mut self, node: &xml::Node, rect: Option<Rect>, out: &mut String) {
        if !self.take_shape(node, out) {
            return;
        }
        let table = elements(node)
            .into_iter()
            .find(|n| local_name(&n.name) == "tbl");
        if let Some(table) = table {
            self.render_table(table, rect, out);
            return;
        }
        let descendants = elements(node);
        if descendants.iter().any(|node| {
            matches!(
                local_name(&node.name),
                "videoFile" | "audioFile" | "wavAudioFile"
            )
        }) {
            let label = if descendants
                .iter()
                .any(|node| matches!(local_name(&node.name), "audioFile" | "wavAudioFile"))
                && !descendants
                    .iter()
                    .any(|node| local_name(&node.name) == "videoFile")
            {
                "音频（预览不播放媒体）"
            } else {
                "视频（预览不播放媒体）"
            };
            self.unsupported(node, label, out);
            return;
        }
        let uri = descendants
            .iter()
            .find_map(|n| child_local(n, "graphicData"))
            .and_then(|n| attr(n, "uri"))
            .unwrap_or_default();
        if uri.ends_with("/chart") || descendants.iter().any(|n| local_name(&n.name) == "chart") {
            self.unsupported(node, "图表（请用系统程序查看）", out);
        } else if uri.contains("diagram")
            || descendants.iter().any(|n| {
                local_name(&n.name) == "relIds" && n.attrs.iter().any(|(key, _)| key == "dm")
            })
        {
            self.unsupported(node, "SmartArt 图形（请用系统程序查看）", out);
        } else if uri.contains("oleObject")
            || descendants.iter().any(|n| local_name(&n.name) == "oleObj")
        {
            self.unsupported(node, "嵌入对象（请用系统程序查看）", out);
        } else {
            self.unsupported(node, "特殊图形对象（请用系统程序查看）", out);
        }
    }

    fn unsupported(&mut self, node: &xml::Node, label: &str, out: &mut String) {
        let lower = label.to_ascii_lowercase();
        let warning = if lower.starts_with("图表") {
            "演示文稿含图表，预览仅显示提示"
        } else if lower.starts_with("smartart") {
            "演示文稿含 SmartArt，预览仅显示提示"
        } else if lower.starts_with("嵌入") {
            "演示文稿含嵌入对象，预览仅显示提示"
        } else if lower.starts_with("视频") {
            "演示文稿含视频，预览不播放媒体"
        } else if lower.starts_with("音频") {
            "演示文稿含音频，预览不播放媒体"
        } else {
            "演示文稿含部分特殊对象，请用系统程序查看"
        };
        self.warn(warning);
        let _ = node;
        out.push_str(&format!("<div class=\"office-unsupported\" style=\"padding:.3em;border:1px dashed #bbb\">📎 {}</div>", escape(label)));
    }

    fn render_unhandled(&mut self, node: &xml::Node, out: &mut String) {
        let _ = node;
        for child in elements(node) {
            match local_name(&child.name) {
                "videoFile" | "audioFile" | "media" if child.name != "media" => {
                    let label = if local_name(&child.name) == "videoFile" {
                        "视频（预览不播放媒体）"
                    } else {
                        "音频（预览不播放媒体）"
                    };
                    self.unsupported(child, label, out);
                }
                "wavAudioFile" => self.unsupported(child, "音频（预览不播放媒体）", out),
                _ => {}
            }
        }
    }

    fn render_text_body(&mut self, body: &xml::Node, out: &mut String) {
        let anchor = child_local(body, "bodyPr")
            .and_then(|node| attr(node, "anchor"))
            .unwrap_or("t");
        let justify = match anchor {
            "ctr" => "center",
            "b" => "flex-end",
            "just" | "dist" => "space-between",
            _ => "flex-start",
        };
        out.push_str(&format!("<div class=\"office-pptx-text\" style=\"height:100%;display:flex;flex-direction:column;justify-content:{justify};overflow:hidden;padding:.15em .25em;box-sizing:border-box\">"));
        for paragraph in children_local(body, "p") {
            self.render_paragraph(paragraph, out);
        }
        out.push_str("</div>");
    }

    fn render_paragraph(&mut self, paragraph: &xml::Node, out: &mut String) {
        let props = child_local(paragraph, "pPr");
        let default_run = props.and_then(|node| child_local(node, "defRPr"));
        let align = props.and_then(|node| attr(node, "algn"));
        let text_align = match align {
            Some("ctr") => "center",
            Some("r") => "right",
            Some("just") => "justify",
            _ => "left",
        };
        let level = props
            .and_then(|node| attr(node, "lvl"))
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(0)
            .min(8);
        let indent = props
            .and_then(|node| number_attr(node, "marL"))
            .unwrap_or(0.0)
            .max(level as f64 * 342_900.0)
            / 914_400.0;
        let hanging = props
            .and_then(|node| number_attr(node, "indent"))
            .unwrap_or(0.0)
            / 914_400.0;
        let spacing = props
            .and_then(|node| child_local(node, "lnSpc"))
            .and_then(|node| child_local(node, "spcPct"))
            .and_then(|node| number_attr(node, "val"))
            .map(|value| value / 100_000.0)
            .filter(|v| *v > 0.0 && *v <= 5.0);
        let bullet = props.and_then(|node| {
            if child_local(node, "buNone").is_some() {
                return None;
            }
            if let Some(char) = child_local(node, "buChar") {
                return attr(char, "char").map(str::to_string);
            }
            if child_local(node, "buAutoNum").is_some() {
                return Some("•".into());
            }
            None
        });
        let mut style = format!(
            "margin:0 0 .25em;text-align:{text_align};padding-left:{}em;text-indent:{}em",
            fmt_num(indent),
            fmt_num(hanging)
        );
        if let Some(spacing) = spacing {
            style.push_str(&format!(";line-height:{spacing}"));
        }
        out.push_str(&format!(
            "<p class=\"office-pptx-paragraph\" style=\"{style}\">"
        ));
        if let Some(bullet) = bullet {
            out.push_str(&format!("<span class=\"office-pptx-bullet\" style=\"display:inline-block;min-width:1em;margin-left:{}em\">{}</span>",
                fmt_num(-indent.min(1.0)), escape(&bullet)));
        }
        let mut count = 0usize;
        let mut text_chars = 0usize;
        for content in &paragraph.children {
            if text_chars >= MAX_TEXT_CHARS {
                break;
            }
            let xml::Content::Element(child) = content else {
                continue;
            };
            match local_name(&child.name) {
                "r" => text_chars += self.render_run(child, default_run, out, &mut count),
                "br" => {
                    out.push_str("<br>");
                    count += 1;
                }
                "fld" => {
                    let mut field = String::new();
                    let mut field_count = 0;
                    text_chars +=
                        self.render_field(child, default_run, &mut field, &mut field_count);
                    out.push_str(&field);
                    count += field_count;
                }
                "endParaRPr" | "pPr" => {}
                _ => self.render_unhandled(child, out),
            }
        }
        if count == 0 && text_chars == 0 {
            out.push_str("<br>");
        }
        if text_chars > MAX_TEXT_CHARS {
            self.pkg.truncated = true;
            self.warn("部分文本框文字过长，已截断");
        }
        out.push_str("</p>");
    }

    fn render_field(
        &mut self,
        field: &xml::Node,
        default: Option<&xml::Node>,
        out: &mut String,
        count: &mut usize,
    ) -> usize {
        let mut chars = 0;
        for content in &field.children {
            let xml::Content::Element(child) = content else {
                continue;
            };
            if local_name(&child.name) == "r" {
                chars += self.render_run(child, default, out, count);
            }
        }
        chars
    }

    fn render_run(
        &mut self,
        run: &xml::Node,
        default: Option<&xml::Node>,
        out: &mut String,
        count: &mut usize,
    ) -> usize {
        *count += 1;
        let props = child_local(run, "rPr");
        let style = run_style(props, default);
        let style = if style.is_empty() {
            String::new()
        } else {
            format!(" style=\"{style}\"")
        };
        out.push_str(&format!("<span class=\"office-pptx-run\"{style}>"));
        let mut chars = 0;
        let href = props
            .and_then(|node| child_local(node, "hlinkClick"))
            .and_then(|node| attr(node, "r:id"))
            .and_then(|id| self.rels.external.get(id))
            .and_then(|target| safe_href(target));
        if let Some(ref href) = href {
            out.push_str(&format!("<a class=\"office-link\" href=\"{href}\" target=\"_blank\" rel=\"noopener noreferrer\">"));
        }
        for content in &run.children {
            let xml::Content::Element(child) = content else {
                continue;
            };
            match local_name(&child.name) {
                "t" => {
                    let value = text(child);
                    chars += value.chars().count();
                    if chars <= MAX_TEXT_CHARS {
                        out.push_str(&escape(&value));
                    }
                }
                "br" => out.push_str("<br>"),
                "drawing" => {
                    if let Some(src) = elements(child)
                        .into_iter()
                        .find_map(|node| child_local(node, "blip"))
                        .and_then(|blip| self.image_source(blip))
                    {
                        out.push_str(&format!("<img class=\"office-image\" src=\"{src}\" alt=\"内嵌图片\" style=\"max-width:100%;max-height:1.5em\">"));
                    }
                }
                _ => self.render_unhandled(child, out),
            }
        }
        if href_exists(props) && href.is_none() {
            self.warn("部分超链接协议不安全或指向包内页面，已显示为普通文字");
        }
        if href.is_some() {
            out.push_str("</a>");
        }
        out.push_str("</span>");
        chars
    }

    fn render_table(&mut self, node: &xml::Node, rect: Option<Rect>, out: &mut String) {
        let style = rect
            .map(|rect| format!("{};padding:1%", rect_style(rect, self.width, self.height)))
            .unwrap_or_else(|| {
                "position:absolute;left:5%;top:10%;width:90%;height:60%;padding:1%".into()
            });
        out.push_str(&format!("<div class=\"office-pptx-table-wrap\" style=\"{style}\"><table class=\"office-table\" style=\"width:100%;height:100%;border-collapse:collapse;table-layout:fixed\">"));
        let grid_widths: Vec<f64> = child_local(node, "tblGrid")
            .map(|grid| {
                children_local(grid, "gridCol")
                    .filter_map(|col| number_attr(col, "w"))
                    .collect()
            })
            .unwrap_or_default();
        let total_width: f64 = grid_widths.iter().sum();
        let rows: Vec<_> = children_local(node, "tr").take(MAX_TABLE_ROWS).collect();
        if children_local(node, "tr").count() > MAX_TABLE_ROWS {
            self.pkg.truncated = true;
            self.warn("表格行数超过预览上限，已截断");
        }
        let mut occupied = vec![vec![false; MAX_TABLE_COLS]; rows.len()];
        let mut cell_count = 0usize;
        for (row_index, row) in rows.iter().enumerate() {
            out.push_str("<tr>");
            let mut column = 0usize;
            for cell in children_local(row, "tc") {
                while column < MAX_TABLE_COLS && occupied[row_index][column] {
                    column += 1;
                }
                if column >= MAX_TABLE_COLS {
                    self.pkg.truncated = true;
                    self.warn("表格列数超过预览上限，已截断");
                    break;
                }
                cell_count += 1;
                if cell_count > MAX_TABLE_COLS * MAX_TABLE_ROWS {
                    self.pkg.truncated = true;
                    self.warn("表格单元格超过预览上限，已截断");
                    break;
                }
                let col_span = child_local(cell, "tcPr")
                    .and_then(|props| child_local(props, "gridSpan"))
                    .and_then(|span| attr(span, "colSpan"))
                    .and_then(|value| value.parse::<usize>().ok())
                    .filter(|span| *span > 0)
                    .unwrap_or(1)
                    .min(MAX_TABLE_COLS - column);
                let row_span = child_local(cell, "tcPr")
                    .and_then(|props| child_local(props, "rowSpan"))
                    .and_then(|span| attr(span, "rowSpan"))
                    .and_then(|value| value.parse::<usize>().ok())
                    .filter(|span| *span > 0)
                    .unwrap_or_else(|| {
                        let props = child_local(cell, "tcPr");
                        if props
                            .and_then(|p| child_local(p, "vMerge"))
                            .is_some_and(|merge| attr(merge, "val") != Some("0"))
                        {
                            let mut span = 1;
                            for next in rows.iter().skip(row_index + 1) {
                                let mut candidate_column = 0usize;
                                let mut next_cell = None;
                                for content in &next.children {
                                    let xml::Content::Element(candidate) = content else {
                                        continue;
                                    };
                                    if local_name(&candidate.name) != "tc" {
                                        continue;
                                    }
                                    if candidate_column == column {
                                        next_cell = Some(candidate);
                                        break;
                                    }
                                    candidate_column += child_local(candidate, "tcPr")
                                        .and_then(|p| child_local(p, "gridSpan"))
                                        .and_then(|s| attr(s, "colSpan"))
                                        .and_then(|v| v.parse::<usize>().ok())
                                        .unwrap_or(1);
                                }
                                if next_cell.is_some_and(|next| {
                                    child_local(next, "tcPr")
                                        .and_then(|p| child_local(p, "vMerge"))
                                        .is_some()
                                }) {
                                    span += 1;
                                } else {
                                    break;
                                }
                            }
                            span
                        } else {
                            1
                        }
                    })
                    .min(rows.len().saturating_sub(row_index));
                let skip_origin = child_local(cell, "tcPr")
                    .and_then(|props| child_local(props, "vMerge"))
                    .is_some_and(|merge| attr(merge, "val") == Some("0"));
                if row_span > 1 && !skip_origin {
                    for r in row_index..(row_index + row_span).min(rows.len()) {
                        for c in column..(column + col_span).min(MAX_TABLE_COLS) {
                            occupied[r][c] = true;
                        }
                    }
                } else {
                    for c in column..(column + col_span).min(MAX_TABLE_COLS) {
                        occupied[row_index][c] = true;
                    }
                }
                let colspan = if col_span > 1 {
                    format!(" colspan=\"{col_span}\"")
                } else {
                    String::new()
                };
                let rowspan = if row_span > 1 && !skip_origin {
                    format!(" rowspan=\"{row_span}\"")
                } else {
                    String::new()
                };
                let mut width = String::new();
                if column < grid_widths.len() && total_width > 0.0 {
                    let cell_width: f64 = grid_widths
                        [column..(column + col_span).min(grid_widths.len())]
                        .iter()
                        .sum();
                    width = format!(";width:{}%", fmt_num(cell_width / total_width * 100.0));
                }
                out.push_str(&format!("<td{colspan}{rowspan} style=\"border:1px solid #bbb;padding:.25em;vertical-align:top;overflow:hidden{width}\">"));
                if !skip_origin {
                    if let Some(body) = child_local(cell, "txBody") {
                        for paragraph in children_local(body, "p") {
                            self.render_paragraph(paragraph, out);
                        }
                    }
                }
                out.push_str("</td>");
                column += col_span;
            }
            out.push_str("</tr>");
        }
        out.push_str("</table></div>");
    }

    fn render_notes(&mut self, slide_part: &str, out: &mut String) {
        // 关系类型不在通用内部关系表中；直接枚举 notesSlide 目标，避免把图片当作备注。
        let notes = self.pkg.xml(&rels_path(slide_part)).and_then(|root| {
            descendants(&root, "Relationship")
                .into_iter()
                .find_map(|rel| {
                    if attr(rel, "Type")
                        .is_some_and(|kind| kind == "notesSlide" || kind.ends_with("/notesSlide"))
                    {
                        attr(rel, "Id").and_then(|id| self.rels.part(slide_part, id))
                    } else {
                        None
                    }
                })
        });
        let Some(notes) = notes else { return };
        let Some(root) = self.pkg.xml(&notes) else {
            return;
        };
        let Some(tree) = child_local(&root, "cSld").and_then(|node| child_local(node, "spTree"))
        else {
            return;
        };
        let mut body = String::new();
        let mut count = 0;
        for shape in elements(tree)
            .into_iter()
            .filter(|node| local_name(&node.name) == "sp")
        {
            if let Some(text_body) = child_local(shape, "txBody") {
                count += 1;
                if count > MAX_SHAPES {
                    break;
                }
                self.render_text_body(text_body, &mut body);
            }
        }
        if count > MAX_SHAPES {
            self.pkg.truncated = true;
            self.warn("备注形状超过预览上限，已截断");
        }
        if !body.is_empty() {
            out.push_str(&format!("<details class=\"office-notes\" style=\"position:absolute;left:0;right:0;bottom:0;max-height:45%;overflow:auto;background:rgba(255,255,255,.94);border-top:1px solid #ccc;padding:.4em;font-size:12px\"><summary>备注</summary>{body}</details>"));
        }
    }
}

fn href_exists(props: Option<&xml::Node>) -> bool {
    props.is_some_and(|props| child_local(props, "hlinkClick").is_some())
}

fn css_color(value: &str) -> Option<String> {
    let value = value.trim().trim_start_matches('#');
    if value.len() == 6 && value.chars().all(|c| c.is_ascii_hexdigit()) {
        return Some(format!("#{value}"));
    }
    let named = match value.to_ascii_lowercase().as_str() {
        "black" => "000000",
        "white" => "ffffff",
        "red" => "ff0000",
        "blue" => "0000ff",
        "green" => "008000",
        "gray" | "grey" => "808080",
        "yellow" => "ffff00",
        "orange" => "ffa500",
        "purple" => "800080",
        _ => return None,
    };
    Some(format!("#{named}"))
}

fn run_style(run: Option<&xml::Node>, default: Option<&xml::Node>) -> String {
    let property = |name: &str, attr_name: &str| {
        run.and_then(|node| child_local(node, name))
            .and_then(|n| attr(n, attr_name))
            .or_else(|| {
                default
                    .and_then(|node| child_local(node, name))
                    .and_then(|n| attr(n, attr_name))
            })
    };
    let flag = |name: &str| {
        run.and_then(|node| child_local(node, name))
            .map(|node| attr(node, "val") != Some("0"))
            .or_else(|| {
                default
                    .and_then(|node| child_local(node, name))
                    .map(|node| attr(node, "val") != Some("0"))
            })
            .unwrap_or(false)
    };
    let mut styles = Vec::new();
    if flag("b") {
        styles.push("font-weight:bold".into());
    }
    if flag("i") {
        styles.push("font-style:italic".into());
    }
    if flag("u") {
        styles.push("text-decoration:underline".into());
    }
    if flag("strike") || flag("dstrike") {
        styles.push("text-decoration:line-through".into());
    }
    if let Some(typeface) = property("latin", "typeface").filter(|value| !value.is_empty()) {
        // 字体名不是 CSS 自由输入区：拒绝引号、分号、括号等，仅保留安全字符。
        if typeface
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '+' | ',' | '.'))
        {
            styles.push(format!("font-family:'{}'", typeface.replace('\'', "")));
        }
    }
    if let Some(size) = property("sz", "val")
        .and_then(|value| value.parse::<f64>().ok())
        .filter(|size| *size > 0.0 && *size <= 100_000.0)
    {
        styles.push(format!("font-size:{:.2}pt", size / 100.0));
    }
    if let Some(color) = run
        .and_then(|node| child_local(node, "solidFill"))
        .and_then(|fill| child_local(fill, "srgbClr"))
        .or_else(|| {
            default
                .and_then(|node| child_local(node, "solidFill"))
                .and_then(|fill| child_local(fill, "srgbClr"))
        })
        .and_then(|node| attr(node, "val"))
        .and_then(css_color)
    {
        styles.push(format!("color:{color}"));
    }
    let _ = run;
    styles.join(";")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let cursor = std::io::Cursor::new(Vec::new());
        let mut writer = ZipWriter::new(cursor);
        for (name, bytes) in entries {
            writer
                .start_file(*name, SimpleFileOptions::default())
                .unwrap();
            writer.write_all(bytes).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    fn parse_entries(entries: Vec<(&str, &[u8])>) -> OfficePreview {
        let bytes = zip(&entries);
        let mut pkg = Package::open(&bytes).unwrap();
        parse(&mut pkg).unwrap()
    }

    const PRESENTATION: &str = r#"<p:presentation xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><p:sldSz cx="12192000" cy="6858000"/><p:sldIdLst><p:sldId id="256" r:id="rSecond"/><p:sldId id="257" r:id="rFirst"/></p:sldIdLst></p:presentation>"#;
    const PRESENTATION_RELS: &str = r#"<Relationships><Relationship Id="rFirst" Type="slide" Target="slides/slide1.xml"/><Relationship Id="rSecond" Type="slide" Target="slides/slide2.xml"/></Relationships>"#;
    const SLIDE_PREFIX: &str = r#"<p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><p:cSld><p:spTree>"#;

    fn slide_xml(body: &str) -> String {
        format!("{SLIDE_PREFIX}{body}</p:spTree></p:cSld></p:sld>")
    }

    #[test]
    fn images_include_background_and_crop() {
        let content = slide_xml(r#"<p:pic><p:nvPicPr><p:cNvPr name="图" descr="山 &lt;水"/></p:nvPicPr><p:blipFill><a:blip r:embed="rImage"/><a:srcRect l="10000" r="10000"/></p:blipFill></p:pic>"#)
            .replacen("<p:cSld>", "<p:cSld><p:bg><p:bgPr><a:solidFill><a:srgbClr val=\"112233\"/></a:solidFill><a:blipFill><a:blip r:embed=\"rImage\"/></a:blipFill></p:bgPr></p:bg>", 1);
        let preview = parse_entries(vec![
            ("ppt/presentation.xml", PRESENTATION.as_bytes()),
            ("ppt/_rels/presentation.xml.rels", PRESENTATION_RELS.as_bytes()),
            ("ppt/slides/slide1.xml", content.as_bytes()),
            ("ppt/slides/slide2.xml", slide_xml("").as_bytes()),
            ("ppt/slides/_rels/slide1.xml.rels", br#"<Relationships><Relationship Id="rImage" Type="image" Target="../media/a.png"/></Relationships>"#),
            ("ppt/media/a.png", b"\x89PNG\r\n\x1a\nfake"),
        ]);
        let html = &preview.sheets[1].html;
        assert!(html.contains("data:image/png;base64,"));
        assert!(html.contains("alt=\"山 &lt;水\""));
        assert!(html.contains("clip-path:inset(0% 10% 0% 10%)"), "{html}");
        assert!(html.contains("background:#112233"));
        assert!(html.contains("background-image:url"));
    }

    #[test]
    fn table_merges_are_preserved() {
        let content = slide_xml(
            r#"<p:graphicFrame><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table"><a:tbl><a:tr><a:tc><a:tcPr><a:gridSpan colSpan="2"/></a:tcPr><a:txBody><a:p><a:r><a:t>合并 &amp; 标题</a:t></a:r></a:p></a:txBody></a:tc></a:tr><a:tr><a:tc><a:txBody><a:p><a:r><a:t>A</a:t></a:r></a:p></a:txBody></a:tc><a:tc><a:txBody><a:p><a:r><a:t>B</a:t></a:r></a:p></a:txBody></a:tc></a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame>"#,
        );
        let preview = parse_entries(vec![
            ("ppt/presentation.xml", PRESENTATION.as_bytes()),
            (
                "ppt/_rels/presentation.xml.rels",
                PRESENTATION_RELS.as_bytes(),
            ),
            ("ppt/slides/slide1.xml", content.as_bytes()),
            ("ppt/slides/slide2.xml", slide_xml("").as_bytes()),
        ]);
        assert!(preview.sheets[1].html.contains("<table"));
        assert!(preview.sheets[1].html.contains("colspan=\"2\""));
        assert!(preview.sheets[1].html.contains("合并 &amp; 标题"));
    }

    #[test]
    fn hyperlinks_use_only_safe_hrefs_and_text_is_escaped() {
        let content = slide_xml(
            r#"<p:sp><p:txBody><a:p><a:r><a:rPr><a:hlinkClick r:id="rGood"/></a:rPr><a:t>官网</a:t></a:r><a:r><a:rPr><a:hlinkClick r:id="rBad"/></a:rPr><a:t>&lt;script&gt;</a:t></a:r></a:p></p:txBody></p:sp>"#,
        );
        let preview = parse_entries(vec![
            ("ppt/presentation.xml", PRESENTATION.as_bytes()),
            ("ppt/_rels/presentation.xml.rels", PRESENTATION_RELS.as_bytes()),
            ("ppt/slides/slide1.xml", content.as_bytes()),
            ("ppt/slides/slide2.xml", slide_xml("").as_bytes()),
            ("ppt/slides/_rels/slide1.xml.rels", br#"<Relationships><Relationship Id="rGood" Type="hyperlink" Target="https://example.com?a=1&amp;b=2" TargetMode="External"/><Relationship Id="rBad" Type="hyperlink" Target="javascript:alert(1)" TargetMode="External"/></Relationships>"#),
        ]);
        let html = &preview.sheets[1].html;
        assert!(html.contains("href=\"https://example.com?a=1&amp;b=2\""));
        assert!(!html.contains("javascript:"));
        assert!(html.contains("&lt;script&gt;"), "{html}");
        assert!(!html.contains("<script>"));
        assert!(preview
            .warnings
            .iter()
            .any(|warning| warning.contains("超链接")));
    }

    #[test]
    fn positioning_aspect_ratio_group_transform_and_text_formatting() {
        let content = slide_xml(
            r#"<p:grpSp><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="12192000" cy="6858000"/><a:chOff x="0" y="0"/><a:chExt cx="100" cy="100"/></a:xfrm></p:grpSpPr><p:sp><p:spPr><a:xfrm><a:off x="25" y="25"/><a:ext cx="50" cy="50"/></a:xfrm></p:spPr><p:txBody><a:p><a:pPr algn="ctr"><a:buChar char="•"/><a:defRPr><a:sz val="2400"/></a:defRPr></a:pPr><a:r><a:rPr><a:b/><a:i/><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></a:rPr><a:t>标题</a:t></a:r></a:p></p:txBody></p:sp></p:grpSp>"#,
        );
        let preview = parse_entries(vec![
            ("ppt/presentation.xml", PRESENTATION.as_bytes()),
            (
                "ppt/_rels/presentation.xml.rels",
                PRESENTATION_RELS.as_bytes(),
            ),
            ("ppt/slides/slide1.xml", content.as_bytes()),
            ("ppt/slides/slide2.xml", slide_xml("").as_bytes()),
        ]);
        let html = &preview.sheets[1].html;
        assert!(html.contains("aspect-ratio:12192000 / 6858000"));
        assert!(
            html.contains("left:25%;top:25%;width:50%;height:50%"),
            "{html}"
        );
        assert!(html.contains("text-align:center"), "{html}");
        assert!(html.contains("•"));
        assert!(html.contains("font-size:24.00pt"));
        assert!(html.contains("font-weight:bold"));
        assert!(html.contains("font-style:italic"));
        assert!(html.contains("color:#FF0000"));
    }

    #[test]
    fn slide_order_comes_from_presentation_relationships() {
        let first = slide_xml(
            r#"<p:sp><p:txBody><a:p><a:r><a:t>文件名第一</a:t></a:r></a:p></p:txBody></p:sp>"#,
        );
        let second = slide_xml(
            r#"<p:sp><p:txBody><a:p><a:r><a:t>关系第一</a:t></a:r></a:p></p:txBody></p:sp>"#,
        );
        let preview = parse_entries(vec![
            ("ppt/presentation.xml", PRESENTATION.as_bytes()),
            (
                "ppt/_rels/presentation.xml.rels",
                PRESENTATION_RELS.as_bytes(),
            ),
            ("ppt/slides/slide1.xml", first.as_bytes()),
            ("ppt/slides/slide2.xml", second.as_bytes()),
        ]);
        assert_eq!(preview.sheets[0].name, "第 1 页");
        assert!(preview.sheets[0].html.contains("关系第一"));
        assert!(!preview.sheets[0].html.contains("文件名第一"));
        assert!(preview.sheets[1].html.contains("文件名第一"));
    }

    #[test]
    fn notes_and_unsupported_objects_have_explicit_feedback() {
        let content = slide_xml(
            r#"<p:graphicFrame><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/chart"><a:chart xmlns:a="x"/></a:graphicData></a:graphic></p:graphicFrame>"#,
        );
        let notes_xml = "<p:notes xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><p:cSld><p:spTree><p:sp><p:txBody><a:p><a:r><a:t>讲解备注</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:notes>";
        let empty_slide = slide_xml("");
        let entries = vec![
            ("ppt/presentation.xml", PRESENTATION.as_bytes()),
            ("ppt/_rels/presentation.xml.rels", PRESENTATION_RELS.as_bytes()),
            ("ppt/slides/slide1.xml", content.as_bytes()),
            ("ppt/slides/slide2.xml", empty_slide.as_bytes()),
            ("ppt/slides/_rels/slide1.xml.rels", br#"<Relationships><Relationship Id="rNotes" Type="notesSlide" Target="../notesSlides/notesSlide1.xml"/></Relationships>"#),
            ("ppt/notesSlides/notesSlide1.xml", notes_xml.as_bytes()),
        ];
        let bytes = zip(&entries);
        let mut pkg = Package::open(&bytes).unwrap();
        let rels = Relations::read(&mut pkg, "ppt/slides/slide1.xml");
        assert!(rels.internal.contains_key("rNotes"));
        assert!(xml::parse(notes_xml).is_some());
        let preview = parse(&mut pkg).unwrap();
        let html = &preview.sheets[1].html;
        assert!(html.contains("<details"), "{html}");
        assert!(html.contains("讲解备注"));
        assert!(html.contains("图表"));
        assert!(preview
            .warnings
            .iter()
            .any(|warning| warning.contains("图表")));
    }

    #[test]
    fn shape_limit_truncates_without_emitting_unbounded_placeholders() {
        let content = slide_xml(&"<p:sp/>".repeat(MAX_SHAPES + 100));
        let preview = parse_entries(vec![("ppt/slides/slide1.xml", content.as_bytes())]);
        let html = &preview.sheets[0].html;
        assert_eq!(
            html.matches("class=\"office-pptx-shape\"").count(),
            MAX_SHAPES
        );
        assert_eq!(html.matches("此页后续形状").count(), 1);
        assert!(preview.truncated);
        assert!(preview
            .warnings
            .iter()
            .any(|warning| warning.contains("500")));
    }
}
