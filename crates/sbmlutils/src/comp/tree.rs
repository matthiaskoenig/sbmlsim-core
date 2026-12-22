//! The owned XML tree behind the object model of `comp`.
//!
//! The tree keeps what a document states: the namespace and the authored prefix of every
//! element and attribute, the namespace declarations where they were written, the order of
//! attributes and children, whitespace, comments and processing instructions. An unedited
//! document is written back with the same content; only the XML declaration, the quoting and
//! escaping of values and the spelling of empty elements are normalized, to the ones libSBML
//! writes, so that a document of libSBML is written back byte for byte.

use crate::{Error, Result, parse_xml};

/// The namespace of the attributes `xml:*`, which XML itself declares.
const XML_NS: &str = "http://www.w3.org/XML/1998/namespace";

/// The deepest nesting of elements a document may have, the one of the reader: the tree is
/// written, laid out and searched by recursion.
const MAX_DEPTH: usize = sbmlsim_sbml::MAX_XML_DEPTH;

/// The whitespace of one level of indentation of the elements this module adds.
const INDENT: &str = "  ";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Attr {
    pub ns: Option<String>,
    pub prefix: Option<String>,
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Node {
    Element(Element),
    Text(String),
    Comment(String),
    Pi(String, Option<String>),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Element {
    pub ns: Option<String>,
    pub prefix: Option<String>,
    pub name: String,
    /// The namespace declarations written on this element: prefix and URI.
    pub decls: Vec<(Option<String>, String)>,
    pub attrs: Vec<Attr>,
    pub children: Vec<Node>,
}

/// A parsed document: what precedes the root element, the root element and what follows it.
pub(crate) struct Parsed {
    pub before: Vec<Node>,
    pub root: Element,
    pub after: Vec<Node>,
}

pub(crate) fn parse(xml: &str) -> Result<Parsed> {
    let doc = parse_xml(xml)?;
    let root = doc.root_element();
    let mut before = Vec::new();
    let mut after = Vec::new();
    let mut seen = false;
    for child in doc.root().children() {
        if child == root {
            seen = true;
        } else if let Some(node) = misc(child) {
            if seen { &mut after } else { &mut before }.push(node);
        }
    }
    Ok(Parsed {
        before,
        root: element(xml, root)?,
        after,
    })
}

fn misc(node: roxmltree::Node) -> Option<Node> {
    if node.is_comment() {
        Some(Node::Comment(node.text().unwrap_or_default().to_owned()))
    } else {
        node.pi()
            .map(|pi| Node::Pi(pi.target.to_owned(), pi.value.map(str::to_owned)))
    }
}

/// The prefix of a qualified name as it is written in the source.
fn prefix(qname: &str) -> Option<String> {
    qname.split_once(':').map(|(prefix, _)| prefix.to_owned())
}

/// An element without its children.
fn open(xml: &str, node: roxmltree::Node) -> Element {
    let qname = xml[node.range().start + 1..]
        .split(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')
        .next()
        .unwrap_or_default();
    let inherited: Vec<(Option<&str>, &str)> = node
        .parent_element()
        .map(|parent| parent.namespaces().map(|n| (n.name(), n.uri())).collect())
        .unwrap_or_default();
    Element {
        // `xmlns=""` takes an element out of the default namespace
        ns: node
            .tag_name()
            .namespace()
            .filter(|uri| !uri.is_empty())
            .map(str::to_owned),
        prefix: prefix(qname),
        name: node.tag_name().name().to_owned(),
        decls: node
            .namespaces()
            .filter(|n| !inherited.contains(&(n.name(), n.uri())))
            .map(|n| (n.name().map(str::to_owned), n.uri().to_owned()))
            .collect(),
        attrs: node
            .attributes()
            .map(|a| Attr {
                ns: a.namespace().map(str::to_owned),
                prefix: prefix(&xml[a.range_qname()]),
                name: a.name().to_owned(),
                value: a.value().to_owned(),
            })
            .collect(),
        children: Vec::new(),
    }
}

/// The tree of an element, built without recursion: the depth of a document is its author's.
fn element(xml: &str, root: roxmltree::Node) -> Result<Element> {
    let mut stack = vec![(root.children(), open(xml, root))];
    loop {
        let (children, element) = stack.last_mut().expect("the element which is read");
        match children.next() {
            Some(child) if child.is_element() => {
                if stack.len() > MAX_DEPTH {
                    return Err(Error::Limit(format!(
                        "the document is nested deeper than {MAX_DEPTH} elements"
                    )));
                }
                stack.push((child.children(), open(xml, child)));
            }
            Some(child) if child.is_text() => {
                let text = child.text().unwrap_or_default().to_owned();
                element.children.push(Node::Text(text));
            }
            Some(child) => element.children.extend(misc(child)),
            None => {
                let (_, done) = stack.pop().expect("the element which is read");
                match stack.last_mut() {
                    Some((_, parent)) => parent.children.push(Node::Element(done)),
                    None => return Ok(done),
                }
            }
        }
    }
}

fn is_space(text: &str) -> bool {
    text.chars().all(|c| c.is_ascii_whitespace())
}

fn line(depth: usize) -> Node {
    Node::Text(format!("\n{}", INDENT.repeat(depth)))
}

impl Element {
    pub fn new(ns: &str, prefix: Option<&str>, name: &str) -> Element {
        Element {
            ns: Some(ns.to_owned()),
            prefix: prefix.map(str::to_owned),
            name: name.to_owned(),
            ..Element::default()
        }
    }

    /// A new element in the namespace and with the prefix of this one.
    pub fn sibling(&self, name: &str) -> Element {
        Element {
            ns: self.ns.clone(),
            prefix: self.prefix.clone(),
            name: name.to_owned(),
            ..Element::default()
        }
    }

    pub fn is(&self, ns: &str, name: &str) -> bool {
        self.name == name && self.ns.as_deref() == Some(ns)
    }

    pub fn elements(&self) -> impl Iterator<Item = &Element> {
        self.children.iter().filter_map(|node| match node {
            Node::Element(element) => Some(element),
            _ => None,
        })
    }

    pub fn elements_mut(&mut self) -> impl Iterator<Item = &mut Element> {
        self.children.iter_mut().filter_map(|node| match node {
            Node::Element(element) => Some(element),
            _ => None,
        })
    }

    pub fn child(&self, ns: &str, name: &str) -> Option<&Element> {
        self.elements().find(|e| e.is(ns, name))
    }

    pub fn child_mut(&mut self, ns: &str, name: &str) -> Option<&mut Element> {
        self.elements_mut().find(|e| e.is(ns, name))
    }

    /// The position among the nodes of the first child element which matches.
    pub fn position(&self, matches: impl Fn(&Element) -> bool) -> Option<usize> {
        self.children
            .iter()
            .position(|node| matches!(node, Node::Element(e) if matches(e)))
    }

    pub fn at(&self, index: usize) -> &Element {
        match &self.children[index] {
            Node::Element(element) => element,
            _ => unreachable!("the index of a child element"),
        }
    }

    pub fn at_mut(&mut self, index: usize) -> &mut Element {
        match &mut self.children[index] {
            Node::Element(element) => element,
            _ => unreachable!("the index of a child element"),
        }
    }

    /// An attribute without a namespace.
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|a| a.ns.is_none() && a.name == name)
            .map(|a| a.value.as_str())
    }

    pub fn attr_ns(&self, ns: &str, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|a| a.ns.as_deref() == Some(ns) && a.name == name)
            .map(|a| a.value.as_str())
    }

    /// Set or, without a value, remove an attribute. An attribute which exists keeps its place.
    pub fn set_attr(&mut self, ns: Option<(&str, Option<&str>)>, name: &str, value: Option<&str>) {
        let uri = ns.map(|(uri, _)| uri);
        let found = self
            .attrs
            .iter()
            .position(|a| a.ns.as_deref() == uri && a.name == name);
        match (found, value) {
            (Some(index), Some(value)) => self.attrs[index].value = value.to_owned(),
            (Some(index), None) => {
                self.attrs.remove(index);
            }
            (None, Some(value)) => self.attrs.push(Attr {
                ns: uri.map(str::to_owned),
                prefix: ns.and_then(|(_, prefix)| prefix).map(str::to_owned),
                name: name.to_owned(),
                value: value.to_owned(),
            }),
            (None, None) => {}
        }
    }

    /// Whether the content of the element is laid out over lines.
    fn is_indented(&self) -> bool {
        self.children
            .iter()
            .any(|node| matches!(node, Node::Text(text) if is_space(text) && text.contains('\n')))
    }

    /// Insert a child element before the node at `before`, or as the last child. `depth` is
    /// the nesting of this element; with `indent` the child gets a line of its own.
    pub fn insert(&mut self, before: Option<usize>, child: Element, depth: usize, indent: bool) {
        let indent = indent && (self.is_indented() || self.elements().next().is_none());
        match before {
            Some(index) => {
                self.children.insert(index, Node::Element(child));
                if indent {
                    self.children.insert(index + 1, line(depth + 1));
                }
            }
            None => {
                if indent {
                    if matches!(self.children.last(), Some(Node::Text(text)) if is_space(text)) {
                        self.children.pop();
                    }
                    self.children.push(line(depth + 1));
                }
                self.children.push(Node::Element(child));
                if indent {
                    self.children.push(line(depth));
                }
            }
        }
    }

    /// Remove the child at `index` with the whitespace before it.
    pub fn remove(&mut self, index: usize) -> Element {
        let Node::Element(removed) = self.children.remove(index) else {
            unreachable!("the index of a child element")
        };
        if index > 0 && matches!(&self.children[index - 1], Node::Text(text) if is_space(text)) {
            self.children.remove(index - 1);
        }
        // the whitespace before the closing tag of an element which is now empty
        if self
            .children
            .iter()
            .all(|node| matches!(node, Node::Text(text) if is_space(text)))
        {
            self.children.clear();
        }
        removed
    }

    /// Lay out an element which is added to a document: every element of it with elements
    /// only gets one line per child. Notes, annotations and mixed content keep their text.
    pub fn layout(&mut self, depth: usize) {
        if matches!(self.name.as_str(), "notes" | "annotation" | "message") {
            return;
        }
        let only_elements = self.children.iter().all(|node| match node {
            Node::Text(text) => is_space(text),
            _ => true,
        });
        if !only_elements || self.elements().next().is_none() {
            return;
        }
        let children = std::mem::take(&mut self.children);
        for node in children {
            match node {
                Node::Text(_) => {}
                Node::Element(mut element) => {
                    element.layout(depth + 1);
                    self.children.push(line(depth + 1));
                    self.children.push(Node::Element(element));
                }
                other => {
                    self.children.push(line(depth + 1));
                    self.children.push(other);
                }
            }
        }
        self.children.push(line(depth));
    }

    /// Visit this element and every element in it, the content of notes, annotations and
    /// math excluded.
    pub fn visit<'a>(&'a self, visit: &mut impl FnMut(&'a Element)) {
        visit(self);
        if matches!(self.name.as_str(), "notes" | "annotation" | "math") {
            return;
        }
        for element in self.elements() {
            element.visit(visit);
        }
    }

    pub fn visit_mut(&mut self, visit: &mut impl FnMut(&mut Element)) {
        visit(self);
        if matches!(self.name.as_str(), "notes" | "annotation" | "math") {
            return;
        }
        for element in self.elements_mut() {
            element.visit_mut(visit);
        }
    }
}

