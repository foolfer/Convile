//! A tiny XML tree, enough for reading the parts of a DOCX package.

use quick_xml::escape::resolve_predefined_entity;
use quick_xml::events::Event;
use quick_xml::{Reader, XmlVersion};

#[derive(Debug, Clone, Default)]
pub struct El {
    /// Local name, without namespace prefix (`w:p` → `p`).
    pub name: String,
    /// Namespace prefix (`w`, `a`, `wp`, …), possibly empty.
    pub prefix: String,
    /// Attributes with their qualified names (`w:val`, `r:id`).
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Node>,
}

#[derive(Debug, Clone)]
pub enum Node {
    El(El),
    Text(String),
}

impl El {
    /// Attribute by qualified name, or by local name if no exact match.
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .or_else(|| {
                self.attrs
                    .iter()
                    .find(|(k, _)| k.rsplit(':').next() == Some(name))
            })
            .map(|(_, v)| v.as_str())
    }

    /// `w:val` — the attribute most WordprocessingML properties use.
    pub fn val(&self) -> Option<&str> {
        self.attr("w:val").or_else(|| self.attr("val"))
    }

    pub fn elems(&self) -> impl Iterator<Item = &El> {
        self.children.iter().filter_map(|n| match n {
            Node::El(e) => Some(e),
            Node::Text(_) => None,
        })
    }

    pub fn child(&self, name: &str) -> Option<&El> {
        self.elems().find(|e| e.name == name)
    }

    pub fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a El> + 'a {
        self.elems().filter(move |e| e.name == name)
    }

    /// All text below this element.
    pub fn text(&self) -> String {
        let mut s = String::new();
        self.collect_text(&mut s);
        s
    }

    fn collect_text(&self, out: &mut String) {
        for c in &self.children {
            match c {
                Node::Text(t) => out.push_str(t),
                Node::El(e) => e.collect_text(out),
            }
        }
    }

    /// Depth-first search for a descendant, never looking inside
    /// `mc:Fallback` (the legacy duplicate of `mc:Choice` content).
    pub fn find(&self, name: &str) -> Option<&El> {
        for e in self.elems() {
            if e.name == "Fallback" {
                continue;
            }
            if e.name == name {
                return Some(e);
            }
            if let Some(f) = e.find(name) {
                return Some(f);
            }
        }
        None
    }
}

fn split_name(s: &str) -> (String, String) {
    match s.split_once(':') {
        Some((p, l)) => (p.to_string(), l.to_string()),
        None => (String::new(), s.to_string()),
    }
}

fn element(e: &quick_xml::events::BytesStart) -> El {
    let (prefix, name) = split_name(AsRef::<str>::as_ref(&e.name()));
    let attrs = e
        .attributes()
        .flatten()
        .map(|a| {
            let k = AsRef::<str>::as_ref(&a.key).to_string();
            let v = a
                .normalized_value_with(XmlVersion::Implicit1_0, 1, resolve_predefined_entity)
                .map(|v| v.into_owned())
                .unwrap_or_default();
            (k, v)
        })
        .collect();
    El { name, prefix, attrs, children: Vec::new() }
}

pub fn parse(xml: &str) -> Result<El, String> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut stack: Vec<El> = vec![El::default()];

    let push_text = |stack: &mut Vec<El>, t: &str| {
        let top = stack.last_mut().unwrap();
        if let Some(Node::Text(prev)) = top.children.last_mut() {
            prev.push_str(t);
        } else {
            top.children.push(Node::Text(t.to_string()));
        }
    };

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => stack.push(element(&e)),
            Ok(Event::Empty(e)) => {
                let el = element(&e);
                stack.last_mut().unwrap().children.push(Node::El(el));
            }
            Ok(Event::End(_)) => {
                if stack.len() > 1 {
                    let el = stack.pop().unwrap();
                    stack.last_mut().unwrap().children.push(Node::El(el));
                }
            }
            Ok(Event::Text(t)) => push_text(&mut stack, &t.xml10_content()),
            Ok(Event::CData(t)) => {
                let s: &str = t.as_ref();
                push_text(&mut stack, s);
            }
            Ok(Event::GeneralRef(r)) => {
                let s = if r.is_char_ref() {
                    r.resolve_char_ref().ok().flatten().map(String::from)
                } else {
                    resolve_predefined_entity(&r.xml10_content()).map(String::from)
                };
                if let Some(s) = s {
                    push_text(&mut stack, &s);
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(e) => return Err(format!("Damaged document XML: {e}")),
        }
    }
    while stack.len() > 1 {
        let el = stack.pop().unwrap();
        stack.last_mut().unwrap().children.push(Node::El(el));
    }
    stack
        .pop()
        .unwrap()
        .children
        .into_iter()
        .find_map(|n| match n {
            Node::El(e) => Some(e),
            Node::Text(_) => None,
        })
        .ok_or_else(|| "Empty XML part".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_entities_and_prefixes() {
        let x = parse(r#"<w:p xmlns:w="x"><w:r><w:t xml:space="preserve">a &amp; b &#x41;</w:t></w:r><w:jc w:val="center"/></w:p>"#)
            .unwrap();
        assert_eq!(x.name, "p");
        assert_eq!(x.text(), "a & b A");
        assert_eq!(x.child("jc").unwrap().val(), Some("center"));
    }
}
