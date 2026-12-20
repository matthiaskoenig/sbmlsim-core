//! XML vocabulary and structural checks for SBML Level 3 Core Versions 1 and 2.
//! Follow only allowed grammar edges. Annotation and package trees are opaque.
mod math;

use super::{Report, symbols::attr};
use roxmltree::Node;
use sbmlsim_sbml::math::MATHML_NS;
use std::collections::HashSet;

struct List {
    owner: &'static str,
    items: &'static [&'static str],
    attributes: u32,
    wrong_item: u32,
    duplicate: u32,
    empty_v1: u32,
}

impl List {
    fn model(items: &'static [&'static str], attributes: u32, wrong_item: u32) -> Self {
        Self {
            owner: "model",
            items,
            attributes,
            wrong_item,
            duplicate: 20205,
            empty_v1: 20203,
        }
    }
}

fn list(tag: &str) -> Option<List> {
    Some(match tag {
        "listOfFunctionDefinitions" => List::model(&["functionDefinition"], 20223, 20206),
        "listOfUnitDefinitions" => List::model(&["unitDefinition"], 20224, 20207),
        "listOfCompartments" => List::model(&["compartment"], 20225, 20208),
        "listOfSpecies" => List::model(&["species"], 20226, 20209),
        "listOfParameters" => List::model(&["parameter"], 20227, 20210),
        "listOfInitialAssignments" => List::model(&["initialAssignment"], 20228, 20211),
        "listOfRules" => List::model(
            &["algebraicRule", "assignmentRule", "rateRule"],
            20229,
            20212,
        ),
        "listOfConstraints" => List::model(&["constraint"], 20230, 20213),
        "listOfReactions" => List::model(&["reaction"], 20231, 20214),
        "listOfEvents" => List::model(&["event"], 20232, 20215),
        "listOfUnits" => List {
            owner: "unitDefinition",
            items: &["unit"],
            attributes: 20420,
            wrong_item: 20415,
            duplicate: 20414,
            empty_v1: 20413,
        },
        "listOfReactants" | "listOfProducts" => List {
            owner: "reaction",
            items: &["speciesReference"],
            attributes: 21150,
            wrong_item: 21104,
            duplicate: 21106,
            empty_v1: 21103,
        },
        "listOfModifiers" => List {
            owner: "reaction",
            items: &["modifierSpeciesReference"],
            attributes: 21151,
            wrong_item: 21105,
            duplicate: 21106,
            empty_v1: 21103,
        },
        "listOfLocalParameters" => List {
            owner: "kineticLaw",
            items: &["localParameter"],
            attributes: 21129,
            wrong_item: 21128,
            duplicate: 21127,
            empty_v1: 21123,
        },
        "listOfEventAssignments" => List {
            owner: "event",
            items: &["eventAssignment"],
            attributes: 21224,
            wrong_item: 21223,
            duplicate: 21222,
            empty_v1: 21203,
        },
        _ => return None,
    })
}

fn fields(tag: &str, v1: bool) -> (u32, &'static [&'static str]) {
    match tag {
        "sbml" => (20108, &["level", "version"]),
        "model" => (
            20222,
            &[
                "substanceUnits",
                "timeUnits",
                "volumeUnits",
                "areaUnits",
                "lengthUnits",
                "extentUnits",
                "conversionFactor",
            ],
        ),
        "functionDefinition" => (20307, &[]),
        "unitDefinition" => (20419, &[]),
        "unit" => (20421, &["kind", "scale", "exponent", "multiplier"]),
        "compartment" => (20517, &["constant", "spatialDimensions", "size", "units"]),
        // libSBML tolerates the legacy unqualified charge attribute here.
        "species" => (
            20623,
            &[
                "compartment",
                "initialAmount",
                "initialConcentration",
                "substanceUnits",
                "hasOnlySubstanceUnits",
                "boundaryCondition",
                "constant",
                "conversionFactor",
                "charge",
            ],
        ),
        "parameter" => (20706, &["value", "units", "constant"]),
        "initialAssignment" => (20805, &["symbol"]),
        "assignmentRule" => (20908, &["variable"]),
        "rateRule" => (20909, &["variable"]),
        "algebraicRule" => (20910, &[]),
        "constraint" => (21009, &[]),
        "reaction" if v1 => (21110, &["reversible", "compartment", "fast"]),
        "reaction" => (21110, &["reversible", "compartment"]),
        "speciesReference" => (21116, &["species", "stoichiometry", "constant"]),
        "modifierSpeciesReference" => (21117, &["species"]),
        "kineticLaw" => (21132, &[]),
        "localParameter" => (21172, &["units", "value"]),
        "event" => (21225, &["useValuesFromTriggerTime"]),
        "trigger" => (21226, &["persistent", "initialValue"]),
        "delay" => (21227, &[]),
        "priority" => (21232, &[]),
        "eventAssignment" => (21214, &["variable"]),
        _ => unreachable!("only declared Core elements are visited"),
    }
}