fn escape(text: &str, attribute: bool, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            // libSBML escapes both quotes in text as well, which keeps its documents as they are
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\n' if attribute => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            '\t' if attribute => out.push_str("&#9;"),
            c => out.push(c),
        }
    }
}

type Scope = Vec<(Option<String>, String)>;

fn bound<'a>(scope: &'a Scope, prefix: Option<&str>) -> Option<&'a str> {
    scope
        .iter()
        .rev()
        .find(|(p, _)| p.as_deref() == prefix)
        .map(|(_, uri)| uri.as_str())
        .filter(|uri| !uri.is_empty())
}

/// A prefix which names `uri` in the scope, for an attribute, which needs one.
fn prefix_of(scope: &Scope, uri: &str) -> Option<String> {
    scope
        .iter()
        .rev()
        .filter_map(|(prefix, bound_uri)| prefix.as_deref().filter(|_| bound_uri == uri))
        .find(|prefix| bound(scope, Some(prefix)) == Some(uri))
        .map(str::to_owned)
}

fn fresh(scope: &Scope) -> String {
    (0..)
        .map(|k| format!("ns{k}"))
        .find(|prefix| bound(scope, Some(prefix)).is_none())
        .expect("an unused prefix")
}

fn write_node(node: &Node, scope: &mut Scope, out: &mut String) {
    match node {
        Node::Element(element) => element.write(scope, out),
        Node::Text(text) => escape(text, false, out),
        Node::Comment(text) => {
            out.push_str("<!--");
            out.push_str(text);
            out.push_str("-->");
        }
        Node::Pi(target, value) => {
            out.push_str("<?");
            out.push_str(target);
            if let Some(value) = value {
                out.push(' ');
                out.push_str(value);
            }
            out.push_str("?>");
        }
    }
}

