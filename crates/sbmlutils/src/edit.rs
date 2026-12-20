//! Batch edits against the original top-level SBML model. See EDITS.md.
use crate::{Error, Result, parse_xml, valid_sid};
use roxmltree::Node;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::ops::Range;

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Edit {
    SetParameter {
        id: String,
        value: f64,
    },
    AddParameter {
        id: String,
        value: f64,
        units: Option<String>,
        #[serde(default = "constant_default")]
        constant: bool,
    },
    SetCompartment {
        id: String,
        size: f64,
    },
    SetSpecies {
        id: String,
        initial_amount: Option<f64>,
        initial_concentration: Option<f64>,
    },
    SetName {
        id: String,
        name: String,
    },
    SetUnits {
        id: String,
        units: String,
    },
}

fn constant_default() -> bool {
    true
}

fn sid(id: &str) -> Result<&str> {
    if !valid_sid(id) {
        return Err(Error::Request(format!("invalid SId {id:?}")));
    }
    Ok(id)
}

fn number(value: f64) -> Result<String> {
    if !value.is_finite() {
        return Err(Error::Request("expected a finite number".into()));
    }
    Ok(value.to_string())
}

fn escaped(name: &str) -> Result<String> {
    let mut out = String::new();
    for c in name.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\n' => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            '\t' => out.push_str("&#9;"),
            '\0'..='\x1f' | '\u{fffe}' | '\u{ffff}' => {
                return Err(Error::Request("invalid XML character in name".into()));
            }
            _ => out.push(c),
        }
    }
    Ok(out)
}

type Changes = HashMap<&'static str, String>;

#[derive(Default)]
struct Plan<'a> {
    updates: HashMap<&'a str, Changes>,
    added: HashSet<&'a str>,
    parameters: String,
}

impl<'a> Plan<'a> {
    fn new(edits: &'a [Edit], prefix: &str) -> Result<Self> {
        let mut plan = Self::default();
        for edit in edits {
            let (id, attr, value) = match edit {
                Edit::AddParameter {
                    id,
                    value,
                    units,
                    constant,
                } => {
                    if !plan.added.insert(sid(id)?) {
                        return Err(Error::Request(format!("duplicate addition {id}")));
                    }
                    write!(
                        plan.parameters,
                        r#"<{prefix}parameter id="{id}" value="{}" constant="{constant}""#,
                        number(*value)?
                    )
                    .unwrap();
                    if let Some(units) = units {
                        write!(plan.parameters, r#" units="{}""#, sid(units)?).unwrap();
                    }
                    plan.parameters.push_str("/>");
                    continue;
                }
                Edit::SetParameter { id, value } => (id, "value", number(*value)?),
                Edit::SetCompartment { id, size } => (id, "size", number(*size)?),
                Edit::SetSpecies {
                    id,
                    initial_amount,
                    initial_concentration,
                } => match (initial_amount, initial_concentration) {
                    (Some(v), None) => (id, "initialAmount", number(*v)?),
                    (None, Some(v)) => (id, "initialConcentration", number(*v)?),
                    _ => {
                        return Err(Error::Request(
                            "set_species requires exactly one initial quantity".into(),
                        ));
                    }
                },
                Edit::SetName { id, name } => (id, "name", escaped(name)?),
                Edit::SetUnits { id, units } => (id, "units", sid(units)?.to_owned()),
            };
            let changes = plan.updates.entry(sid(id)?).or_default();
            if changes.insert(attr, value).is_some()
                || (changes.contains_key("initialAmount")
                    && changes.contains_key("initialConcentration"))
            {
                return Err(Error::Request(format!("conflicting edits for {id}")));
            }
        }
        Ok(plan)
    }

    fn check_collisions(&self, model: Node) -> Result<()> {
        if self.added.is_empty() {
            return Ok(());
        }
        let mut skip_until = 0;
        for node in model.descendants().filter(Node::is_element) {
            if node.range().start < skip_until {
                continue;
            }
            if matches!(
                node.tag_name().name(),
                "annotation"
                    | "notes"
                    | "math"
                    | "localParameter"
                    | "unitDefinition"
                    | "modelDefinition"
            ) {
                skip_until = node.range().end;
                continue;
            }
            for attr in node.attributes().filter(|a| a.name() == "id") {
                if self.added.contains(attr.value()) {
                    return Err(Error::Request(format!(
                        "id already exists: {}",
                        attr.value()
                    )));
                }
            }
        }
        Ok(())
    }
}

// Emit patches in document order so each unmodified source span is copied once.
struct Writer<'a> {
    xml: &'a str,
    cursor: usize,
    out: String,
}