fn attributes(
    node: Node,
    tag: &str,
    container: Option<&List>,
    v1: bool,
    ns: Option<&str>,
    out: &mut Report,
) {
    let (code, allowed) = match container {
        Some(l) => (l.attributes, &[] as &[&str]),
        None => fields(tag, v1),
    };
    let named = !v1
        || matches!(
            tag,
            "sbml"
                | "model"
                | "functionDefinition"
                | "unitDefinition"
                | "compartment"
                | "species"
                | "parameter"
                | "reaction"
                | "speciesReference"
                | "modifierSpeciesReference"
                | "localParameter"
                | "event"
        );
    for a in node.attributes() {
        let key = a.name();
        if let Some(uri) = a.namespace()
            && Some(uri) != ns
        {
            // Package declarations belong on the root. Do not treat arbitrary
            // W3C namespaces or locally introduced prefixes as package data.
            if tag == "sbml" {
                if key == "required"
                    || (key == "schemaLocation"
                        && uri == "http://www.w3.org/2001/XMLSchema-instance")
                {
                    continue;
                }
            } else {
                let root = node.document().root_element();
                if uri.starts_with("http://www.sbml.org/sbml/level3/")
                    && !uri.ends_with("/core")
                    && root.namespaces().any(|decl| decl.uri() == uri)
                {
                    if node.tag_name().namespace() == ns
                        && super::packages::misplaced_attribute(uri, tag)
                    {
                        out.error(
                            node,
                            10103,
                            format!("Unexpected package attribute '{key}' on <{tag}>."),
                        );
                    }
                    continue;
                }
            }
        }
        if a.namespace().is_none()
            && (matches!(key, "metaid" | "sboTerm")
                || named && matches!(key, "id" | "name")
                || allowed.contains(&key))
        {
            if a.value().is_empty() && (key == "id" || (tag == "reaction" && key == "compartment"))
            {
                out.error(node, 10103, format!("Empty identifier '{key}'."));
            }
            continue;
        }
        out.error(
            node,
            if node.has_tag_name("modelDefinition") {
                99994
            } else {
                code
            },
            format!("Unexpected attribute '{key}' on <{tag}>."),
        );
    }
    // Other required attributes and Boolean values are checked by symbols.
    let required: &[&str] = match tag {
        "unitDefinition" | "functionDefinition" => &["id"],
        "unit" => allowed,
        _ => &[],
    };
    for key in required {
        match attr(node, key) {
            None => out.unset(node, key, code, true),
            Some("") if matches!(*key, "id" | "kind") => out.unset(node, key, code, false),
            _ => {}
        }
    }
}

fn math_code(tag: &str) -> Option<u32> {
    Some(match tag {
        "functionDefinition" => 20306,
        "initialAssignment" => 20804,
        "assignmentRule" | "rateRule" | "algebraicRule" => 20907,
        "constraint" => 21007,
        "kineticLaw" => 21130,
        "trigger" => 21209,
        "delay" => 21210,
        "eventAssignment" => 21213,
        "priority" => 21231,
        _ => return None,
    })
}

fn singleton(parent: &str, child: &str) -> Option<u32> {
    Some(match (parent, child) {
        ("reaction", "kineticLaw") => 21106,
        ("event", "trigger") => 21201,
        ("event", "priority") => 21230,
        ("event", "delay") => 21221,
        ("constraint", "message") => 21008,
        _ => return None,
    })
}