impl Element {
    /// Write the element. A namespace which no declaration in scope names with the prefix of
    /// an element or attribute, as in an element copied from another document, is declared
    /// where it is used.
    fn write(&self, scope: &mut Scope, out: &mut String) {
        let (mark, qname) = self.write_open(scope, out);
        if self.children.is_empty() {
            out.push_str("/>");
        } else {
            out.push('>');
            for child in &self.children {
                write_node(child, scope, out);
            }
            self.write_close(&qname, out);
        }
        scope.truncate(mark);
    }

    fn write_close(&self, qname: &str, out: &mut String) {
        out.push_str("</");
        out.push_str(qname);
        out.push('>');
    }

    /// Write the start tag up to its attributes, without the `>` or `/>` which ends it. The
    /// declarations of the element are in `scope` from the returned mark on, which the caller
    /// truncates to once the element is written.
    fn write_open(&self, scope: &mut Scope, out: &mut String) -> (usize, String) {
        let mark = scope.len();
        scope.extend(self.decls.iter().cloned());
        let mut prefix = self.prefix.clone();
        if bound(scope, prefix.as_deref()) != self.ns.as_deref() {
            let own = scope[mark..].iter().any(|(p, _)| *p == prefix);
            match &self.ns {
                Some(uri) if own => {
                    prefix = Some(prefix_of(scope, uri).unwrap_or_else(|| {
                        let prefix = fresh(scope);
                        scope.push((Some(prefix.clone()), uri.clone()));
                        prefix
                    }));
                }
                Some(uri) => scope.push((prefix.clone(), uri.clone())),
                None => {
                    prefix = None;
                    scope.push((None, String::new()));
                }
            }
        }
        let mut names = Vec::with_capacity(self.attrs.len());
        for attr in &self.attrs {
            names.push(match attr.ns.as_deref() {
                None => None,
                Some(XML_NS) => Some("xml".to_owned()),
                Some(uri) => Some(
                    attr.prefix
                        .clone()
                        .filter(|p| bound(scope, Some(p)) == Some(uri))
                        .or_else(|| prefix_of(scope, uri))
                        .unwrap_or_else(|| {
                            let prefix = attr
                                .prefix
                                .clone()
                                .filter(|p| {
                                    !scope[mark..].iter().any(|(q, _)| q.as_ref() == Some(p))
                                })
                                .unwrap_or_else(|| fresh(scope));
                            scope.push((Some(prefix.clone()), uri.to_owned()));
                            prefix
                        }),
                ),
            });
        }
        out.push('<');
        let qname = match &prefix {
            Some(prefix) => format!("{prefix}:{}", self.name),
            None => self.name.clone(),
        };
        out.push_str(&qname);
        for (prefix, uri) in &scope[mark..] {
            match prefix {
                Some(prefix) => {
                    out.push_str(" xmlns:");
                    out.push_str(prefix);
                }
                None => out.push_str(" xmlns"),
            }
            out.push_str("=\"");
            escape(uri, true, out);
            out.push('"');
        }
        for (attr, prefix) in self.attrs.iter().zip(&names) {
            out.push(' ');
            if let Some(prefix) = prefix {
                out.push_str(prefix);
                out.push(':');
            }
            out.push_str(&attr.name);
            out.push_str("=\"");
            escape(&attr.value, true, out);
            out.push('"');
        }
        (mark, qname)
    }
}

