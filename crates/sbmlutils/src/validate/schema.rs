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
        if a.namespace().is_some() && a.namespace() != ns {
            continue;
        }
        let key = a.name();
        if a.namespace().is_none()
            && (matches!(key, "metaid" | "sboTerm")
                || named && matches!(key, "id" | "name")
                || allowed.contains(&key))
        {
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
        if attr(node, key).is_none() {
            out.unset(node, key, code, true);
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
    for child in node.children().filter(Node::is_element) {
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
        node.tag_name().name()
    };
    attributes(node, tag, container.as_ref(), v1, ns, out);
    let math = math_code(tag);
    let mut has_math = false;
    let mut populated = false;
    // At most ten model lists and two metadata children. Most elements have no children.
    let mut seen = Vec::new();
    for child in node.children().filter(Node::is_element) {
        let name = child.tag_name().name();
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
        if child.tag_name().namespace() != ns {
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
                notes(child, out);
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
        // libSBML recognizes a repeated list once it already contains items.
        let nonempty = name == "message" || visit(child, nested, v1, ns, returns, out);
        if nonempty && !repeated {
            seen.push(name);
        }
    }
    if v1 {
        if !has_math && let Some(code) = math {
            out.error(
                node,
                if tag == "kineticLaw" { 21103 } else { code },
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

pub(super) fn check(root: Node, model: Node, report: &mut Report) {
    visit(
        root,
        None,
        attr(root, "version") == Some("1"),
        root.tag_name().namespace(),
        &math::Returns::default(),
        report,
    );
    check_definition(root, model, report);
}

/// A model or comp:modelDefinition owns a Core model body in the document namespace.
pub(super) fn check_definition(root: Node, definition: Node, report: &mut Report) {
    let v1 = attr(root, "version") == Some("1");
    let returns = if v1 {
        math::Returns::index(definition)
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
}
