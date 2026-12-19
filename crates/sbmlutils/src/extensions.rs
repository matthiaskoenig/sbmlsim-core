//! Namespace-aware comp, FBC and distrib data. Metadata stays XML so arbitrary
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
}

fn invalid(name: &str) -> Error {
    Error::Unsupported(format!("unsupported package or metadata field: {name}"))
}

fn supported(package: &str, version: u8) -> bool {
    matches!(
        (package, version),
        ("comp" | "distrib" | "groups", 1) | ("fbc", 1..=3)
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

pub(crate) fn declarations(packages: &Packages, out: &mut String) -> Result<()> {
    for (name, &version) in packages {
        if !supported(name, version) {
            return Err(invalid(name));
        }
        write!(
            out,
            r#" xmlns:{name}="{BASE}{name}/version{version}" {name}:required="{}""#,
            matches!(name.as_str(), "comp" | "distrib")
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
        let required = match a.value() {
            "true" | "1" => true,
            "false" | "0" => false,
            _ => return Err(invalid(a.name())),
        };
        if a.name() != "required"
            || required != matches!(p, "comp" | "distrib")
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
        check_name(key, packages, allow_core)?;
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
    v: u8,
    out: &mut String,
) -> Result<()> {
    for (tag, raw) in [("notes", notes), ("annotation", annotation)] {
        if let Some(raw) = raw {
            metadata(raw, tag, v)?;
            out.push_str(raw);
        }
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
            version,
            &mut start,
        )?;
        if !self.cv_terms.is_empty() {
            if self.annotation.is_some() {
                return Err(invalid("choose annotation or cv_terms"));
            }
            start.push_str(&cv_annotation(&self.cv_terms, meta)?);
        }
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
    Ok(Element {
        tag,
        attributes,
        children: ext.children,
        notes: ext.notes,
        annotation: ext.annotation,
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
            ext.attributes
                .insert(qualified(ns, a.name(), packages)?, a.value().to_owned());
        }
    }
    for child in node.children() {
        if !child.is_element() {
            if child.is_comment()
                || child.is_pi()
                || child.text().is_some_and(|s| !s.trim().is_empty())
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