// libSBML checks the namespace of recognized XHTML flow elements directly
// inside notes. Foreign embedded markup and its descendants remain opaque.
fn notes(node: Node, out: &mut Report) {
    const XHTML: &str = "http://www.w3.org/1999/xhtml";
    const FLOW: &[&str] = &[
        "a",
        "abbr",
        "acronym",
        "address",
        "applet",
        "b",
        "basefont",
        "bdo",
        "big",
        "blockquote",
        "body",
        "br",
        "button",
        "center",
        "cite",
        "code",
        "del",
        "dfn",
        "dir",
        "div",
        "dl",
        "em",
        "fieldset",
        "font",
        "form",
        "h1",
        "h2",
        "h3",
        "h4",
        "h5",
        "h6",
        "hr",
        "html",
        "i",
        "iframe",
        "img",
        "input",
        "ins",
        "isindex",
        "kbd",
        "label",
        "map",
        "menu",
        "noframes",
        "noscript",
        "object",
        "ol",
        "p",
        "pre",
        "q",
        "s",
        "samp",
        "script",
        "select",
        "small",
        "span",
        "strike",
        "strong",
        "sub",
        "sup",
        "table",
        "textarea",
        "tt",
        "u",
        "ul",
        "var",
    ];
    for n in node.children().filter(Node::is_element) {
        if n.tag_name().namespace() != Some(XHTML) && FLOW.contains(&n.tag_name().name()) {
            out.error(n, 10801, "Expected the XHTML namespace on notes content.");
        }
    }
}

fn annotation(node: Node, out: &mut Report) {
    let mut namespaces = HashSet::new();
    if node
        .children()
        .any(|c| c.is_text() && c.text().is_some_and(|v| !v.trim().is_empty()))
    {
        // Bare text survives the internal consistency round trip. Text in a
        // vocabulary element belongs to its owner and is deliberately opaque.
        let message = "Wrap annotation text in a namespaced element.";
        out.warning(node, 99406, message);
        if out.options.internal_consistency {
            out.warning(node, 99406, format!("Internal consistency: {message}"));
        }
    }
    for child in node.children().filter(Node::is_element) {
        if out.options.specification
            && (child.tag_name().namespace().is_none_or(str::is_empty)
                || child.tag_name().namespace() == node.tag_name().namespace())
        {
            out.error(
                child,
                10401,
                "Use a separate XML namespace for each annotation vocabulary.",
            );
        }
        if !namespaces.insert(child.tag_name().namespace()) {
            out.error(child, 10402, "Repeated top-level namespace in annotation.");
        }
    }
}

