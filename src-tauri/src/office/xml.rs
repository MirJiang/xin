//! 小型、宽容的 XML 树。只为本地 OOXML 预览服务，不解析 DTD/外部实体。

#[derive(Debug)]
pub enum Content {
    Text(String),
    Element(Node),
}

#[derive(Debug, Default)]
pub struct Node {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Content>,
}

pub fn parse(input: &str) -> Option<Node> {
    use quick_xml::events::Event;
    use quick_xml::Reader;
    let mut reader = Reader::from_str(input);
    reader.config_mut().trim_text(false);
    reader.config_mut().expand_empty_elements = true;
    let mut stack: Vec<Node> = Vec::new();
    let mut root = None;
    loop {
        let event = match reader.read_event() {
            Ok(event) => event,
            Err(_) => break,
        };
        match event {
            Event::Start(e) => {
                if stack.len() >= 128 {
                    return root;
                }
                let name = e.name().into_inner().to_string();
                let mut attrs = Vec::new();
                for a in e.attributes() {
                    let a = a.ok()?;
                    attrs.push((
                        a.key.into_inner().to_string(),
                        a.normalized_value(quick_xml::XmlVersion::Explicit1_0)
                            .ok()?
                            .to_string(),
                    ));
                }
                stack.push(Node {
                    name,
                    attrs,
                    children: Vec::new(),
                });
            }
            Event::Empty(e) => {
                let name = e.name().into_inner().to_string();
                let mut attrs = Vec::new();
                for a in e.attributes() {
                    let a = a.ok()?;
                    attrs.push((
                        a.key.into_inner().to_string(),
                        a.normalized_value(quick_xml::XmlVersion::Explicit1_0)
                            .ok()?
                            .to_string(),
                    ));
                }
                let node = Node {
                    name,
                    attrs,
                    children: Vec::new(),
                };
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(Content::Element(node));
                } else if root.is_none() {
                    root = Some(node);
                }
            }
            Event::Text(e) => {
                // quick-xml 0.42 的 str reader 已解码预定义实体；不能再次反转义。
                let value = e.xml10_content().to_string();
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(Content::Text(value));
                }
            }
            Event::CData(e) => {
                if let Some(parent) = stack.last_mut() {
                    parent
                        .children
                        .push(Content::Text(e.xml10_content().to_string()));
                }
            }
            Event::GeneralRef(e) => {
                let reference = format!("&{};", e.as_ref());
                let value = quick_xml::escape::unescape(&reference).ok()?.to_string();
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(Content::Text(value));
                }
            }
            Event::End(_) => {
                let node = stack.pop()?;
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(Content::Element(node));
                } else if root.is_none() {
                    root = Some(node);
                }
            }
            Event::Eof => {
                if root.is_none() {
                    root = stack.into_iter().next();
                }
                break;
            }
            _ => {}
        }
    }
    root
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_nested_xml_and_entities() {
        let root = parse(r#"<a x="1&amp;2"><b>hello &lt;world&gt;</b><c/></a>"#).unwrap();
        assert_eq!(root.name, "a");
        assert_eq!(
            root.attrs
                .iter()
                .find(|(key, _)| key == "x")
                .map(|(_, value)| value.as_str()),
            Some("1&2")
        );
        assert_eq!(root.children.len(), 2);
        let Content::Element(node) = &root.children[0] else {
            panic!("应该是元素")
        };
        let value: String = node
            .children
            .iter()
            .filter_map(|content| match content {
                Content::Text(value) => Some(value.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(value, "hello <world>");
    }
    #[test]
    fn malformed_xml_keeps_completed_nodes() {
        let root = parse("<a><b>x</b><broken>").unwrap();
        assert_eq!(root.name, "a");
    }
}
