//! Static validation of Qual Version 1 transitions, levels and function terms.
use super::{
    Element, QUAL as NS, Report, attr, children, elements, global_ids, items, package_attributes,
    package_children, unique_list, valid_sid,
};
use roxmltree::Node;
use sbmlsim_sbml::math::MATHML_NS;
use std::collections::{HashMap, HashSet};

fn field<'a>(n: Element<'a>, key: &str) -> Option<&'a str> {
    super::package_field(n, NS, key)
}

fn level(
    n: Node,
    key: &str,
    bad: u32,
    negative: u32,
    required: Option<u32>,
    out: &mut Report,
) -> Option<i32> {
    let Some(value) = field(n, key) else {
        if let Some(code) = required {
            out.unset(n, key, code, true);
        }
        return None;
    };
    let Ok(value) = value.trim().parse::<i32>() else {
        out.error(n, bad, format!("{key} must be an integer."));
        if let Some(code) = required {
            out.unset(n, key, code, false);
        }
        return None;
    };
    if value < 0 {
        out.persistent_id_error(n, negative, format!("{key} cannot be negative."));
    }
    Some(value)
}

fn enumeration(
    n: Node,
    key: &str,
    values: &[&str],
    code: u32,
    required: Option<u32>,
    out: &mut Report,
) {
    match field(n, key) {
        Some(value) if values.contains(&value) => {}
        Some(value) => {
            out.error(n, code, format!("Invalid {key} value '{value}'."));
            if let Some(rule) = required {
                out.unset(n, key, rule, false);
            }
        }
        None => {
            if let Some(rule) = required {
                out.unset(n, key, rule, true);
            }
        }
    }
}

fn structure(n: Node, out: &mut Report) {
    let name = n.tag_name().name();
    let (base, allowed, child): (u32, &[&str], &[&str]) = match name {
        "qualitativeSpecies" => (
            3020300,
            &[
                "id",
                "name",
                "compartment",
                "constant",
                "initialLevel",
                "maxLevel",
            ],
            &[],
        ),
        "transition" => (
            3020400,
            &["id", "name"],
            &["listOfInputs", "listOfOutputs", "listOfFunctionTerms"],
        ),
        "input" => (
            3020500,
            &[
                "id",
                "name",
                "qualitativeSpecies",
                "transitionEffect",
                "sign",
                "thresholdLevel",
            ],
            &[],
        ),
        "output" => (
            3020600,
            &[
                "id",
                "name",
                "qualitativeSpecies",
                "transitionEffect",
                "outputLevel",
            ],
            &[],
        ),
        "defaultTerm" => (3020700, &["resultLevel"], &[]),
        "functionTerm" => (3020800, &["resultLevel"], &[]),
        _ => {
            let (item, attributes, wrong, empty) = match name {
                "listOfTransitions" => ("transition", 3020206, 3020203, 3020202),
                "listOfQualitativeSpecies" => ("qualitativeSpecies", 3020205, 3020204, 3020202),
                "listOfInputs" => ("input", 3020410, 3020407, 3020406),
                "listOfOutputs" => ("output", 3020411, 3020408, 3020406),
                "listOfFunctionTerms" => {
                    package_attributes(n, NS, &[], 3020412, 3020412, out);
                    package_children(
                        n,
                        NS,
                        &["defaultTerm", "functionTerm"],
                        3020409,
                        3020409,
                        out,
                    );
                    if children(n, NS, "defaultTerm").count() != 1 {
                        out.error(n, 3020409, "Exactly one defaultTerm is required.");
                    }
                    return;
                }
                _ => return,
            };
            package_attributes(n, NS, &[], attributes, attributes, out);
            package_children(n, NS, &[item], wrong, wrong, out);
            if children(n, NS, item).next().is_none() {
                out.error(n, empty, format!("{name} cannot be empty."));
            }
            return;
        }
    };
    package_attributes(n, NS, allowed, base + 1, base + 3, out);
    let unexpected = match name {
        "transition" => 3020405,
        "functionTerm" => 3020804,
        _ => base + 2,
    };
    package_children(n, NS, child, base + 2, unexpected, out);
    for &key in allowed {
        if matches!(key, "id" | "compartment" | "qualitativeSpecies") {
            match field(n, key) {
                Some(id) if !valid_sid(id) => {
                    out.persistent_id_error(n, 10310, format!("Invalid {key} identifier."))
                }
                None if key != "id" || name == "qualitativeSpecies" => {
                    out.unset(n, key, base + 3, true)
                }
                _ => {}
            }
        }
    }
}

fn math(term: Node, out: &mut Report) {
    let mut maths = term
        .children()
        .filter(|n| n.has_tag_name((MATHML_NS, "math")));
    let Some(math) = maths.next() else {
        out.error(term, 3020804, "A function term needs a MathML condition.");
        return;
    };
    if maths.next().is_some() {
        out.error(term, 3020804, "Multiple function term formulas.");
    }
    if !out.options.mathml_consistency {
        return;
    }
    let Some(expr) = math.first_element_child() else {
        return;
    };
    let op = if expr.has_tag_name("apply") {
        expr.first_element_child()
    } else {
        Some(expr)
    };
    if op.is_some_and(|o| {
        matches!(
            o.tag_name().name(),
            "cn" | "ci"
                | "plus"
                | "times"
                | "minus"
                | "divide"
                | "power"
                | "root"
                | "abs"
                | "log"
                | "exp"
                | "ln"
                | "floor"
                | "ceiling"
        )
    }) {
        out.warning(
            term,
            3010201,
            "A function term should have a Boolean condition.",
        );
    }
    if math.descendants().any(|n| {
        n.has_tag_name((MATHML_NS, "csymbol"))
            && matches!(
                attr(n, "definitionURL"),
                Some(
                    "http://www.sbml.org/sbml/symbols/time"
                        | "http://www.sbml.org/sbml/symbols/delay"
                )
            )
    }) {
        out.warning(
            term,
            3010202,
            "A qualitative condition should not depend on time or delay.",
        );
    }
}

