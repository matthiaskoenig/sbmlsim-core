//! Structured SBML metadata with opaque preservation of application XML.
use crate::{
    Error, Result,
    extensions::{CvTerm, escape},
    parse_xml, valid_sid,
};
use roxmltree::Node;
use sbmlsim_reader::rdf::{self, BIO, MODEL, RDF, target};
use serde::{Deserialize, Serialize};
use std::fmt::Write;

const DC: &str = "http://purl.org/dc/elements/1.1/";
const TERMS: &str = "http://purl.org/dc/terms/";
const VC: &str = "http://www.w3.org/2001/vcard-rdf/3.0#";
const VC4: &str = "http://www.w3.org/2006/vcard/ns#";
const KVP: &str = "http://sbml.org/fbc/keyvaluepair";

#[derive(Default, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Annotation {
    pub cv_terms: Vec<CvTerm>,
    pub key_value_pairs: Vec<Pair>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub history: Option<History>,
    /// Uninterpreted XML with the managed fields removed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extra: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pair {
    pub key: String,
    pub value: String,
    pub uri: Option<String>,
}

#[derive(Default, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct History {
    pub creators: Vec<Creator>,
    pub created: Option<String>,
    pub modified: Vec<String>,
}

#[derive(Default, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Creator {
    pub family_name: String,
    pub given_name: String,
    pub email: String,
    pub organization: String,
}

fn invalid(message: &str) -> Error {
    Error::Unsupported(format!("annotation: {message}"))
}

fn clean(node: Node) -> bool {
    node.children()
        .all(|c| c.is_element() || (c.is_text() && c.text().is_none_or(|t| t.trim().is_empty())))
}
fn elements<'a, 'b>(node: Node<'a, 'b>) -> impl Iterator<Item = Node<'a, 'b>> {
    node.children().filter(Node::is_element)
}
fn only<'a, 'b>(node: Node<'a, 'b>, ns: &str, name: &str) -> Option<Node<'a, 'b>> {
    let mut items = elements(node);
    let child = items.next()?;
    (items.next().is_none() && clean(node) && child.has_tag_name((ns, name))).then_some(child)
}
fn resource(node: Node) -> bool {
    node.attributes().len() == 0
        || (node.attributes().len() == 1 && node.attribute((RDF, "parseType")) == Some("Resource"))
}
fn value(node: Node) -> Option<String> {
    if node.attributes().len() != 0 || node.children().any(|c| !c.is_text()) {
        return None;
    }
    Some(node.children().filter_map(|c| c.text()).collect())
}

fn creator(node: Node) -> Option<Creator> {
    if !node.has_tag_name((RDF, "li")) || !resource(node) || !clean(node) {
        return None;
    }
    let mut c = Creator::default();
    let mut named = false;
    for field in elements(node) {
        let t = field.tag_name();
        match (t.namespace()?, t.name()) {
            (VC, "N") | (VC4, "hasName") if !named && resource(field) && clean(field) => {
                named = true;
                for child in elements(field) {
                    let tag = child.tag_name();
                    match (tag.namespace()?, tag.name()) {
                        (VC, "Given") | (VC4, "given-name") if c.given_name.is_empty() => {
                            c.given_name = value(child)?
                        }
                        (VC, "Family") | (VC4, "family-name") if c.family_name.is_empty() => {
                            c.family_name = value(child)?
                        }
                        _ => return None,
                    }
                }
            }
            (VC, "EMAIL") | (VC4, "hasEmail") if c.email.is_empty() => c.email = value(field)?,
            (VC, "ORG") if c.organization.is_empty() && resource(field) => {
                c.organization = value(only(field, VC, "Orgname")?)?
            }
            (VC4, "organization-name") if c.organization.is_empty() => {
                c.organization = value(field)?
            }
            _ => return None,
        }
    }
    Some(c)
}

fn cv(node: Node) -> Option<CvTerm> {
    let prop = rdf::property(node)?;
    let bag = prop.bag;
    if node.attributes().len() != 0
        || !clean(node)
        || elements(node).count() != 1
        || bag.attributes().len() != 0
        || !valid_sid(prop.name)
    {
        return None;
    }
    let mut resources = Vec::new();
    let mut resource_notes = Vec::new();
    for child in bag.children() {
        if child.is_text() {
            let text = child.text()?;
            if !text.trim().is_empty() {
                // Some models label each URI with "# symbol" after the li.
                // Keep labels attached to their resource when rebuilding RDF.
                if resources.is_empty() || !is_label(text) {
                    return None;
                }
                resource_notes.resize(resources.len(), String::new());
                resource_notes.last_mut()?.push_str(text);
            }
            continue;
        }
        let uri = rdf::resource(child)?;
        if child.attributes().len() != 1 || !clean(child) || child.first_element_child().is_some() {
            return None;
        }
        resources.push(uri.to_owned());
    }
    (!resources.is_empty()).then(|| CvTerm {
        qualifier: format!("{}:{}", prop.prefix, prop.name),
        resources,
        resource_notes,
    })
}

