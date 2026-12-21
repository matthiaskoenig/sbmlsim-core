//! Source-preserving additions and removals for compiled network models.
use crate::{Error, Result, parse_xml, valid_sid};
use roxmltree::Node;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::ops::Range;

const DERIVED: &str = "https://github.com/matthiaskoenig/sbmlsim/derived";

/// One atomic edit of a model's network parameters, rules and derivation.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NetworkEdit {
    /// New dimensionless parameters in model order. Only frozen parameters have a value.
    pub parameters: Vec<(String, Option<f64>)>,
    /// Assignment targets and their complete MathML.
    pub rules: Vec<(String, String)>,
    /// Constant flags of pre-existing model parameters.
    pub constants: HashMap<String, bool>,
    /// IDs of parameters to remove.
    pub remove_parameters: HashSet<String>,
    /// Variables whose assignment rules are removed.
    pub remove_rules: HashSet<String>,
    /// The new derivation element, absent when stripping an existing record.
    pub derivation: Option<String>,
}

pub(crate) type Patches = Vec<(Range<usize>, String)>;

fn qname<'a>(xml: &'a str, node: Node) -> &'a str {
    xml[node.range().start + 1..]
        .split([' ', '\n', '\r', '\t', '/', '>'])
        .next()
        .unwrap()
}

pub(crate) fn prefix<'a>(xml: &'a str, node: Node) -> &'a str {
    qname(xml, node)
        .strip_suffix(node.tag_name().name())
        .unwrap()
}

pub(crate) fn append(xml: &str, parent: Node, content: String, patches: &mut Patches) {
    let span = parent.range();
    let raw = &xml[span.clone()];
    if raw.ends_with("/>") {
        patches.push((
            span.end - 2..span.end,
            format!(">{content}</{}>", qname(xml, parent)),
        ));
    } else {
        let pos = span.start + raw.rfind("</").unwrap();
        patches.push((pos..pos, content));
    }
}

fn order(name: &str) -> usize {
    match name {
        "notes" => 0,
        "annotation" => 1,
        "listOfFunctionDefinitions"
        | "listOfUnitDefinitions"
        | "listOfCompartmentTypes"
        | "listOfSpeciesTypes"
        | "listOfCompartments"
        | "listOfSpecies" => 2,
        "listOfParameters" => 3,
        "listOfInitialAssignments" => 4,
        "listOfRules" => 5,
        _ => 6,
    }
}

/// Add to a list or insert it in Core order. Insertions at the end of a self-closing
/// model must share the same replacement of its closing slash.
pub(crate) fn insert(
    xml: &str,
    model: Node,
    group: &str,
    content: String,
    patches: &mut Patches,
    tail: &mut String,
) {
    if content.is_empty() {
        return;
    }
    let ns = model.tag_name().namespace();
    let mut list = model
        .children()
        .filter(|n| n.is_element() && n.tag_name().namespace() == ns);
    if let Some(parent) = list.clone().find(|n| n.tag_name().name() == group) {
        append(xml, parent, content, patches);
        return;
    }
    let p = prefix(xml, model);
    let wrapped = format!("<{p}{group}>{content}</{p}{group}>");
    if let Some(next) = list.find(|n| order(n.tag_name().name()) > order(group)) {
        let start = next.range().start;
        patches.push((start..start, wrapped));
    } else {
        tail.push_str(&wrapped);
    }
}

pub(crate) fn fragment<'a>(xml: &'a str, ns: &str, name: &str) -> Result<&'a str> {
    let doc = parse_xml(xml)?;
    let element = doc.root_element();
    if !element.has_tag_name((ns, name)) {
        return Err(Error::Request(format!("expected <{name}> in {ns}")));
    }
    Ok(&xml[element.range()])
}

