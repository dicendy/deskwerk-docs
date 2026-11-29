//! A raw XML tree for editing a part in place: names as written (prefixes and all), attribute
//! values and text kept escaped as read, comments, CDATA and processing instructions kept as they
//! were. Writing it back gives the same markup apart from what was edited (and the quotes around
//! attribute values), whatever namespaces the part declares: [`crate::xml`]'s tree resolves
//! names to canonical prefixes and drops declarations, which suits reading, not rewriting.
//!
//! Bounded like [`crate::xml`]: nesting, element and attribute counts are capped, and a document
//! type declaration (which this tree can't keep) makes the part unreadable here.

use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;

use crate::xml::{MAX_ATTRS, MAX_DEPTH, MAX_ELEMENTS, esc};

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Node {
    El(RawEl),
    /// Character data as written (escaped, character and entity references included).
    Text(String),
    /// A comment, CDATA section or processing instruction, as written.
    Other(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RawEl {
    /// The qualified name as written (`c:ser`).
    pub name: String,
    /// Attributes in order, values as written (escaped).
    pub attrs: Vec<(String, String)>,
    pub kids: Vec<Node>,
}

/// A part: whether it had an XML declaration, and its root element.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RawDoc {
    pub decl: bool,
    pub root: RawEl,
}

impl RawDoc {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut s = String::new();
        if self.decl {
            s.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n");
        }
        self.root.write(&mut s, 0);
        s.into_bytes()
    }
}

/// `bytes` (UTF-8, with or without a BOM) as a raw tree; `None` when it isn't well-formed XML,
/// is past the limits or declares a document type.
pub(crate) fn parse(bytes: &[u8]) -> Option<RawDoc> {
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(bytes);
    let mut r = Reader::from_reader(bytes);
    {
        let c = r.config_mut();
        c.trim_text_start = false;
        c.trim_text_end = false;
        c.expand_empty_elements = false;
        c.check_end_names = true;
    }
    let mut stack: Vec<RawEl> = Vec::new();
    let mut root: Option<RawEl> = None;
    let mut decl = false;
    let mut count = 0usize;
    let mut buf = Vec::new();
    loop {
        buf.clear();
        let ev = r.read_event_into(&mut buf).ok()?;
        match ev {
            Event::Start(ref e) | Event::Empty(ref e) => {
                if root.is_some() {
                    return None;
                }
                count += 1;
                if count > MAX_ELEMENTS {
                    return None;
                }
                let el = start(e)?;
                if matches!(ev, Event::Start(_)) {
                    if stack.len() >= MAX_DEPTH {
                        return None;
                    }
                    stack.push(el);
                } else {
                    attach(&mut stack, &mut root, el);
                }
            }
            Event::End(_) => {
                let el = stack.pop()?;
                attach(&mut stack, &mut root, el);
            }
            Event::Text(t) => push(&mut stack, Node::Text(std::str::from_utf8(&t).ok()?.to_string())),
            Event::GeneralRef(g) => push(&mut stack, Node::Text(format!("&{};", std::str::from_utf8(&g).ok()?))),
            Event::CData(t) => push(&mut stack, Node::Other(format!("<![CDATA[{}]]>", std::str::from_utf8(&t).ok()?))),
            Event::Comment(t) => push(&mut stack, Node::Other(format!("<!--{}-->", std::str::from_utf8(&t).ok()?))),
            Event::PI(t) => push(&mut stack, Node::Other(format!("<?{}?>", std::str::from_utf8(&t).ok()?))),
            Event::Decl(_) => decl = true,
            Event::DocType(_) => return None,
            Event::Eof => break,
            _ => {}
        }
    }
    if !stack.is_empty() {
        return None;
    }
    root.map(|root| RawDoc { decl, root })
}

/// A fragment written by this crate (one element, its namespace prefixes those of the part it
/// goes into) as a raw element.
pub(crate) fn fragment(xml: &str) -> Option<RawEl> {
    parse(xml.as_bytes()).map(|d| d.root)
}

fn start(e: &BytesStart) -> Option<RawEl> {
    let name = std::str::from_utf8(e.name().as_ref()).ok()?.to_string();
    let mut attrs = Vec::new();
    for a in e.attributes().with_checks(false) {
        if attrs.len() >= MAX_ATTRS {
            return None;
        }
        let a = a.ok()?;
        let k = std::str::from_utf8(a.key.as_ref()).ok()?.to_string();
        let v = std::str::from_utf8(&a.value).ok()?.to_string();
        attrs.push((k, v));
    }
    Some(RawEl { name, attrs, kids: Vec::new() })
}

fn push(stack: &mut [RawEl], n: Node) {
    // Text and comments outside the root element aren't kept.
    if let Some(top) = stack.last_mut() {
        top.kids.push(n);
    }
}

fn attach(stack: &mut [RawEl], root: &mut Option<RawEl>, el: RawEl) {
    match stack.last_mut() {
        Some(top) => top.kids.push(Node::El(el)),
        None => *root = Some(el),
    }
}

/// `s` with its character and predefined entity references resolved (as written if they don't
/// resolve).
fn unescape(s: &str) -> String {
    quick_xml::escape::unescape(s).map(|c| c.into_owned()).unwrap_or_else(|_| s.to_string())
}

impl RawEl {
    pub fn new(name: &str) -> RawEl {
        RawEl { name: name.to_string(), attrs: Vec::new(), kids: Vec::new() }
    }

    /// An element `name` with attribute `val` (`<c:idx val="0"/>`).
    pub fn val(name: &str, v: &str) -> RawEl {
        let mut e = RawEl::new(name);
        e.set_attr("val", v);
        e
    }