fn is_label(text: &str) -> bool {
    text.trim().starts_with('#') && text.trim().lines().count() == 1
}

fn pairs(group: Node) -> Result<Vec<Pair>> {
    if group.attributes().len() != 0 || !clean(group) {
        return Err(invalid("key-value list metadata"));
    }
    let mut result = Vec::new();
    for item in elements(group) {
        if !item.has_tag_name((KVP, "keyValuePair"))
            || item
                .attributes()
                .any(|a| a.namespace().is_some() || !matches!(a.name(), "key" | "value" | "uri"))
            || !clean(item)
            || item.first_element_child().is_some()
        {
            return Err(invalid("key-value metadata"));
        }
        result.push(Pair {
            key: item
                .attribute("key")
                .filter(|s| !s.is_empty())
                .ok_or_else(|| invalid("missing key"))?
                .into(),
            value: item.attribute("value").unwrap_or_default().into(),
            uri: item.attribute("uri").map(str::to_owned),
        });
    }
    if result.is_empty() {
        return Err(invalid("empty key-value list"));
    }
    Ok(result)
}

// Validate the calendar and offset without depending on a clock or time zone.
// The factory preserves whole seconds, including the original numeric offset.
fn check_date(date: &str) -> Result<()> {
    let valid = match date.len() {
        19 => chrono::NaiveDateTime::parse_from_str(date, "%Y-%m-%dT%H:%M:%S").is_ok(),
        20 | 25 => chrono::DateTime::parse_from_rfc3339(date).is_ok(),
        _ => false,
    };
    if !valid || date.as_bytes().get(10) != Some(&b'T') {
        return Err(invalid("expected a whole-second W3CDTF timestamp"));
    }
    Ok(())
}

