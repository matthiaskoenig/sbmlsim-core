//! Promote kinetic-law parameters in Level 3 Core without serializing unrelated XML.
//! Package references and ambiguous scope changes are left to the host converter.
use crate::{Error, MAX_INPUT, Result, parse_xml, valid_sid};
use roxmltree::{Attribute, Node};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

const MATH: &str = "http://www.w3.org/1998/Math/MathML";

fn unsupported(message: &str) -> Error {
    Error::Unsupported(message.into())
}

fn attribute<'a>(node: Node<'a, 'a>, key: &str) -> Option<Attribute<'a, 'a>> {
    node.attributes()
        .find(|a| a.namespace().is_none() && a.name() == key)
}

fn id<'a>(node: Node<'a, 'a>) -> Result<&'a str> {
    attribute(node, "id")
        .map(|a| a.value())
        .filter(|s| valid_sid(s))
        .ok_or_else(|| {
            unsupported("promotion requires a reaction and local parameter with valid ids")
        })
}

fn unique<'a>(parent: Node<'a, 'a>, ns: &str, tag: &str) -> Result<Option<Node<'a, 'a>>> {
    let mut nodes = parent.children().filter(|n| n.has_tag_name((ns, tag)));
    let first = nodes.next();
    if nodes.next().is_some() {
        return Err(unsupported("duplicate list or kinetic law"));
    }
    Ok(first)
}

fn qname<'a>(xml: &'a str, n: Node) -> &'a str {
    xml[n.range().start + 1..]
        .split([' ', '\t', '\r', '\n', '/', '>'])
        .next()
        .unwrap()
}

/// Gather identifiers before making any changes. A generated id must not capture
/// an existing reference, even if the input contains an unresolved symbol.
fn reserved<'a>(root: Node<'a, 'a>, ns: &str) -> Result<HashSet<&'a str>> {
    let mut names = HashSet::new();
    let mut globals = HashSet::new();
    let mut skip = 0;
    for n in root.descendants().filter(Node::is_element) {
        if n.range().start < skip {
            continue;
        }
        let tag = n.tag_name();
        if matches!(tag.name(), "notes" | "annotation" | "annotation-xml")
            && matches!(tag.namespace(), Some(uri) if uri == ns || uri == MATH)
        {
            skip = n.range().end;
            continue;
        }
        if tag.namespace() == Some(MATH) {
            if tag.name() == "ci"
                && let Some(text) = n.text()
            {
                names.insert(text.trim());
            }
            continue;
        }
        if tag.namespace() != Some(ns) || n.attributes().any(|a| a.namespace().is_some()) {
            return Err(unsupported("parameter promotion only supports SBML Core"));
        }
        if let Some(key) = attribute(n, "id") {
            if !matches!(tag.name(), "localParameter" | "unitDefinition")
                && !globals.insert(key.value())
            {
                return Err(unsupported("duplicate global identifier"));
            }
            names.insert(key.value());
        }
        // A misplaced local must not be silently ignored: the edit pass only
        // visits the canonical Core path, never annotations or nested scopes.
        if tag.name() == "localParameter" {
            let path = [
                "listOfLocalParameters",
                "kineticLaw",
                "reaction",
                "listOfReactions",
                "model",
                "sbml",
            ];
            let mut ancestors = n.ancestors().skip(1);
            if !path
                .iter()
                .all(|&name| ancestors.next().is_some_and(|p| p.has_tag_name((ns, name))))
            {
                return Err(unsupported("unexpected local parameter scope"));
            }
        }
    }
    Ok(names)
}

struct Changes<'a> {
    xml: &'a str,
    patches: Vec<(Range<usize>, String)>,
    parameters: String,
    remaining: usize,
}