impl Writer<'_> {
    fn replace(&mut self, span: Range<usize>, text: &str) {
        self.out.push_str(&self.xml[self.cursor..span.start]);
        self.out.push_str(text);
        self.cursor = span.end;
    }

    fn update(&mut self, node: Node, changes: Changes) -> Result<()> {
        let mut patches = Vec::new();
        let kind = node.tag_name().name();
        for (attr, value) in changes {
            let key = match (attr, kind) {
                ("units", "species") => "substanceUnits",
                ("name", _)
                | ("units", "parameter" | "compartment")
                | ("value", "parameter")
                | ("size", "compartment")
                | ("initialAmount" | "initialConcentration", "species") => attr,
                _ => return Err(Error::Request(format!("cannot set {attr} on {kind}"))),
            };
            let opposite = match key {
                "initialAmount" => core_attr(node, "initialConcentration"),
                "initialConcentration" => core_attr(node, "initialAmount"),
                _ => None,
            };
            if let Some(existing) = core_attr(node, key) {
                if opposite.is_some() {
                    return Err(Error::Invalid("species has both initial quantities".into()));
                }
                patches.push((existing.range_value(), value));
            } else if let Some(other) = opposite {
                patches.push((other.range_qname(), key.to_owned()));
                patches.push((other.range_value(), value));
            } else {
                let pos = node.range().start + 1 + qname(self.xml, node).len();
                patches.push((pos..pos, format!(r#" {key}="{value}""#)));
            }
        }
        // At most three properties per object. Tie-break insertions deterministically.
        patches.sort_unstable_by(|(a, x), (b, y)| (a.start, x).cmp(&(b.start, y)));
        for (span, value) in patches {
            self.replace(span, &value);
        }
        Ok(())
    }

    fn append(&mut self, node: Node, content: &str) {
        let span = node.range();
        let raw = &self.xml[span.clone()];
        if raw.ends_with("/>") {
            self.replace(
                span.end - 2..span.end,
                &format!(">{content}</{}>", qname(self.xml, node)),
            );
        } else {
            let pos = span.start + raw.rfind("</").unwrap();
            self.replace(pos..pos, content);
        }
    }
}

// roxmltree's unqualified attribute_node matches package attributes too.
fn core_attr<'a, 'input>(
    node: Node<'a, 'input>,
    key: &str,
) -> Option<roxmltree::Attribute<'a, 'input>> {
    node.attributes()
        .find(|a| a.namespace().is_none() && a.name() == key)
}

fn qname<'a>(xml: &'a str, node: Node) -> &'a str {
    xml[node.range().start + 1..]
        .split([' ', '\t', '\r', '\n', '/', '>'])
        .next()
        .unwrap()
}

/// Apply an atomic batch to a trusted Level 3 document. Validate semantics in the host.
pub fn apply(xml: &str, edits: &[Edit]) -> Result<String> {
    let doc = parse_xml(xml)?;
    apply_root(doc.root_element(), edits)
}

pub(crate) fn apply_root(root: Node, edits: &[Edit]) -> Result<String> {
    let xml = root.document().input_text();
    let ns = match core_attr(root, "version").map(|a| a.value()) {
        Some("1") => "http://www.sbml.org/sbml/level3/version1/core",
        Some("2") => "http://www.sbml.org/sbml/level3/version2/core",
        _ => return Err(Error::Unsupported("expected SBML L3V1 or L3V2".into())),
    };
    if !root.has_tag_name((ns, "sbml")) || core_attr(root, "level").map(|a| a.value()) != Some("3")
    {
        return Err(Error::Invalid("expected Level 3 SBML root".into()));
    }
    let mut models = root.children().filter(|n| n.has_tag_name((ns, "model")));
    let model = models
        .next()
        .ok_or_else(|| Error::Invalid("missing model".into()))?;
    if models.next().is_some() {
        return Err(Error::Invalid("multiple models".into()));
    }
    let mut lists = model
        .children()
        .filter(|n| n.has_tag_name((ns, "listOfParameters")));
    let parameters = lists.next();
    if lists.next().is_some() {
        return Err(Error::Invalid("multiple parameter lists".into()));
    }
    let parent = parameters.unwrap_or(model);
    let prefix = qname(xml, parent)
        .strip_suffix(parent.tag_name().name())
        .unwrap();
    let mut plan = Plan::new(edits, prefix)?;
    plan.check_collisions(model)?;
    let mut writer = Writer {
        xml,
        cursor: 0,
        out: String::with_capacity(xml.len()),
    };
    let mut seen = HashSet::new();
    for list in model
        .children()
        .filter(|n| n.tag_name().namespace() == Some(ns))
    {
        let kind = match list.tag_name().name() {
            "listOfParameters" => "parameter",
            "listOfCompartments" => "compartment",
            "listOfSpecies" => "species",
            "listOfReactions" => "reaction",
            _ => continue,
        };
        for node in list.children().filter(|n| n.has_tag_name((ns, kind))) {
            let Some(id) = core_attr(node, "id").map(|a| a.value()) else {
                continue;
            };
            if !seen.insert(id) {
                return Err(Error::Invalid(format!("ambiguous id {id}")));
            }
            if let Some(changes) = plan.updates.remove(id) {
                writer.update(node, changes)?;
            }
        }
        if Some(list) == parameters && !plan.parameters.is_empty() {
            writer.append(list, &plan.parameters);
        }
    }
    if let Some(id) = plan.updates.keys().min() {
        return Err(Error::Request(format!("unknown target {id}")));
    }
    if parameters.is_none() && !plan.parameters.is_empty() {
        writer.append(
            model,
            &format!(
                "<{prefix}listOfParameters>{}</{prefix}listOfParameters>",
                plan.parameters
            ),
        );
    }
    writer.out.push_str(&xml[writer.cursor..]);
    Ok(writer.out)
}