fn read_property(node: Node, data: &mut Annotation) -> Result<bool> {
    let t = node.tag_name();
    match (t.namespace(), t.name()) {
        (Some(DC | TERMS), "creator") => {
            let history = data.history.get_or_insert_default();
            let bag = only(node, RDF, "Bag")
                .filter(|b| b.attributes().len() == 0 && clean(*b))
                .ok_or_else(|| invalid("creator bag"))?;
            if !history.creators.is_empty() || node.attributes().len() != 0 {
                return Err(invalid("creator attributes or duplicates"));
            }
            history.creators = elements(bag)
                .map(creator)
                .collect::<Option<_>>()
                .ok_or_else(|| invalid("unrepresentable vCard"))?;
        }
        (Some(TERMS), "created" | "modified") => {
            let history = data.history.get_or_insert_default();
            let date = only(node, TERMS, "W3CDTF")
                .filter(|_| resource(node))
                .and_then(value)
                .ok_or_else(|| invalid("date"))?;
            check_date(&date)?;
            if t.name() == "modified" {
                history.modified.push(date);
            } else if history.created.replace(date).is_some() {
                return Err(invalid("duplicate creation date"));
            }
        }
        _ => {
            if let Some(term) = cv(node) {
                data.cv_terms.push(term)
            } else {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// Read the description of this element only. Other subjects and nested
/// qualifiers remain opaque. Remove recognized XML spans from the remainder.
pub fn decode(xml: &str, meta_id: &str) -> Result<Annotation> {
    let doc = parse_xml(xml)?;
    let root = doc.root_element();
    if !root.has_tag_name("annotation")
        || root.tag_name().namespace().is_some_and(|s| {
            !matches!(
                s,
                "http://www.sbml.org/sbml/level3/version1/core"
                    | "http://www.sbml.org/sbml/level3/version2/core"
            )
        })
        || root.range() != (0..xml.len())
        || root.attributes().len() != 0
        || !clean(root)
        || root.descendants().any(|n| n.is_pi())
    {
        return Err(invalid("expected annotation wrapper"));
    }
    let mut data = Annotation::default();
    let mut remove = Vec::new();
    let mut seen_rdf = false;
    let mut matched = false;
    for child in elements(root) {
        if child.has_tag_name((KVP, "listOfKeyValuePairs")) {
            if !data.key_value_pairs.is_empty() {
                return Err(invalid("duplicate key-value list"));
            }
            data.key_value_pairs = pairs(child)?;
            remove.push(child.range());
        } else if child.has_tag_name((RDF, "RDF")) {
            if seen_rdf {
                return Err(invalid("duplicate RDF graph"));
            }
            seen_rdf = true;
            for desc in elements(child).filter(|n| target(*n, meta_id)) {
                if matched {
                    return Err(invalid("ambiguous RDF target"));
                }
                matched = true;
                let start = remove.len();
                for prop in elements(desc) {
                    if read_property(prop, &mut data)? {
                        remove.push(prop.range());
                    }
                }
                if remove.len() > start
                    && remove.len() - start == elements(desc).count()
                    && clean(desc)
                    && desc.attributes().len() == 1
                {
                    remove.truncate(start);
                    let entire = clean(child)
                        && child.attributes().len() == 0
                        && elements(child).count() == 1;
                    remove.push(if entire { child.range() } else { desc.range() });
                }
            }
        }
    }
    if data.history.as_ref().is_some_and(|h| h.creators.is_empty()) {
        return Err(invalid("missing creators"));
    }
    if remove.len() != elements(root).count()
        || remove
            .iter()
            .zip(elements(root))
            .any(|(r, n)| *r != n.range())
    {
        let mut extra = String::with_capacity(xml.len());
        let mut pos = 0;
        for r in remove {
            extra.push_str(&xml[pos..r.start]);
            pos = r.end;
        }
        extra.push_str(&xml[pos..]);
        data.extra = Some(extra);
    }
    Ok(data)
}

fn history_xml(history: &History, v: u8, out: &mut String) -> Result<()> {
    if history.creators.is_empty() {
        return Err(invalid("missing creators"));
    }
    out.push_str("<dcterms:creator><rdf:Bag>");
    for c in &history.creators {
        out.push_str(r#"<rdf:li rdf:parseType="Resource">"#);
        let (name, family, given, email) = if v == 1 {
            ("vCard:N", "vCard:Family", "vCard:Given", "vCard:EMAIL")
        } else {
            (
                "vCard4:hasName",
                "vCard4:family-name",
                "vCard4:given-name",
                "vCard4:hasEmail",
            )
        };
        if !c.family_name.is_empty() || !c.given_name.is_empty() {
            write!(out, r#"<{name} rdf:parseType="Resource">"#).unwrap();
            for (tag, text) in [(family, &c.family_name), (given, &c.given_name)] {
                if !text.is_empty() {
                    write!(out, "<{tag}>{}</{tag}>", escape(text)).unwrap();
                }
            }
            write!(out, "</{name}>").unwrap();
        }
        if !c.email.is_empty() {
            write!(out, "<{email}>{}</{email}>", escape(&c.email)).unwrap();
        }
        if !c.organization.is_empty() {
            let org = escape(&c.organization);
            if v == 1 {
                write!(out,r#"<vCard:ORG rdf:parseType="Resource"><vCard:Orgname>{org}</vCard:Orgname></vCard:ORG>"#).unwrap();
            } else {
                write!(
                    out,
                    "<vCard4:organization-name>{org}</vCard4:organization-name>"
                )
                .unwrap();
            }
        }
        out.push_str("</rdf:li>");
    }
    out.push_str("</rdf:Bag></dcterms:creator>");
    for (name, date) in history
        .created
        .iter()
        .map(|d| ("created", d))
        .chain(history.modified.iter().map(|d| ("modified", d)))
    {
        check_date(date)?;
        write!(out,r#"<dcterms:{name} rdf:parseType="Resource"><dcterms:W3CDTF>{}</dcterms:W3CDTF></dcterms:{name}>"#,escape(date)).unwrap();
    }
    Ok(())
}

fn properties(terms: &[CvTerm], history: Option<&History>, version: u8) -> Result<String> {
    let mut out = String::new();
    if let Some(h) = history {
        history_xml(h, version, &mut out)?;
    }
    for term in terms {
        let q = &term.qualifier;
        if !matches!(q.split_once(':'), Some(("bqbiol"|"bqmodel",n)) if valid_sid(n))
            || term.resources.is_empty()
        {
            return Err(invalid("invalid qualifier or empty resource list"));
        }
        write!(out, "<{q}><rdf:Bag>").unwrap();
        if term.resource_notes.len() > term.resources.len() {
            return Err(invalid("RDF labels without a resource"));
        }
        for (index, uri) in term.resources.iter().enumerate() {
            if uri.trim().is_empty() {
                return Err(invalid("empty RDF resource"));
            }
            write!(out, r#"<rdf:li rdf:resource="{}"/>"#, escape(uri)).unwrap();
            if let Some(note) = term.resource_notes.get(index).filter(|s| !s.is_empty()) {
                if !is_label(note) {
                    return Err(invalid("invalid RDF resource label"));
                }
                out.push_str(&escape(note));
            }
        }
        write!(out, "</rdf:Bag></{q}>").unwrap();
    }
    Ok(out)
}

fn namespaces(history: bool) -> String {
    let mut ns = format!(r#" xmlns:rdf="{RDF}" xmlns:bqbiol="{BIO}" xmlns:bqmodel="{MODEL}""#);
    if history {
        write!(
            ns,
            r#" xmlns:dcterms="{TERMS}" xmlns:vCard="{VC}" xmlns:vCard4="{VC4}""#
        )
        .unwrap();
    }
    ns
}

pub(crate) fn cv_annotation(terms: &[CvTerm], meta: Option<&str>) -> Result<String> {
    rdf_xml(terms, None, meta.unwrap_or_default(), 1)
}

fn rdf_xml(terms: &[CvTerm], history: Option<&History>, meta: &str, version: u8) -> Result<String> {
    if meta.is_empty() {
        return Err(invalid("RDF requires meta_id"));
    }
    let props = properties(terms, history, version)?;
    let ns = namespaces(history.is_some());
    Ok(format!(
        r##"<annotation><rdf:RDF{ns}><rdf:Description rdf:about="#{}">{props}</rdf:Description></rdf:RDF></annotation>"##,
        escape(meta)
    ))
}

// Splice into the original wrapper without rebinding prefixes on unknown
// content. This also handles a source written as a self-closing element.
fn insert(xml: &str, parent: Node, content: &str) -> String {
    let range = parent.range();
    let mut result = xml.to_owned();
    if xml[range.clone()].ends_with("/>") {
        let name = xml[range.start + 1..range.end]
            .split([' ', '\t', '\n', '\r', '/', '>'])
            .next()
            .unwrap();
        result.replace_range(range.end - 2..range.end, &format!(">{content}</{name}>"));
    } else {
        let pos = xml[..range.end].rfind("</").unwrap();
        result.insert_str(pos, content);
    }
    result
}

fn merge_rdf(xml: &str, meta: &str, rdf: &str) -> Result<String> {
    let doc = parse_xml(xml)?;
    let root = doc.root_element();
    let Some(graph) = elements(root).find(|n| n.has_tag_name((RDF, "RDF"))) else {
        return Ok(insert(
            xml,
            root,
            &rdf["<annotation>".len()..rdf.len() - "</annotation>".len()],
        ));
    };
    let generated = parse_xml(rdf)?;
    let description = generated
        .root_element()
        .first_element_child()
        .unwrap()
        .first_element_child()
        .unwrap();
    let ns = namespaces(true);
    let bind = |node: Node| {
        let mut part = rdf[node.range()].to_owned();
        let pos = part.find([' ', '>']).unwrap();
        part.insert_str(pos, &ns);
        part
    };
    if let Some(existing) = elements(graph).find(|n| target(*n, meta)) {
        let content: String = elements(description).map(bind).collect();
        Ok(insert(xml, existing, &content))
    } else {
        Ok(insert(xml, graph, &bind(description)))
    }
}

/// Write one annotation wrapper, combining RDF, FBC and retained XML.
pub fn build(data: &Annotation, meta_id: &str, version: u8) -> Result<String> {
    if !matches!(version, 1 | 2) {
        return Err(invalid("expected Level 3 version 1 or 2"));
    }
    let mut xml = data
        .extra
        .as_deref()
        .unwrap_or("<annotation></annotation>")
        .to_owned();
    if data.extra.is_some() {
        let existing = decode(&xml, meta_id)?;
        if !existing.cv_terms.is_empty()
            || existing.history.is_some()
            || !existing.key_value_pairs.is_empty()
        {
            return Err(invalid("extra contains managed metadata"));
        }
    }
    if !data.key_value_pairs.is_empty() {
        let mut pairs = format!(r#"<listOfKeyValuePairs xmlns="{KVP}">"#);
        for p in &data.key_value_pairs {
            if p.key.is_empty() {
                return Err(invalid("missing key"));
            }
            write!(
                pairs,
                r#"<keyValuePair key="{}" value="{}""#,
                escape(&p.key),
                escape(&p.value)
            )
            .unwrap();
            if let Some(uri) = &p.uri {
                write!(pairs, r#" uri="{}""#, escape(uri)).unwrap();
            }
            pairs.push_str("/>");
        }
        pairs.push_str("</listOfKeyValuePairs>");
        xml = insert(&xml, parse_xml(&xml)?.root_element(), &pairs);
    }
    if !data.cv_terms.is_empty() || data.history.is_some() {
        let rdf = rdf_xml(&data.cv_terms, data.history.as_ref(), meta_id, version)?;
        if data.extra.is_none() && data.key_value_pairs.is_empty() {
            xml = rdf;
        } else {
            xml = merge_rdf(&xml, meta_id, &rdf)?;
        }
    }
    parse_xml(&xml)?;
    Ok(xml)
}
