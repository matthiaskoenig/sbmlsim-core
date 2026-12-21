//! Source-preserving parameter, initial assignment and distrib edits.
use crate::symbols::{append, apply, fragment, group, insert, prefix};
use crate::{Error, Result, extensions, parse_xml, valid_sid};
use roxmltree::Node;
use sbmlsim_sbml::math::MATHML_NS;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Augmentation {
    /// Constant dimensionless parameters. A missing value is assigned by MathML.
    pub parameters: Vec<(String, Option<f64>)>,
    /// Unconditional initial assignments, as complete MathML expressions.
    pub assignments: Vec<(String, String)>,
    /// Parameter selecting the active branch for every conditional assignment.
    pub selector: Option<String>,
    /// Each target and its ordered selector values and MathML expressions.
    pub branches: Vec<(String, Vec<(u32, String)>)>,
}

fn model_value(model: Node, target: &str) -> Result<String> {
    for (list, kind, attr) in [
        ("listOfParameters", "parameter", "value"),
        ("listOfCompartments", "compartment", "size"),
    ] {
        if let Some(parent) = group(model, list)
            && let Some(node) = parent.children().find(|n| {
                n.tag_name().namespace() == parent.tag_name().namespace()
                    && n.tag_name().name() == kind
                    && n.attribute("id") == Some(target)
            })
        {
            let value = node
                .attribute(attr)
                .unwrap_or("NaN")
                .trim()
                .parse::<f64>()
                .map_err(|_| Error::Invalid(format!("invalid {attr} of '{target}'")))?;
            return Ok(if value.is_nan() {
                "<notanumber/>".into()
            } else if value == f64::INFINITY {
                "<infinity/>".into()
            } else if value == f64::NEG_INFINITY {
                "<apply><minus/><infinity/></apply>".into()
            } else {
                format!(r#"<cn type="real"> {value} </cn>"#)
            });
        }
    }
    Err(Error::Request(format!(
        "'{target}' is no parameter and no compartment of the model."
    )))
}

fn piecewise(
    model: Node,
    target: &str,
    old: Option<Node>,
    selector: Option<&str>,
    pieces: &[(u32, String)],
) -> Result<String> {
    let selector = selector
        .filter(|s| valid_sid(s))
        .ok_or_else(|| Error::Request("missing or invalid selector".into()))?;
    let mut math = format!(r#"<math xmlns="{MATHML_NS}"><piecewise>"#);
    for (selected, formula) in pieces {
        let doc = parse_xml(formula)?;
        let root = doc.root_element();
        let body = root
            .first_element_child()
            .filter(|_| root.has_tag_name((MATHML_NS, "math")))
            .ok_or_else(|| Error::Request("expected a MathML expression".into()))?;
        write!(math, r#"<piece>{}<apply><eq/><ci> {selector} </ci><cn type="integer"> {selected} </cn></apply></piece>"#, extensions::fragment(formula, body)?).unwrap();
    }
    math.push_str("<otherwise>");
    if let Some(assignment) = old {
        let missing = |where_: &str| {
            Error::Invalid(format!(
                "The initial assignment of '{target}' of the model has no math{where_}."
            ))
        };
        let mut body = assignment
            .children()
            .find(|n| n.has_tag_name((MATHML_NS, "math")))
            .and_then(|n| n.first_element_child())
            .ok_or_else(|| missing(""))?;
        if body.has_tag_name((MATHML_NS, "semantics")) {
            body = body
                .first_element_child()
                .ok_or_else(|| missing(" in its semantics"))?;
        }
        math.push_str(&extensions::fragment(model.document().input_text(), body)?);
    } else {
        math.push_str(&model_value(model, target)?);
    }
    math.push_str("</otherwise></piecewise></math>");
    Ok(math)
}

/// Add parameters and assignments in SBML Core order without rounding existing values.
pub fn augment(xml: &str, plan: &Augmentation) -> Result<String> {
    let doc = parse_xml(xml)?;
    let model = group(doc.root_element(), "model")
        .ok_or_else(|| Error::Invalid("The SBML of the model has no model.".into()))?;
    let mut patches = Vec::new();
    let mut tail = String::new();
    let params = group(model, "listOfParameters");
    let mut seen: HashSet<_> = params
        .into_iter()
        .flat_map(|p| p.children())
        .filter_map(|n| n.attribute("id"))
        .collect();
    let p = prefix(xml, params.unwrap_or(model));
    let mut added = String::new();
    for (id, value) in &plan.parameters {
        if !valid_sid(id) || !seen.insert(id) {
            return Err(Error::Request(format!(
                "invalid or duplicate parameter '{id}'"
            )));
        }
        write!(added, r#"<{p}parameter id="{id}""#).unwrap();
        if let Some(value) = value {
            if !value.is_finite() {
                return Err(Error::Request(format!("non-finite value for '{id}'")));
            }
            write!(added, r#" value="{value}""#).unwrap();
        }
        added.push_str(r#" units="dimensionless" constant="true"/>"#);
    }
    insert(
        xml,
        model,
        "listOfParameters",
        added,
        &mut patches,
        &mut tail,
    );

    let list = group(model, "listOfInitialAssignments");
    let existing: HashMap<_, _> = list
        .into_iter()
        .flat_map(|p| p.children())
        .filter(|n| {
            n.tag_name().namespace() == model.tag_name().namespace()
                && n.tag_name().name() == "initialAssignment"
        })
        .filter_map(|n| n.attribute("symbol").map(|id| (id, n)))
        .collect();
    let p = prefix(xml, list.unwrap_or(model));
    let mut added = String::new();
    let mut targets = HashSet::new();
    let mut assign = |target: &str, math: &str| -> Result<()> {
        if !valid_sid(target) || !targets.insert(target.to_owned()) {
            return Err(Error::Request(format!(
                "invalid or duplicate target '{target}'"
            )));
        }
        if let Some(&old) = existing.get(target) {
            if let Some(body) = old.children().find(|n| n.has_tag_name((MATHML_NS, "math"))) {
                patches.push((body.range(), math.to_owned()));
            } else {
                append(xml, old, math.to_owned(), &mut patches);
            }
        } else {
            write!(
                added,
                r#"<{p}initialAssignment symbol="{target}">{math}</{p}initialAssignment>"#
            )
            .unwrap();
        }
        Ok(())
    };
    for (target, formula) in &plan.assignments {
        assign(target, fragment(formula, MATHML_NS, "math")?)?;
    }
    for (target, pieces) in &plan.branches {
        let math = piecewise(
            model,
            target,
            existing.get(target.as_str()).copied(),
            plan.selector.as_deref(),
            pieces,
        )?;
        assign(target, &math)?;
    }
    insert(
        xml,
        model,
        "listOfInitialAssignments",
        added,
        &mut patches,
        &mut tail,
    );
    if !tail.is_empty() {
        append(xml, model, tail, &mut patches);
    }
    // Panel bundles are written as UTF-8. SBML requires the encoding declaration.
    let text = xml.trim_start_matches('\u{feff}');
    let end = if text
        .strip_prefix("<?xml")
        .is_some_and(|s| s.starts_with(char::is_whitespace))
    {
        text.find("?>").map_or(0, |i| i + 2)
    } else {
        0
    };
    patches.push((
        0..xml.len() - text.len() + end,
        r#"<?xml version="1.0" encoding="UTF-8"?>"#.into(),
    ));
    apply(xml, patches)
}

const DISTRIB: &str = "http://www.sbml.org/sbml/symbols/distrib/";

fn draw_label(math: Node) -> Option<String> {
    let parent = math.parent_element()?;
    let kind = parent.tag_name().name();
    if kind == "initialAssignment" {
        return None;
    }
    let draw = math
        .descendants()
        .filter(|n| n.tag_name().name() == "csymbol")
        .find_map(|n| n.attribute("definitionURL")?.strip_prefix(DISTRIB))?;
    let label = if let Some(target) = parent
        .attribute("variable")
        .or_else(|| parent.attribute("symbol"))
    {
        format!("{kind} of '{target}'")
    } else if let Some((owner, id)) = parent
        .ancestors()
        .find_map(|n| Some((n, n.attribute("id")?)))
    {
        if owner == parent {
            format!("{kind} '{id}'")
        } else {
            format!("{kind} of {} '{id}'", owner.tag_name().name())
        }
    } else {
        kind.to_owned()
    };
    Some(format!("{label} ({draw})"))
}

/// Drop distrib package metadata without changing any executable mathematics.
pub fn strip_distrib(xml: &str) -> Result<String> {
    let doc = parse_xml(xml)?;
    let mut patches = Vec::new();
    let mut draws = Vec::new();
    let mut skip = 0;
    let distrib = |uri: &str| uri.contains("/distrib/");
    for node in doc.descendants().filter(Node::is_element) {
        if node.range().start < skip {
            continue;
        }
        if node.tag_name().namespace().is_some_and(distrib) {
            skip = node.range().end;
            patches.push((node.range(), String::new()));
            continue;
        }
        if node.tag_name().name() == "math"
            && let Some(label) = draw_label(node)
        {
            draws.push(label);
        }
        for attr in node
            .attributes()
            .filter(|a| a.namespace().is_some_and(distrib))
        {
            patches.push((attr.range(), String::new()));
        }
        for ns in node.namespaces().filter(|n| distrib(n.uri())) {
            if let Some(range) = sbmlsim_reader::namespace_declaration(node, ns.name()) {
                patches.push((range, String::new()));
            }
        }
    }
    if !draws.is_empty() {
        return Err(Error::Unsupported(format!(
            "A math of the model outside an initial assignment uses a distribution function of distrib, which would change its simulation: {}.",
            draws.join(", ")
        )));
    }
    apply(xml, patches)
}