fn remove_children(
    parent: Node,
    key: &str,
    ids: &HashSet<String>,
    patches: &mut Patches,
) -> Result<()> {
    let mut removals = Vec::new();
    let mut retained = false;
    for node in parent.children().filter(Node::is_element) {
        if node.tag_name().namespace() == parent.tag_name().namespace()
            && let Some(id) = node.attribute(key)
            && ids.contains(id)
        {
            if key == "variable" && node.tag_name().name() != "assignmentRule" {
                return Err(Error::Request(format!(
                    "rule of '{id}' is not an assignment rule"
                )));
            }
            removals.push((node.range(), String::new()));
        } else {
            retained = true;
        }
    }
    if retained {
        patches.extend(removals);
    } else if !removals.is_empty() {
        patches.push((parent.range(), String::new()));
    }
    Ok(())
}

pub(crate) fn group<'a, 'i>(parent: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    parent.children().find(|node| {
        node.is_element()
            && node.tag_name().namespace() == parent.tag_name().namespace()
            && node.tag_name().name() == name
    })
}

pub(crate) fn apply(xml: &str, mut patches: Patches) -> Result<String> {
    patches.sort_by_key(|(span, _)| (span.start, span.end));
    let mut out = String::with_capacity(xml.len());
    let mut cursor = 0;
    for (span, value) in patches {
        if span.start < cursor {
            return Err(Error::Request("conflicting SBML edits".into()));
        }
        out.push_str(&xml[cursor..span.start]);
        out.push_str(&value);
        cursor = span.end;
    }
    out.push_str(&xml[cursor..]);
    parse_xml(&out)?;
    Ok(out)
}

fn annotation_edit(
    xml: &str,
    model: Node,
    name: &str,
    namespaces: &[&str],
    replacement: Option<&str>,
    patches: &mut Patches,
    tail: &mut String,
) -> Result<()> {
    let current = namespaces
        .first()
        .ok_or_else(|| Error::Request("missing annotation namespace".into()))?;
    let mut content = replacement
        .map(|text| fragment(text, current, name))
        .transpose()?;
    if let Some(annotation) = group(model, "annotation") {
        let start = patches.len();
        let mut retained = false;
        for node in annotation.children() {
            if node.is_element()
                && node.tag_name().name() == name
                && node
                    .tag_name()
                    .namespace()
                    .is_some_and(|ns| namespaces.contains(&ns))
            {
                patches.push((node.range(), content.take().unwrap_or_default().to_owned()));
            } else if !node.is_text() || !node.text().unwrap_or_default().trim().is_empty() {
                retained = true;
            }
        }
        if !retained
            && replacement.is_none()
            && patches.len() != start
            && annotation.attributes().next().is_none()
        {
            patches.truncate(start);
            patches.push((annotation.range(), String::new()));
        }
    }
    if let Some(element) = content {
        insert(xml, model, "annotation", element.to_owned(), patches, tail);
    }
    Ok(())
}

/// Replace one model annotation, also removing previous schema versions of that element.
/// The first namespace is the current schema. Passing no fragment removes the annotation.
///
/// # Errors
/// Invalid input, empty namespace list or a replacement of the wrong element or namespace.
pub fn replace_annotation(
    xml: &str,
    name: &str,
    namespaces: &[String],
    replacement: Option<&str>,
) -> Result<String> {
    let document = parse_xml(xml)?;
    let root = document.root_element();
    if root.tag_name().name() != "sbml" {
        return Err(Error::Invalid("expected an SBML document".into()));
    }
    let model = group(root, "model").ok_or_else(|| Error::Invalid("missing model".into()))?;
    let mut patches = Vec::new();
    let mut tail = String::new();
    let namespaces: Vec<_> = namespaces.iter().map(String::as_str).collect();
    annotation_edit(
        xml,
        model,
        name,
        &namespaces,
        replacement,
        &mut patches,
        &mut tail,
    )?;
    if !tail.is_empty() {
        append(xml, model, tail, &mut patches);
    }
    apply(xml, patches)
}

