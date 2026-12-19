//! Namespace-aware Level 3 package data. Metadata stays XML so arbitrary
//! RDF graphs, XHTML and application-specific annotations survive round trips.
use crate::{Error, Result, parse_xml, valid_sid};
use roxmltree::Node;
use sbmlsim_sbml::math::MATHML_NS;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt::Write;

pub type Packages = BTreeMap<String, u8>;
type Attributes = BTreeMap<String, String>;

const BASE: &str = "http://www.sbml.org/sbml/level3/version1/";
const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CvTerm {
    pub qualifier: String,
    pub resources: Vec<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Extensions {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub lists: BTreeMap<String, crate::build::Metadata>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub attributes: Attributes,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Element>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub annotation: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cv_terms: Vec<CvTerm>,
}

/// Ordered package tree. Unqualified names inside modelDefinition belong
/// to Core. MathML is a standalone expression, not a display formula.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Element {
    pub tag: String,
    /// Text content of sampled arrays and Render text nodes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attributes: Attributes,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Element>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub annotation: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub math: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cv_terms: Vec<CvTerm>,
}

fn invalid(name: &str) -> Error {
    Error::Unsupported(format!("unsupported package or metadata field: {name}"))
}

fn supported(package: &str, version: u8) -> bool {
    matches!(
        (package, version),
        (
            "comp"
                | "distrib"
                | "groups"
                | "qual"
                | "multi"
                | "spatial"
                | "layout"
                | "render"
                | "l3v2extendedmath",
            1
        ) | ("fbc", 1..=3)
    )
}

fn package_uri(uri: &str) -> Option<(&str, u8)> {
    let (prefix, v) = uri.strip_prefix(BASE)?.split_once("/version")?;
    let v = match v {
        "1" => 1,
        "2" => 2,
        "3" => 3,
        _ => return None,
    };
    supported(prefix, v).then_some((prefix, v))
}

const XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";
fn required(p: &str) -> bool {
    matches!(
        p,
        "comp" | "distrib" | "multi" | "qual" | "spatial" | "l3v2extendedmath"
    )
}
pub(crate) fn declarations(
    packages: &Packages,
    qual_optional: bool,
    out: &mut String,
) -> Result<()> {
    if qual_optional && !packages.contains_key("qual") {
        return Err(invalid("qual_optional requires Qual"));
    }
    if packages.contains_key("layout") || packages.contains_key("render") {
        write!(out, r#" xmlns:xsi="{XSI}""#).unwrap();
    }
    for (name, &version) in packages {
        if !supported(name, version) {
            return Err(invalid(name));
        }
        write!(
            out,
            r#" xmlns:{name}="{BASE}{name}/version{version}" {name}:required="{}""#,
            required(name) && !(name == "qual" && qual_optional)
        )
        .unwrap();
    }
    Ok(())
}

pub(crate) fn packages(root: Node) -> Result<Packages> {
    let mut result = Packages::new();
    for a in root.attributes() {
        let Some(ns) = a.namespace() else { continue };
        let (p, v) = package_uri(ns).ok_or_else(|| invalid(ns))?;
        let flag = match a.value() {
            "true" | "1" => true,
            "false" | "0" => false,
            _ => return Err(invalid(a.name())),
        };
        if a.name() != "required"
            || (p != "qual" && flag != required(p))
            || result.insert(p.to_owned(), v).is_some()
        {
            return Err(invalid(ns));
        }
    }
    for ns in root.namespaces() {
        if let Some((p, v)) = package_uri(ns.uri())
            && result.get(p) != Some(&v)
        {
            return Err(invalid(ns.uri()));
        }
    }
    Ok(result)
}

fn qualified(ns: &str, name: &str, packages: &Packages) -> Result<String> {
    if ns == XSI
        && name == "type"
        && (packages.contains_key("layout") || packages.contains_key("render"))
    {
        return Ok("xsi:type".into());
    }
    let (p, v) = package_uri(ns).ok_or_else(|| invalid(ns))?;
    if packages.get(p) != Some(&v) {
        return Err(invalid(ns));
    }
    Ok(format!("{p}:{name}"))
}

fn check_name(name: &str, packages: &Packages, allow_core: bool) -> Result<()> {
    match name.split_once(':') {
        Some((p, n)) if packages.contains_key(p) && valid_sid(n) => Ok(()),
        None if allow_core && valid_sid(name) && name != "xmlns" => Ok(()),
        _ => Err(invalid(name)),
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\t', "&#9;")
        .replace('\n', "&#10;")
        .replace('\r', "&#13;")
}

fn attributes(
    attrs: &Attributes,
    packages: &Packages,
    allow_core: bool,
    out: &mut String,
) -> Result<()> {
    for (key, value) in attrs {
        if key == "xsi:type" && (packages.contains_key("layout") || packages.contains_key("render"))
        {
            check_name(value, packages, true)?;
        } else {
            check_name(key, packages, allow_core)?;
        }
        write!(out, r#" {key}="{}""#, escape(value)).unwrap();
    }
    Ok(())
}

fn metadata(raw: &str, tag: &str, version: u8) -> Result<()> {
    let doc = parse_xml(raw)?;
    let node = doc.root_element();
    let core = format!("http://www.sbml.org/sbml/level3/version{version}/core");
    if node.range() != (0..raw.len())
        || node.tag_name().name() != tag
        || node.tag_name().namespace().is_some_and(|s| s != core)
        || node.descendants().any(|n| n.is_pi())
    {
        return Err(invalid(tag));
    }
    Ok(())
}

fn cv_annotation(terms: &[CvTerm], meta: Option<&str>) -> Result<String> {
    let id = meta
        .filter(|s| !s.is_empty())
        .ok_or_else(|| invalid("CV terms require meta_id"))?;
    let mut out = format!(
        r##"<annotation><rdf:RDF xmlns:rdf="{RDF}" xmlns:bqbiol="http://biomodels.net/biology-qualifiers/" xmlns:bqmodel="http://biomodels.net/model-qualifiers/"><rdf:Description rdf:about="#{}">"##,
        escape(id)
    );
    for term in terms {
        let q = &term.qualifier;
        if !matches!(q.split_once(':'), Some(("bqbiol"|"bqmodel",n)) if valid_sid(n))
            || term.resources.is_empty()
        {
            return Err(invalid(q));
        }
        write!(out, "<{q}><rdf:Bag>").unwrap();
        for resource in &term.resources {
            if resource.trim().is_empty() {
                return Err(invalid("empty RDF resource"));
            }
            write!(out, r#"<rdf:li rdf:resource="{}"/>"#, escape(resource)).unwrap();
        }
        write!(out, "</rdf:Bag></{q}>").unwrap();
    }
    out.push_str("</rdf:Description></rdf:RDF></annotation>");
    Ok(out)
}

fn write_metadata(
    notes: Option<&str>,
    annotation: Option<&str>,
    terms: &[CvTerm],
    meta_id: Option<&str>,
    v: u8,
    out: &mut String,
) -> Result<()> {
    for (tag, raw) in [("notes", notes), ("annotation", annotation)] {
        if let Some(raw) = raw {
            metadata(raw, tag, v)?;
            out.push_str(raw);
        }
    }
    if !terms.is_empty() {
        if annotation.is_some() {
            return Err(invalid("choose annotation or cv_terms"));
        }
        out.push_str(&cv_annotation(terms, meta_id)?);
    }
    Ok(())
}

impl Element {
    fn write(
        &self,
        packages: &Packages,
        version: u8,
        inside_model: bool,
        depth: usize,
        out: &mut String,
    ) -> Result<()> {
        if depth > 40 {
            return Err(Error::Limit("package nesting exceeds 40 levels".into()));
        }
        let tag = &self.tag;
        check_name(tag, packages, inside_model)?;
        write!(out, "<{tag}").unwrap();
        attributes(&self.attributes, packages, true, out)?;
        out.push('>');
        write_metadata(
            self.notes.as_deref(),
            self.annotation.as_deref(),
            &self.cv_terms,
            self.attributes.get("metaid").map(String::as_str),
            version,
            out,
        )?;
        if let Some(math) = &self.math {
            let doc = parse_xml(math)?;
            let node = doc.root_element();
            if !node.has_tag_name((MATHML_NS, "math"))
                || node.range() != (0..math.len())
                || node.descendants().any(|n| {
                    n.is_pi() || n.is_element() && n.tag_name().namespace() != Some(MATHML_NS)
                })
            {
                return Err(invalid("MathML"));
            }
            out.push_str(math);
        }
        if let Some(text) = &self.text {
            if !text_element(tag) || !self.children.is_empty() || self.math.is_some() {
                return Err(invalid("mixed content"));
            }
            out.push_str(&escape(text));
        }
        for child in &self.children {
            child.write(
                packages,
                version,
                inside_model || tag == "comp:modelDefinition",
                depth + 1,
                out,
            )?;
        }
        write!(out, "</{tag}>").unwrap();
        Ok(())
    }
}

impl Extensions {
    pub(crate) fn render(
        &self,
        packages: &Packages,
        version: u8,
        meta: Option<&str>,
        out: &mut String,
    ) -> Result<(String, String)> {
        attributes(&self.attributes, packages, false, out)?;
        let mut start = String::new();
        let mut end = String::new();
        write_metadata(
            self.notes.as_deref(),
            self.annotation.as_deref(),
            &self.cv_terms,
            meta,
            version,
            &mut start,
        )?;
        for child in &self.children {
            child.write(packages, version, false, 1, &mut end)?;
        }
        Ok((start, end))
    }
}

// Preserve standalone fragments verbatim. Repair inherited namespace bindings
// at the wrapper so the content inside notes and annotation stays unchanged.
pub(crate) fn standalone(xml: &str, node: Node) -> Result<String> {
    let raw = &xml[node.range()];
    if parse_xml(raw).is_ok() {
        return Ok(raw.to_owned());
    }
    let mut out = raw.to_owned();
    let pos = raw
        .find([' ', '\t', '\n', '\r', '/', '>'])
        .ok_or_else(|| invalid("XML fragment"))?;
    let mut bindings = String::new();
    for ns in node.namespaces() {
        if let Some(p) = ns.name()
            && raw.contains(&format!("{p}:"))
            && !raw[..raw.find('>').unwrap()].contains(&format!("xmlns:{p}="))
        {
            write!(bindings, r#" xmlns:{p}="{}""#, escape(ns.uri())).unwrap();
        }
    }
    out.insert_str(pos, &bindings);
    parse_xml(&out)?;
    Ok(out)
}

fn text_element(tag: &str) -> bool {
    matches!(
        tag,
        "spatial:sampledField"
            | "spatial:spatialPoints"
            | "spatial:parametricObject"
            | "render:text"
    )
}
fn read_element(
    xml: &str,
    node: Node,
    core: &str,
    packages: &Packages,
    depth: usize,
) -> Result<Element> {
    if depth > 40 {
        return Err(Error::Limit("package nesting exceeds 40 levels".into()));
    }
    let n = node.tag_name();
    let tag = match n.namespace() {
        Some(s) if s == core => n.name().to_owned(),
        Some(s) => qualified(s, n.name(), packages)?,
        _ => return Err(invalid(n.name())),
    };
    let ext = read(xml, node, core, packages, depth)?;
    let mut attributes = ext.attributes;
    for attr in node.attributes().filter(|a| a.namespace().is_none()) {
        attributes.insert(attr.name().to_owned(), attr.value().to_owned());
    }
    let mut math = None;
    for child in node
        .children()
        .filter(|c| c.has_tag_name((MATHML_NS, "math")))
    {
        if math.replace(standalone(xml, child)?).is_some() {
            return Err(invalid("duplicate MathML"));
        }
    }
    let text = if text_element(&tag) {
        let s: String = node
            .children()
            .filter(Node::is_text)
            .filter_map(|n| n.text())
            .collect();
        if !s.is_empty() && (!ext.children.is_empty() || math.is_some()) {
            return Err(invalid("mixed content"));
        }
        (!s.is_empty()).then_some(s)
    } else {
        None
    };
    Ok(Element {
        text,
        tag,
        attributes,
        children: ext.children,
        notes: ext.notes,
        annotation: ext.annotation,
        cv_terms: ext.cv_terms,
        math,
    })
}

pub(crate) fn read(
    xml: &str,
    node: Node,
    core: &str,
    packages: &Packages,
    depth: usize,
) -> Result<Extensions> {
    let mut ext = Extensions::default();
    for a in node.attributes() {
        if let Some(ns) = a.namespace() {
            if node.has_tag_name((core, "sbml")) && a.name() == "required" {
                continue;
            }
            let name = qualified(ns, a.name(), packages)?;
            // QName values refer to the prefixes in the source, which can
            // differ from the canonical package names used by the writer.
            let value = if name == "xsi:type"
                && let Some((prefix, local)) = a.value().split_once(':')
            {
                let uri = node
                    .lookup_namespace_uri(Some(prefix))
                    .ok_or_else(|| invalid(prefix))?;
                qualified(uri, local, packages)?
            } else {
                a.value().to_owned()
            };
            ext.attributes.insert(name, value);
        }
    }
    for child in node.children() {
        if !child.is_element() {
            if child.is_comment()
                || child.is_pi()
                || child.text().is_some_and(|s| !s.trim().is_empty())
                    && !node
                        .tag_name()
                        .namespace()
                        .and_then(package_uri)
                        .is_some_and(|(p, _)| {
                            text_element(&format!("{p}:{}", node.tag_name().name()))
                        })
            {
                return Err(invalid("mixed content"));
            }
            continue;
        }
        let name = child.tag_name().name();
        match child.tag_name().namespace() {
            Some(ns) if ns == core && matches!(name, "notes" | "annotation") => {
                let field = if name == "notes" {
                    &mut ext.notes
                } else {
                    &mut ext.annotation
                };
                if field.replace(standalone(xml, child)?).is_some() {
                    return Err(invalid(name));
                }
            }
            Some(ns) if ns == core && depth == 0 => (),
            Some(MATHML_NS) if name == "math" => (),
            _ => ext
                .children
                .push(read_element(xml, child, core, packages, depth + 1)?),
        }
    }
    Ok(ext)
}

impl Extensions {
    pub(crate) fn is_empty(&self) -> bool {
        self.lists.is_empty()
            && self.attributes.is_empty()
            && self.children.is_empty()
            && self.annotation.is_none()
            && self.notes.is_none()
            && self.cv_terms.is_empty()
    }
}

/// Extract a flat CV annotation for adapters that expose mutable resource lists.
/// The raw document decoder always keeps the complete original RDF instead.
/// Refuse mixed history, additional descriptions, attributes or nested RDF
/// so the host can choose its preservation policy before changing the model.
pub fn annotation_terms(xml: &str, meta_id: &str) -> Result<Vec<CvTerm>> {
    fn only_child<'a>(parent: Node<'a, 'a>, name: &str) -> Result<Node<'a, 'a>> {
        let mut children = parent.children().filter(Node::is_element);
        let child = children
            .next()
            .ok_or_else(|| invalid("missing RDF child"))?;
        if children.next().is_some() || !child.has_tag_name((RDF, name)) {
            return Err(invalid("mixed RDF"));
        }
        Ok(child)
    }
    let doc = parse_xml(xml)?;
    let root = doc.root_element();
    if !root.has_tag_name("annotation")
        || root.attributes().len() != 0
        || root.descendants().any(|c| {
            !c.is_element() && (!c.is_text() || c.text().is_some_and(|s| !s.trim().is_empty()))
        })
    {
        return Err(invalid("mixed annotation"));
    }
    let rdf = only_child(root, "RDF")?;
    let description = only_child(rdf, "Description")?;
    if rdf.attributes().len() != 0
        || description.attributes().len() != 1
        || meta_id.is_empty()
        || description
            .attribute((RDF, "about"))
            .and_then(|v| v.strip_prefix('#'))
            != Some(meta_id)
    {
        return Err(invalid("RDF description target"));
    }
    let mut terms = Vec::new();
    for q in description.children().filter(Node::is_element) {
        let prefix = match q.tag_name().namespace() {
            Some("http://biomodels.net/biology-qualifiers/") => "bqbiol",
            Some("http://biomodels.net/model-qualifiers/") => "bqmodel",
            _ => return Err(invalid("RDF qualifier")),
        };
        let bag = only_child(q, "Bag")?;
        if q.attributes().len() != 0 || bag.attributes().len() != 0 {
            return Err(invalid("RDF attributes"));
        }
        let mut resources = Vec::new();
        for li in bag.children().filter(Node::is_element) {
            if !li.has_tag_name((RDF, "li"))
                || li.attributes().len() != 1
                || li.first_element_child().is_some()
            {
                return Err(invalid("nested RDF"));
            }
            let uri = li
                .attribute((RDF, "resource"))
                .filter(|v| !v.trim().is_empty())
                .ok_or_else(|| invalid("RDF resource"))?;
            resources.push(uri.to_owned());
        }
        if resources.is_empty() {
            return Err(invalid("empty RDF bag"));
        }
        terms.push(CvTerm {
            qualifier: format!("{prefix}:{}", q.tag_name().name()),
            resources,
        });
    }
    if terms.is_empty() {
        return Err(invalid("empty RDF description"));
    }
    Ok(terms)
}