// Depth is bounded by the Core grammar, independently of XML nesting. Invalid
// children are reported at the first incorrect edge and never recursed into.
fn visit(
    node: Node,
    container: Option<List>,
    v1: bool,
    ns: Option<&str>,
    returns: &math::Returns,
    out: &mut Report,
) -> bool {
    let tag = if node.has_tag_name("modelDefinition") {
        "model"
    } else {
        super::packages::core_kind(node)
    };
    attributes(node, tag, container.as_ref(), v1, ns, out);
    let math = math_code(tag);
    let mut has_math = false;
    let mut populated = false;
    if out.options.specification
        && node
            .children()
            .any(|c| c.is_text() && c.text().is_some_and(|s| !s.trim().is_empty()))
    {
        out.error(
            node,
            10103,
            "Core elements may not contain bare character data.",
        );
    }
    // At most ten model lists and two metadata children. Most elements have no children.
    let mut seen = Vec::new();
    for child in node.children().filter(Node::is_element) {
        let name = super::packages::core_kind(child);
        if name == "math"
            && let Some(code) = math
        {
            if child.tag_name().namespace() != Some(MATHML_NS) {
                out.error(child, 10201, "Expected the MathML namespace on <math>.");
                if out.options.internal_consistency && child.first_element_child().is_some() {
                    out.error(
                        child,
                        1006,
                        "Cannot reconstruct MathML from a foreign namespace.",
                    );
                }
            } else {
                math::check(child, tag, v1, returns, out);
            }
            if has_math {
                out.error(child, code, format!("Multiple <math> elements on <{tag}>."));
            }
            has_math = true;
            continue;
        }
        if child.tag_name().namespace() != ns && !super::packages::intra_reaction(child) {
            // A foreign element cannot stand in for an expected Core child.
            // Leave unrelated extensions to the package validators.
            let expected = container.as_ref().is_some_and(|l| l.items.contains(&name))
                || (tag == "sbml" && name == "model")
                || list(name).is_some_and(|l| l.owner == tag)
                || singleton(tag, name).is_some();
            if expected
                || (out.options.specification
                    && child
                        .tag_name()
                        .namespace()
                        .is_none_or(|uri| uri.ends_with("/core") || uri.contains("/sbml/level2/")))
            {
                out.error(child, 10103, format!("Unexpected namespace for {name}."));
            }
            continue;
        }
        if name == "notes" || name == "annotation" {
            if seen.contains(&name) {
                out.error(
                    child,
                    if name == "notes" { 10805 } else { 10404 },
                    format!("Multiple <{name}> elements."),
                );
            } else {
                seen.push(name);
            }
            if name == "annotation" {
                annotation(child, out);
            } else {
                if seen.contains(&"annotation") {
                    out.error(child, 10103, "Notes must precede annotation.");
                }
                if out.options.specification {
                    xhtml(child, out);
                } else {
                    notes(child, out);
                }
            }
            continue;
        }
        if let Some(l) = &container {
            if l.items.contains(&name) {
                populated = true;
                visit(child, None, v1, ns, returns, out);
            } else {
                out.error(
                    child,
                    l.wrong_item,
                    format!("Unexpected <{name}> in <{tag}>."),
                );
            }
            continue;
        }
        if tag == "sbml" && name == "model" {
            continue;
        }
        let nested = list(name).filter(|l| l.owner == tag);
        let duplicate = nested
            .as_ref()
            .map(|l| l.duplicate)
            .or_else(|| singleton(tag, name));
        let Some(code) = duplicate else {
            out.error(child, 10102, format!("Unexpected <{name}> in <{tag}>."));
            continue;
        };
        let repeated = seen.contains(&name);
        if repeated {
            out.error(
                child,
                code,
                format!("Multiple <{name}> elements on <{tag}>."),
            );
        }
        if name == "message" && out.options.specification {
            xhtml(child, out);
        }
        let nonempty = name == "message" || visit(child, nested, v1, ns, returns, out);
        // libSBML recognizes a repeated list only when the earlier one
        // contains items. The specification counts the containers themselves.
        if (nonempty || out.options.specification) && !repeated {
            seen.push(name);
        }
    }
    if v1 {
        if !has_math && let Some(code) = math {
            out.error(
                node,
                if tag == "kineticLaw" && !out.options.specification {
                    21103
                } else {
                    code
                },
                format!("Level 3 Version 1 requires <math> in <{tag}>."),
            );
        }
        if !populated && let Some(l) = &container {
            out.error(
                node,
                l.empty_v1,
                format!("Empty <{tag}> in Level 3 Version 1."),
            );
        }
    }
    container.is_none() || populated
}

pub(super) fn check_root(root: Node, report: &mut Report) {
    visit(
        root,
        None,
        attr(root, "version") == Some("1"),
        root.tag_name().namespace(),
        &math::Returns::default(),
        report,
    );
}

pub(super) fn check(root: Node, model: Node, report: &mut Report) {
    check_root(root, report);
    check_definition(root, model, report);
}