/// The namespace of MathML.
const MATHML_NS: &str = "http://www.w3.org/1998/Math/MathML";

/// The namespace of XHTML, the one of the content of notes and messages.
const XHTML_NS: &str = "http://www.w3.org/1999/xhtml";

/// The elements of XHTML which start a line of their own when they are rendered, so that
/// whitespace before and after them is not rendered, and the ones of the head of a page.
const XHTML_BLOCKS: &[&str] = &[
    "address",
    "article",
    "aside",
    "base",
    "blockquote",
    "body",
    "caption",
    "col",
    "colgroup",
    "dd",
    "details",
    "dialog",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "head",
    "header",
    "hgroup",
    "hr",
    "html",
    "legend",
    "li",
    "link",
    "main",
    "menu",
    "meta",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "summary",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "title",
    "tr",
    "ul",
];

/// The elements of XHTML whose whitespace is rendered or read as it is written.
const XHTML_VERBATIM: &[&str] = &["pre", "script", "style", "textarea"];

/// The whitespace of XML, which is narrower than the one of Unicode: a no-break space is text.
fn trim(text: &str) -> &str {
    text.trim_matches([' ', '\t', '\n', '\r'])
}

/// How the content of an element is written by the pretty printer.
enum Layout {
    /// As the tree has it: an empty element, text, mixed content and what keeps its
    /// whitespace.
    Verbatim,
    /// A token of MathML on one line, its text between single spaces, as libSBML writes it.
    Token,
    /// One line per child, without the whitespace between the children.
    Lines,
}