/// Apply a network edit to SBML Level 2 or 3, keeping unrelated XML byte-for-byte.
///
/// # Errors
/// Invalid input, conflicting edits, unknown targets or malformed inserted fragments.
pub fn network_edit(xml: &str, plan: &NetworkEdit) -> Result<String> {
    let document = parse_xml(xml)?;
    let root = document.root_element();
    if root.tag_name().name() != "sbml" || !matches!(root.attribute("level"), Some("2" | "3")) {
        return Err(Error::Invalid("expected Level 2 or 3 SBML".into()));
    }
    let ns = root.tag_name().namespace();
    let model = group(root, "model").ok_or_else(|| Error::Invalid("missing model".into()))?;
    let mut patches = Vec::new();
    let mut tail = String::new();
    annotation_edit(
        xml,
        model,
        "derived",
        &[DERIVED],
        plan.derivation.as_deref(),
        &mut patches,
        &mut tail,
    )?;

    let parameters = group(model, "listOfParameters");
    let rules = group(model, "listOfRules");
    let mut seen = HashSet::new();
    if let Some(parent) = parameters {
        for node in parent.children().filter(|n| {
            n.is_element() && n.tag_name().namespace() == ns && n.tag_name().name() == "parameter"
        }) {
            let Some(id) = node.attribute("id") else {
                continue;
            };
            seen.insert(id);
            if let Some(flag) = plan.constants.get(id) {
                if let Some(attr) = node
                    .attributes()
                    .find(|a| a.namespace().is_none() && a.name() == "constant")
                {
                    patches.push((attr.range_value(), flag.to_string()));
                } else {
                    let pos = node.range().start + 1 + qname(xml, node).len();
                    patches.push((pos..pos, format!(r#" constant="{flag}""#)));
                }
            }
        }
        remove_children(parent, "id", &plan.remove_parameters, &mut patches)?;
    }
    for id in plan.constants.keys().chain(&plan.remove_parameters) {
        if !seen.contains(id.as_str()) {
            return Err(Error::Request(format!("unknown parameter '{id}'")));
        }
    }
    if let Some(parent) = rules {
        remove_children(parent, "variable", &plan.remove_rules, &mut patches)?;
    }
    let p = prefix(xml, parameters.unwrap_or(model));
    let mut added = String::new();
    for (id, value) in &plan.parameters {
        if !valid_sid(id) || !seen.insert(id.as_str()) {
            return Err(Error::Request(format!(
                "invalid or duplicate parameter '{id}'"
            )));
        }
        write!(
            added,
            r#"<{p}parameter id="{id}" units="dimensionless" constant="{}""#,
            value.is_some()
        )
        .unwrap();
        if let Some(value) = value {
            if !value.is_finite() {
                return Err(Error::Request(format!("non-finite value for '{id}'")));
            }
            write!(added, r#" value="{value}""#).unwrap();
        }
        added.push_str("/>");
    }
    insert(
        xml,
        model,
        "listOfParameters",
        added,
        &mut patches,
        &mut tail,
    );

    let p = prefix(xml, rules.unwrap_or(model));
    let mut added = String::new();
    let mut targets = HashSet::new();
    for (id, mathml) in &plan.rules {
        if !valid_sid(id) || !seen.contains(id.as_str()) || !targets.insert(id) {
            return Err(Error::Request(format!(
                "invalid or duplicate rule target '{id}'"
            )));
        }
        let math = fragment(mathml, sbmlsim_sbml::math::MATHML_NS, "math")?;
        write!(
            added,
            r#"<{p}assignmentRule variable="{id}">{math}</{p}assignmentRule>"#
        )
        .unwrap();
    }
    insert(xml, model, "listOfRules", added, &mut patches, &mut tail);
    if !tail.is_empty() {
        append(xml, model, tail, &mut patches);
    }

    apply(xml, patches)
}