/// A model or comp:modelDefinition owns a Core model body in the document namespace.
pub(super) fn check_definition(root: Node, definition: Node, report: &mut Report) {
    let v1 = attr(root, "version") == Some("1");
    let returns = if v1 {
        math::Returns::index(definition, report.options.specification)
    } else {
        math::Returns::default()
    };
    visit(
        definition,
        None,
        v1,
        root.tag_name().namespace(),
        &returns,
        report,
    );
    if report.options.specification {
        for formula in super::packages::formulas(definition, false) {
            if formula.tag_name().namespace() != Some(MATHML_NS) {
                report.error(formula, 10201, "Expected the MathML namespace on <math>.");
                continue;
            }
            if let Some(owner) = formula.parent_element() {
                math::check(formula, owner.tag_name().name(), v1, &returns, report);
                for literal in
                    super::dependencies::content(formula).filter(|n| n.has_tag_name("cn"))
                {
                    super::numeric::literal(literal, report);
                }
            }
        }
    }
}

/// XML parsing already enforces well-formedness, but a Unicode string can
/// still carry a declaration contradicting the SBML encoding requirement.
pub(super) fn header(root: Node, xml: &str, out: &mut Report) {
    if let Some(decl) = xml
        .trim_start_matches('\u{feff}')
        .strip_prefix("<?xml")
        .and_then(|tail| tail.split_once("?>"))
        .map(|(decl, _)| decl)
        && let Some((_, encoding)) = decl.split_once("encoding")
        && let Some(value) = encoding.trim_start().strip_prefix('=')
        && let Some(encoding) = value.split(['\'', '"']).nth(1)
        && !encoding.eq_ignore_ascii_case("utf-8")
    {
        out.error(root, 10101, "SBML documents must be encoded in UTF-8.");
    }
    if !out.options.specification {
        return;
    }
    if xml.contains("xmlns:") {
        for node in root.descendants().filter(Node::is_element) {
            if node
                .namespaces()
                .any(|ns| ns.name().is_some() && ns.uri().is_empty())
            {
                out.error(
                    node,
                    1013,
                    "A namespace prefix cannot bind to an empty URI.",
                );
                break;
            }
        }
    }
    for declaration in root.namespaces() {
        let uri = declaration.uri();
        if uri == root.tag_name().namespace().unwrap_or_default() {
            continue;
        }
        let required = root.attribute((uri, "required"));
        if required.is_none() && !uri.starts_with("http://www.sbml.org/sbml/level3/") {
            continue;
        }
        if super::PACKAGE_NAMESPACES.contains(&uri) {
            continue;
        }
        if !uri.ends_with("/core") {
            if required.is_none() {
                out.error(
                    root,
                    20104,
                    format!("Package '{uri}' lacks the required attribute."),
                );
            }
            if matches!(required, Some("true" | "1")) {
                out.error(
                    root,
                    99107,
                    format!("Required package '{uri}' is unsupported."),
                );
            } else {
                out.warning(
                    root,
                    99108,
                    format!("Optional package '{uri}' is unsupported."),
                );
            }
        }
    }
}

fn xhtml(node: Node, out: &mut Report) {
    let code = if node.has_tag_name("message") {
        21003
    } else {
        10801
    };
    let mut html = false;
    let mut body = false;
    let mut count = 0;
    for child in node.children().filter(Node::is_element) {
        count += 1;
        html |= child.has_tag_name("html");
        body |= child.has_tag_name("body");
        if child.has_tag_name("html") {
            let mut elems = child.children().filter(Node::is_element);
            if !elems.next().is_some_and(|h| {
                h.has_tag_name("head") && h.children().any(|e| e.has_tag_name("title"))
            }) || !elems.next().is_some_and(|b| b.has_tag_name("body"))
                || elems.next().is_some()
            {
                out.error(
                    child,
                    code,
                    "An XHTML document requires a head with title followed by a body.",
                );
            }
        }
    }
    if (html || body) && count != 1 {
        out.error(
            node,
            code,
            "An XHTML document or body must be the only top-level element.",
        );
    }
    if node
        .children()
        .any(|c| c.is_text() && c.text().is_some_and(|s| !s.trim().is_empty()))
    {
        out.error(node, code, "Wrap text in an XHTML element.");
    }
    if let Some(n) = node.descendants().skip(1).find(|n| {
        n.is_element() && n.tag_name().namespace() != Some("http://www.w3.org/1999/xhtml")
    }) {
        out.error(
            n,
            code,
            "Every element in this content must use the XHTML namespace.",
        );
    }
}