impl Element {
    fn is_xhtml(&self) -> bool {
        self.ns.as_deref() == Some(XHTML_NS)
    }

    fn is_xhtml_block(&self) -> bool {
        self.is_xhtml() && XHTML_BLOCKS.contains(&self.name.as_str())
    }

    fn layout_of(&self, preserve: bool) -> Layout {
        if preserve || self.children.is_empty() {
            return Layout::Verbatim;
        }
        let mathml = self.ns.as_deref() == Some(MATHML_NS);
        if mathml && matches!(self.name.as_str(), "ci" | "cn" | "csymbol") {
            let token = self.children.iter().all(|node| match node {
                Node::Text(_) => true,
                Node::Element(e) => e.is(MATHML_NS, "sep") && e.children.is_empty(),
                _ => false,
            });
            let text = self
                .children
                .iter()
                .any(|node| matches!(node, Node::Text(text) if !trim(text).is_empty()));
            return if token && text {
                Layout::Token
            } else {
                Layout::Verbatim
            };
        }
        let mut nodes = false;
        for node in &self.children {
            match node {
                Node::Text(text) if trim(text).is_empty() => {}
                Node::Text(_) => return Layout::Verbatim,
                // whitespace next to an inline element of XHTML is rendered as a space
                Node::Element(e) if e.is_xhtml() && !e.is_xhtml_block() => {
                    return Layout::Verbatim;
                }
                Node::Element(e) if self.is_xhtml() && !e.is_xhtml() => return Layout::Verbatim,
                _ => nodes = true,
            }
        }
        if !nodes || (self.is_xhtml() && XHTML_VERBATIM.contains(&self.name.as_str())) {
            return Layout::Verbatim;
        }
        Layout::Lines
    }

    /// Write the element laid out, see [`write_pretty`]. The line of the element is indented
    /// by the caller.
    fn write_pretty(&self, scope: &mut Scope, indent: &str, depth: usize, out: &mut String) {
        let preserve = self.attr_ns(XML_NS, "space") == Some("preserve");
        match self.layout_of(preserve) {
            Layout::Verbatim => self.write(scope, out),
            Layout::Token => {
                let (mark, qname) = self.write_open(scope, out);
                out.push('>');
                for node in &self.children {
                    match node {
                        Node::Text(text) if trim(text).is_empty() => {}
                        Node::Text(text) => {
                            out.push(' ');
                            escape(trim(text), false, out);
                        }
                        node => {
                            out.push(' ');
                            write_node(node, scope, out);
                        }
                    }
                }
                out.push(' ');
                self.write_close(&qname, out);
                scope.truncate(mark);
            }
            Layout::Lines => {
                let (mark, qname) = self.write_open(scope, out);
                out.push('>');
                for node in &self.children {
                    if matches!(node, Node::Text(_)) {
                        continue;
                    }
                    new_line(indent, depth + 1, out);
                    match node {
                        Node::Element(e) => e.write_pretty(scope, indent, depth + 1, out),
                        node => write_node(node, scope, out),
                    }
                }
                new_line(indent, depth, out);
                self.write_close(&qname, out);
                scope.truncate(mark);
            }
        }
    }
}