    /// The name without its prefix.
    pub fn local(&self) -> &str {
        self.name.rsplit_once(':').map_or(self.name.as_str(), |(_, l)| l)
    }

    pub fn els(&self) -> impl Iterator<Item = &RawEl> {
        self.kids.iter().filter_map(|k| match k {
            Node::El(e) => Some(e),
            _ => None,
        })
    }

    pub fn els_mut(&mut self) -> impl Iterator<Item = &mut RawEl> {
        self.kids.iter_mut().filter_map(|k| match k {
            Node::El(e) => Some(e),
            _ => None,
        })
    }

    /// The first child element named `name` (a qualified name, as written).
    pub fn child(&self, name: &str) -> Option<&RawEl> {
        self.els().find(|e| e.name == name)
    }

    pub fn child_mut(&mut self, name: &str) -> Option<&mut RawEl> {
        self.els_mut().find(|e| e.name == name)
    }

    pub fn children<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a RawEl> + 'a {
        self.els().filter(move |e| e.name == name)
    }

    /// The `val` attribute of child `name`.
    pub fn child_val(&self, name: &str) -> Option<String> {
        self.child(name).and_then(|c| c.attr("val"))
    }

    /// Attribute `k` (unescaped).
    pub fn attr(&self, k: &str) -> Option<String> {
        self.attrs.iter().find(|(n, _)| n == k).map(|(_, v)| unescape(v))
    }

    pub fn set_attr(&mut self, k: &str, v: &str) {
        let v = esc(v);
        match self.attrs.iter_mut().find(|(n, _)| n == k) {
            Some(slot) => slot.1 = v,
            None => self.attrs.push((k.to_string(), v)),
        }
    }

    pub fn remove_attr(&mut self, k: &str) {
        self.attrs.retain(|(n, _)| n != k);
    }

    /// Its text (unescaped), child elements' text left out.
    pub fn text(&self) -> String {
        let raw: String = self
            .kids
            .iter()
            .filter_map(|k| match k {
                Node::Text(t) => Some(t.as_str()),
                _ => None,
            })
            .collect();
        unescape(&raw)
    }

    /// Replace its content with text `t`.
    pub fn set_text(&mut self, t: &str) {
        self.kids = vec![Node::Text(esc(t))];
    }

    /// Leave out the child elements `f` picks (the text and comments around them stay).
    pub fn remove_where(&mut self, f: impl Fn(&RawEl) -> bool) {
        self.kids.retain(|k| !matches!(k, Node::El(e) if f(e)));
    }

    /// Position (in `kids`) of the first child element `f` picks.
    pub fn position(&self, f: impl Fn(&RawEl) -> bool) -> Option<usize> {
        self.kids.iter().position(|k| matches!(k, Node::El(e) if f(e)))
    }

    /// Insert `el` before the first child named in `before` (any of them), else at the end.
    pub fn insert_before(&mut self, el: RawEl, before: &[&str]) {
        match self.position(|e| before.contains(&e.local())) {
            Some(at) => self.kids.insert(at, Node::El(el)),
            None => self.kids.push(Node::El(el)),
        }
    }

    /// Insert `el` right after the last child named in `after` (any of them), else first.
    pub fn insert_after(&mut self, el: RawEl, after: &[&str]) {
        let at = self.kids.iter().rposition(|k| matches!(k, Node::El(e) if after.contains(&e.local()))).map_or(0, |i| i + 1);
        self.kids.insert(at, Node::El(el));
    }

    fn write(&self, out: &mut String, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        out.push('<');
        out.push_str(&self.name);
        for (k, v) in &self.attrs {
            // A value read between single quotes can hold double ones.
            let q = if v.contains('"') { '\'' } else { '"' };
            out.push(' ');
            out.push_str(k);
            out.push('=');
            out.push(q);
            out.push_str(v);
            out.push(q);
        }
        if self.kids.is_empty() {
            out.push_str("/>");
            return;
        }
        out.push('>');
        for k in &self.kids {
            match k {
                Node::El(e) => e.write(out, depth + 1),
                Node::Text(t) | Node::Other(t) => out.push_str(t),
            }
        }
        out.push_str("</");
        out.push_str(&self.name);
        out.push('>');
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_comes_back_as_written() {
        let x = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<c:chartSpace xmlns:c=\"urn:c\" xmlns:c16r2=\"urn:x\"><!-- note --><c:v a='say \"hi\"'>1 &amp; 2&#10;</c:v><c16r2:x/><![CDATA[<raw>]]></c:chartSpace>";
        let d = parse(x.as_bytes()).unwrap();
        assert_eq!(String::from_utf8(d.to_bytes()).unwrap(), x);
        let v = d.root.child("c:v").unwrap();
        assert_eq!(v.text(), "1 & 2\n");
        assert_eq!(v.attr("a").as_deref(), Some("say \"hi\""));
        assert_eq!(d.root.els().nth(1).unwrap().local(), "x");
    }

    #[test]
    fn edits_are_escaped_and_bad_markup_is_refused() {
        let mut e = fragment("<c:v/>").unwrap();
        e.set_text("a < b");
        e.set_attr("val", "\"q\"");
        let mut s = String::new();
        e.write(&mut s, 0);
        assert_eq!(s, "<c:v val=\"&quot;q&quot;\">a &lt; b</c:v>");
        assert!(parse(b"<a><b></a>").is_none());
        assert!(parse(b"<!DOCTYPE a [<!ENTITY x \"y\">]><a>&x;</a>").is_none());
        assert!(parse(b"<a/><b/>").is_none());
        let deep = "<a>".repeat(MAX_DEPTH + 2) + &"</a>".repeat(MAX_DEPTH + 2);
        assert!(parse(deep.as_bytes()).is_none());
    }
}