#[derive(Clone, Copy)]
struct Species {
    fixed: bool,
    max: Option<i32>,
}

fn transition<'a>(
    n: Element<'a>,
    species: &HashMap<&str, Species>,
    outputs: &mut HashMap<&'a str, bool>,
    out: &mut Report,
) {
    for tag in ["listOfInputs", "listOfOutputs", "listOfFunctionTerms"] {
        unique_list(n, NS, tag, 3020405, out);
    }
    if children(n, NS, "listOfFunctionTerms").next().is_none() {
        out.error(n, 3020405, "A transition needs a list of function terms.");
    }
    for input in items(n, NS, "listOfInputs", "input") {
        enumeration(
            input,
            "sign",
            &["positive", "negative", "dual", "unknown"],
            3020505,
            None,
            out,
        );
        enumeration(
            input,
            "transitionEffect",
            &["none", "consumption"],
            3020506,
            Some(3020503),
            out,
        );
        level(input, "thresholdLevel", 3020507, 3020510, None, out);
        if let Some(id) = field(input, "qualitativeSpecies") {
            match species.get(id) {
                None => out.error(input, 3020508, format!("Unknown qualitative input '{id}'.")),
                Some(s) if s.fixed && field(input, "transitionEffect") == Some("consumption") => {
                    out.error(input, 3020509, "A constant species cannot be consumed.")
                }
                _ => {}
            }
        }
    }
    let mut max = None::<i32>;
    for output in items(n, NS, "listOfOutputs", "output") {
        enumeration(
            output,
            "transitionEffect",
            &["production", "assignmentLevel"],
            3020605,
            Some(3020603),
            out,
        );
        let production = field(output, "transitionEffect") == Some("production");
        level(output, "outputLevel", 3020606, 3020610, None, out);
        if production && field(output, "outputLevel").is_none() {
            out.error(output, 3020609, "Production requires outputLevel.");
        }
        let Some(id) = field(output, "qualitativeSpecies") else {
            continue;
        };
        let Some(s) = species.get(id) else {
            out.error(
                output,
                3020607,
                format!("Unknown qualitative output '{id}'."),
            );
            continue;
        };
        if s.fixed {
            out.error(
                output,
                3020608,
                "A constant species cannot be a transition output.",
            );
        }
        let assignment = field(output, "transitionEffect") == Some("assignmentLevel");
        if let Some(previous) = outputs.get(id)
            && (*previous || assignment)
        {
            out.warning(
                output,
                3020311,
                "A species assigned a level should have only one output.",
            );
        }
        *outputs.entry(id).or_default() |= assignment;
        if assignment && let Some(bound) = s.max.filter(|v| *v >= 0) {
            max = Some(max.map_or(bound, |m| m.min(bound)));
        }
    }
    for (tag, syntax, negative) in [
        ("defaultTerm", 3020704, 3020705),
        ("functionTerm", 3020805, 3020806),
    ] {
        for term in items(n, NS, "listOfFunctionTerms", tag) {
            if tag == "functionTerm" {
                math(term, out);
            }
            if let Some(result) = level(
                term,
                "resultLevel",
                syntax,
                negative,
                Some(if tag == "defaultTerm" {
                    3020703
                } else {
                    3020803
                }),
                out,
            ) {
                if result < 0 {
                    out.error(
                        term,
                        3020414,
                        "A transition cannot assign a negative level.",
                    );
                }
                if max.is_some_and(|m| result > m) {
                    out.error(
                        term,
                        3020413,
                        "The result exceeds an output species' maximum level.",
                    );
                }
            }
        }
    }
}

pub(super) fn check(model: Element, out: &mut Report) {
    for tag in ["listOfQualitativeSpecies", "listOfTransitions"] {
        unique_list(model, NS, tag, 3020201, out);
    }
    let mut ids = global_ids(model, NS);
    let compartments: HashSet<_> = ids
        .iter()
        .filter(|(_, n)| n.has_tag_name("compartment"))
        .map(|(&id, _)| id)
        .collect();
    let mut species = HashMap::new();
    for n in elements(model).filter(|n| n.tag_name().namespace() == Some(NS)) {
        structure(n, out);
        if let Some(id) = field(n, "id")
            && ids.insert(id, n).is_some()
            && out.options.identifier_consistency
        {
            out.error(n, 3010301, format!("Duplicate model identifier '{id}'."));
        }
        if n.has_tag_name("qualitativeSpecies") {
            enumeration(
                n,
                "constant",
                &["true", "false", "0", "1"],
                3020304,
                Some(3020303),
                out,
            );
            let initial = level(n, "initialLevel", 3020306, 3020312, None, out);
            let max = level(n, "maxLevel", 3020307, 3020313, None, out);
            if initial.zip(max).is_some_and(|(a, b)| b >= 0 && a > b) {
                out.error(n, 3020309, "The initial level exceeds the maximum.");
            }
            if let Some(id) = field(n, "compartment")
                && !compartments.contains(id)
            {
                out.error(n, 3020308, format!("Unknown compartment '{id}'."));
            }
            if let Some(id) = field(n, "id") {
                species.insert(
                    id,
                    Species {
                        fixed: matches!(field(n, "constant"), Some("true" | "1")),
                        max,
                    },
                );
            }
        }
    }
    let mut outputs = HashMap::new();
    for n in items(model, NS, "listOfTransitions", "transition") {
        transition(n, &species, &mut outputs, out);
    }
}