fn new_line(indent: &str, depth: usize, out: &mut String) {
    out.push('\n');
    for _ in 0..depth {
        out.push_str(indent);
    }
}

impl Element {
    /// The text of the element on its own, with the declarations of the namespaces it uses.
    pub fn to_fragment(&self) -> String {
        let mut out = String::new();
        self.write(&mut Scope::new(), &mut out);
        out
    }
}

pub(crate) fn write(before: &[Node], root: &Element, after: &[Node]) -> String {
    write_document(before, root, after, None)
}

/// Write a document laid out, with `indent` spaces per level of nesting.
///
/// - An element which holds elements, comments or processing instructions and no text gets
///   one line per child. The whitespace between its children is replaced.
/// - An empty element is written `<a/>`, and an element with text only on one line with its
///   text as it is.
/// - The tokens `ci`, `cn` and `csymbol` of MathML are written as libSBML writes them, with
///   their text between single spaces: `<ci> x </ci>`, `<cn type="e-notation"> 1 <sep/> 3 </cn>`.
/// - Mixed content, text next to elements, is written as it is, with everything in it.
/// - In XHTML, the content of notes, an element is only laid out when all its children are
///   block elements; `pre`, `script`, `style` and `textarea` keep their content.
/// - An element with `xml:space="preserve"` is written as it is, with everything in it.
///
/// Names, prefixes, namespace declarations, attributes and their order, text, comments and
/// numbers are the ones of [`write`], and so are the XML declaration and the newline at the
/// end. A document which is laid out and read again is laid out to the same text.
pub(crate) fn write_pretty(before: &[Node], root: &Element, after: &[Node], indent: u8) -> String {
    write_document(before, root, after, Some(&" ".repeat(indent.into())))
}