impl Changes<'_> {
    // Limit expansion before copying a long reaction id into many parameters or symbols.
    fn reserve(&mut self, bytes: usize) -> Result<()> {
        self.remaining = self
            .remaining
            .checked_sub(bytes)
            .ok_or_else(|| Error::Limit("parameter promotion exceeds 64 MiB".into()))?;
        Ok(())
    }

    fn parameter(&mut self, n: Node, promoted: &str, destination: Node) -> Result<()> {
        // Moving a subtree across a namespace boundary could change the meaning
        // of a prefixed tag, annotation or QName embedded in its metadata.
        if n.lookup_namespace_uri(None) != destination.lookup_namespace_uri(None)
            || n.namespaces()
                .any(|ns| destination.lookup_namespace_uri(ns.name()) != Some(ns.uri()))
            || attribute(n, "constant").is_some()
            || n.children()
                .filter(Node::is_element)
                .any(|c| !matches!(c.tag_name().name(), "notes" | "annotation"))
        {
            return Err(unsupported(
                "local parameter has incompatible attributes, namespaces or children",
            ));
        }
        let span = n.range();
        let name = qname(self.xml, n);
        let prefix = name.strip_suffix("localParameter").unwrap();
        let original = &self.xml[span.clone()];
        let at = attribute(n, "id").unwrap().range_value();
        self.reserve(span.len() + promoted.len() + 16)?;
        let out = &mut self.parameters;
        out.push('<');
        out.push_str(prefix);
        out.push_str("parameter constant=\"true\"");
        out.push_str(&self.xml[span.start + 1 + name.len()..at.start]);
        out.push_str(promoted);
        if original.ends_with("/>") {
            out.push_str(&self.xml[at.end..span.end]);
        } else {
            let close = span.start + original.rfind("</").unwrap();
            out.push_str(&self.xml[at.end..close]);
            out.push_str("</");
            out.push_str(prefix);
            out.push_str("parameter>");
        }
        Ok(())
    }

    fn rewrite_math(&mut self, math: Node, names: &HashMap<&str, String>) -> Result<()> {
        let mut skip = 0;
        for ci in math.descendants().filter(Node::is_element) {
            if ci.range().start < skip {
                continue;
            }
            if ci.tag_name().namespace() != Some(MATH) {
                return Err(unsupported("non-MathML expression in kinetic law"));
            }
            match ci.tag_name().name() {
                "annotation" | "annotation-xml" => {
                    skip = ci.range().end;
                    continue;
                }
                "lambda" | "bvar" | "bind" => {
                    return Err(unsupported("bound symbols in kinetic law"));
                }
                "ci" => (),
                _ => continue,
            }
            if ci.children().count() != 1 {
                return Err(unsupported("mixed content in kinetic law identifier"));
            }
            let text = ci
                .text()
                .ok_or_else(|| unsupported("missing kinetic law identifier"))?;
            let Some(target) = names.get(text.trim()) else {
                continue;
            };
            let function = ci.parent().is_some_and(|p| p.has_tag_name((MATH, "apply")))
                && ci.prev_sibling_element().is_none();
            if function {
                return Err(unsupported("ambiguous local identifier in kinetic law"));
            }
            let range = ci.first_child().unwrap().range();
            let raw = &self.xml[range.clone()];
            if raw.trim() != text.trim() {
                return Err(unsupported("encoded local identifier in kinetic law"));
            }
            let start = range.end - raw.trim_start().len();
            self.reserve(target.len())?;
            self.patches
                .push((start..start + text.trim().len(), target.clone()));
        }
        Ok(())
    }

    fn insert_parameters(&mut self, model: Node, parameters: Option<Node>) -> Result<()> {
        if self.parameters.is_empty() {
            return Ok(());
        }
        let content = std::mem::take(&mut self.parameters);
        let (span, insert) = if let Some(list) = parameters {
            let range = list.range();
            let raw = &self.xml[range.clone()];
            if raw.ends_with("/>") {
                (
                    range.end - 2..range.end,
                    format!(">{content}</{}>", qname(self.xml, list)),
                )
            } else {
                let pos = range.start + raw.rfind("</").unwrap();
                (pos..pos, content)
            }
        } else {
            // Keep the canonical Core list order even when there are no globals.
            let before = model
                .children()
                .find(|n| {
                    n.is_element()
                        && matches!(
                            n.tag_name().name(),
                            "listOfInitialAssignments"
                                | "listOfRules"
                                | "listOfConstraints"
                                | "listOfReactions"
                                | "listOfEvents"
                        )
                })
                .ok_or_else(|| unsupported("missing list of reactions"))?;
            let pos = before.range().start;
            let prefix = qname(self.xml, model).strip_suffix("model").unwrap();
            (
                pos..pos,
                format!("<{prefix}listOfParameters>{content}</{prefix}listOfParameters>"),
            )
        };
        self.patches.push((span, insert));
        Ok(())
    }

    fn finish(mut self) -> Result<String> {
        self.patches.sort_unstable_by_key(|(span, _)| span.start);
        let mut output = String::with_capacity(self.xml.len());
        let mut cursor = 0;
        for (span, content) in self.patches {
            if span.start < cursor {
                return Err(unsupported("overlapping promotion scopes"));
            }
            output.push_str(&self.xml[cursor..span.start]);
            output.push_str(&content);
            cursor = span.end;
        }
        output.push_str(&self.xml[cursor..]);
        if output.len() > MAX_INPUT {
            return Err(Error::Limit("promoted XML exceeds 64 MiB".into()));
        }
        Ok(output)
    }
}