fn write_document(before: &[Node], root: &Element, after: &[Node], indent: Option<&str>) -> String {
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    let mut scope = Scope::new();
    for node in before {
        write_node(node, &mut scope, &mut out);
        out.push('\n');
    }
    match indent {
        Some(indent) => root.write_pretty(&mut scope, indent, 0, &mut out),
        None => root.write(&mut scope, &mut out),
    }
    for node in after {
        out.push('\n');
        write_node(node, &mut scope, &mut out);
    }
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(xml: &str) -> String {
        let parsed = parse(xml).unwrap();
        write(&parsed.before, &parsed.root, &parsed.after)
    }

    #[test]
    fn a_document_keeps_its_names_declarations_and_text() {
        let body = "<a:r xmlns:a=\"urn:a\" xmlns=\"urn:d\" a:x=\"1\" y=\"&lt;&amp;&quot;&apos;&#9;\">\n  \
                    <c>t &amp; u</c><!-- c --><?p i?><d xmlns=\"\" xmlns:a=\"urn:b\"><a:e/></d><empty/>\n</a:r>";
        let text = format!("<!-- before -->\n{body}\n<!-- after -->");
        let expected = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!-- before -->\n{body}\n<!-- after -->\n"
        );
        assert_eq!(round_trip(&text), expected);
        let root = parse(&text).unwrap().root;
        assert_eq!(root.prefix.as_deref(), Some("a"));
        assert_eq!(root.attr_ns("urn:a", "x"), Some("1"));
        assert_eq!(root.attr("y"), Some("<&\"'\t"));
        let d = root.elements().nth(1).unwrap();
        assert_eq!((d.ns.as_deref(), d.name.as_str()), (None, "d"));
        assert_eq!(d.elements().next().unwrap().ns.as_deref(), Some("urn:b"));
    }

    #[test]
    fn a_namespace_without_a_declaration_in_scope_is_declared_where_it_is_used() {
        // elements as they are after a copy from another document: no declarations of their own
        let mut root = Element::new("urn:d", None, "r");
        root.decls.push((None, "urn:d".into()));
        root.decls.push((Some("p".into()), "urn:taken".into()));
        let mut other = Element::new("urn:o", Some("o"), "other");
        other.set_attr(Some(("urn:o", Some("o"))), "a", Some("1"));
        other.set_attr(Some(("urn:q", None)), "b", Some("2"));
        other.set_attr(Some(("urn:p", Some("p"))), "c", Some("3"));
        other
            .children
            .push(Node::Element(Element::new("urn:d", None, "same")));
        other.children.push(Node::Element(Element::default()));
        root.children.push(Node::Element(other));
        let mut clash = Element::new("urn:p", Some("p"), "clash");
        clash.decls.push((Some("p".into()), "urn:own".into()));
        root.children.push(Node::Element(clash));
        let text = write(&[], &root, &[]);
        assert_eq!(
            text,
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<r xmlns=\"urn:d\" xmlns:p=\"urn:taken\">\
             <o:other xmlns:o=\"urn:o\" xmlns:ns0=\"urn:q\" xmlns:p=\"urn:p\" o:a=\"1\" ns0:b=\"2\" \
             p:c=\"3\"><same/>< xmlns=\"\"/></o:other><ns0:clash xmlns:p=\"urn:own\" \
             xmlns:ns0=\"urn:p\"/></r>\n"
        );
    }

    #[test]
    fn elements_are_inserted_and_removed_with_their_lines() {
        let mut root = parse("<r>\n  <a/>\n  <c/>\n</r>").unwrap().root;
        let c = root.position(|e| e.name == "c");
        root.insert(c, root.sibling("b"), 0, true);
        root.insert(None, root.sibling("d"), 0, true);
        let text = |root: &Element| write(&[], root, &[]);
        assert!(text(&root).ends_with("<r>\n  <a/>\n  <b/>\n  <c/>\n  <d/>\n</r>\n"));
        for name in ["b", "d", "a"] {
            let position = root.position(|e| e.name == name).unwrap();
            assert_eq!(root.remove(position).name, name);
        }
        assert!(text(&root).ends_with("<r>\n  <c/>\n</r>\n"));
        root.remove(root.position(|e| e.name == "c").unwrap());
        assert!(text(&root).ends_with("<r/>\n"));
        // a new list gets a line per element, a compact document stays compact
        let mut list = root.sibling("list");
        list.children.push(Node::Element(root.sibling("item")));
        list.layout(1);
        root.insert(None, list, 0, true);
        assert!(text(&root).ends_with("<r>\n  <list>\n    <item/>\n  </list>\n</r>\n"));
        let mut compact = parse("<r><a/></r>").unwrap().root;
        compact.insert(None, compact.sibling("b"), 0, true);
        assert!(text(&compact).ends_with("<r><a/><b/></r>\n"));
    }

    #[test]
    fn layout_keeps_mixed_content_notes_and_annotations() {
        let mut root =
            parse("<r><a><b/><c>text</c></a><notes><p>a <b>b</b></p></notes><m>x<n/></m></r>")
                .unwrap()
                .root;
        root.layout(0);
        assert!(write(&[], &root, &[]).ends_with(
            "<r>\n  <a>\n    <b/>\n    <c>text</c>\n  </a>\n  \
             <notes><p>a <b>b</b></p></notes>\n  <m>x<n/></m>\n</r>\n"
        ));
    }

    #[test]
    fn a_document_which_is_nested_too_deep_is_refused() {
        let nested = |depth: usize| "<a>".repeat(depth) + "<b/>" + &"</a>".repeat(depth);
        assert!(matches!(
            parse(&nested(MAX_DEPTH + 1)),
            Err(Error::Limit(_))
        ));
        assert!(parse(&nested(100_000)).is_err());
        let deepest = nested(MAX_DEPTH);
        let mut root = parse(&deepest).unwrap().root;
        assert!(write(&[], &root, &[]).contains(&deepest));
        root.layout(0);
        let mut count = 0;
        root.visit(&mut |_| count += 1);
        assert_eq!(count, MAX_DEPTH + 1);
        assert_eq!(root.clone(), root);
        assert!(matches!(parse("<a><b></a>"), Err(Error::Invalid(_))));
    }
}