/// Move each reaction's local parameters into the model, with the same order
/// and identifiers as libSBML's promoteLocalParameters converter on safe inputs.
/// Append `suffix` to an existing model identifier, including models without locals.
pub fn promote_local_variables(xml: &str, suffix: &str) -> Result<String> {
    let doc = parse_xml(xml)?;
    let root = doc.root_element();
    let v1 = attribute(root, "version").is_some_and(|a| a.value() == "1");
    let ns = if v1 {
        "http://www.sbml.org/sbml/level3/version1/core"
    } else {
        "http://www.sbml.org/sbml/level3/version2/core"
    };
    if !root.has_tag_name((ns, "sbml"))
        || attribute(root, "level").is_none_or(|a| a.value() != "3")
        || attribute(root, "version").is_none_or(|a| !matches!(a.value(), "1" | "2"))
    {
        return Err(unsupported("promotion requires Level 3 Version 1 or 2"));
    }
    let used = reserved(root, ns)?;
    let Some(model) = unique(root, ns, "model")? else {
        return Ok(xml.into());
    };
    let mut changes = Changes {
        xml,
        patches: Vec::new(),
        parameters: String::new(),
        remaining: MAX_INPUT,
    };
    let mut generated = HashSet::new();
    if let Some(key) = attribute(model, "id")
        && !suffix.is_empty()
    {
        changes.reserve(key.value().len() + suffix.len())?;
        let name = format!("{}{suffix}", key.value());
        if !valid_sid(&name) || used.contains(name.as_str()) {
            return Err(unsupported("invalid or conflicting promoted model id"));
        }
        generated.insert(name.clone());
        changes.patches.push((key.range_value(), name));
    }
    let globals = unique(model, ns, "listOfParameters")?;
    let Some(reactions) = unique(model, ns, "listOfReactions")? else {
        return changes.finish();
    };
    for reaction in reactions
        .children()
        .filter(|n| n.has_tag_name((ns, "reaction")))
    {
        let Some(law) = unique(reaction, ns, "kineticLaw")? else {
            continue;
        };
        let Some(list) = unique(law, ns, "listOfLocalParameters")? else {
            continue;
        };
        let mut names = HashMap::new();
        let reaction_id = id(reaction)?;
        // libSBML removes the last local first, then appends it to the globals.
        for local in list
            .children()
            .rev()
            .filter(|n| n.has_tag_name((ns, "localParameter")))
        {
            let key = id(local)?;
            let promoted = format!("{reaction_id}_{key}");
            if used.contains(promoted.as_str())
                || !generated.insert(promoted.clone())
                || names.contains_key(key)
            {
                return Err(unsupported(
                    "promoted parameter would collide with another identifier",
                ));
            }
            changes.parameter(local, &promoted, globals.unwrap_or(model))?;
            names.insert(key, promoted);
            if !v1 {
                changes.patches.push((local.range(), String::new()));
            }
        }
        if names.is_empty() {
            continue;
        }
        if v1 {
            if list.attributes().len() != 0
                || list.children().any(|c| {
                    !c.has_tag_name((ns, "localParameter"))
                        && !(c.is_text() && c.text().is_some_and(|t| t.trim().is_empty()))
                })
            {
                return Err(unsupported(
                    "cannot remove metadata from a Level 3 Version 1 local parameter list",
                ));
            }
            changes.patches.push((list.range(), String::new()));
        }
        if let Some(math) = unique(law, MATH, "math")? {
            changes.rewrite_math(math, &names)?;
        }
    }
    changes.insert_parameters(model, globals)?;
    changes.finish()
}
