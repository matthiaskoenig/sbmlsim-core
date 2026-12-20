//! Distrib uncertainty records and MathML operators. A csymbol definition
//! URL determines the distribution and whether truncation bounds are legal.
use super::{
    DISTRIB as NS, Element, Report, children, elements, global_ids, package_attributes,
    package_children, package_field, unique_list,
};
use roxmltree::Node;
use std::collections::HashSet;

pub(crate) fn operator<'a>(node: Node<'a, '_>) -> Option<&'a str> {
    if !node.has_tag_name("csymbol") {
        return None;
    }
    node.attribute("definitionURL")?
        .strip_prefix("http://www.sbml.org/sbml/symbols/distrib/")
}

pub(crate) fn valid_arity(name: &str, count: usize) -> Option<bool> {
    Some(match name {
        "bernoulli" => count == 1,
        "uniform" => count == 2,
        "cauchy" | "laplace" => matches!(count, 1 | 2 | 4),
        "binomial" | "normal" | "gamma" | "lognormal" => matches!(count, 2 | 4),
        "chisquare" | "exponential" | "poisson" | "rayleigh" => matches!(count, 1 | 3),
        _ => return None,
    })
}

pub(crate) fn extended(node: Node) -> bool {
    node.document()
        .root_element()
        .namespaces()
        .any(|ns| ns.uri() == super::EXTENDED)
}

const ID: &[&str] = &["id", "name"];
const PARAMETER: &[&str] = &[
    "id",
    "name",
    "type",
    "value",
    "var",
    "units",
    "definitionURL",
];
const SPAN: &[&str] = &[
    "id",
    "name",
    "type",
    "value",
    "var",
    "units",
    "definitionURL",
    "valueUpper",
    "valueLower",
    "varUpper",
    "varLower",
];
const MATH: &str = "http://www.w3.org/1998/Math/MathML";

pub(super) fn check(model: Element, r: &mut Report) {
    let nodes = || elements(model).filter(|n| n.tag_name().namespace() == Some(NS));
    if nodes().next().is_none() {
        return;
    }
    // A reference can point forward, including into another uncertainty.
    let mut ids = global_ids(model, NS);
    let core = model
        .document()
        .root_element()
        .tag_name()
        .namespace()
        .unwrap();
    let units: HashSet<_> = super::items(model, core, "listOfUnitDefinitions", "unitDefinition")
        .filter_map(|u| u.attribute("id"))
        .collect();
    for n in nodes() {
        if let Some(id) = package_field(n, NS, "id")
            && ids.insert(id, n).is_some()
        {
            r.error(
                n,
                1510301,
                format!("Duplicate uncertainty identifier {id}."),
            );
        }
    }
    let mut lists = HashSet::new();
    for n in nodes() {
        let tag = n.tag_name().name();
        if let Some(parent) = n.parent_element()
            && parent.tag_name().namespace() != Some(NS)
            && (tag != "listOfUncertainties" || !lists.insert(parent.id()))
        {
            r.error(n, 1520201, "Only one listOfUncertainties is allowed here.");
        }
        match tag {
            "listOfUncertainties" => {
                package_attributes(n, NS, ID, 1520203, 1520203, r);
                package_children(n, NS, &["uncertainty"], 1520202, 1520202, r);
            }
            "uncertainty" => {
                package_attributes(n, NS, ID, 1520401, 1520404, r);
                package_children(
                    n,
                    NS,
                    &["uncertParameter", "uncertSpan"],
                    1520402,
                    1520403,
                    r,
                );
                let mut seen = HashSet::new();
                for child in n
                    .children()
                    .filter(|c| c.is_element() && c.tag_name().namespace() == Some(NS))
                {
                    let Some(ty) = child.attribute((NS, "type")) else {
                        continue;
                    };
                    let ty = match ty {
                        "externalParameter" => continue,
                        "coeffientOfVariation" => "coefficientOfVariation",
                        ty => ty,
                    };
                    if !seen.insert(ty) {
                        let code = if child.has_tag_name((NS, "uncertSpan")) {
                            1520451
                        } else {
                            1520450
                        };
                        r.error(
                            child,
                            code,
                            format!("Duplicate uncertainty statistic {ty}."),
                        );
                    }
                }
            }
            "listOfUncertParameters" => {
                package_attributes(n, NS, ID, 1520311, 1520312, r);
                package_children(
                    n,
                    NS,
                    &["uncertParameter", "uncertSpan"],
                    1520310,
                    1520310,
                    r,
                );
            }
            "uncertParameter" | "uncertSpan" => {
                parameter(n, tag == "uncertSpan", r);
                for (key, code) in [
                    ("var", 1520307),
                    ("varLower", 1520504),
                    ("varUpper", 1520506),
                ] {
                    if let Some(id) = n.attribute((NS, key))
                        && !ids.contains_key(id)
                    {
                        r.error(n, code, format!("Unknown {key} reference {id}."));
                    }
                }
                if let Some(unit) = n.attribute((NS, "units"))
                    && !units.contains(unit)
                    && !crate::decode::UNIT_KINDS.contains(&unit)
                {
                    r.error(n, 1520308, format!("Unknown uncertainty units {unit}."));
                }
            }
            _ => {}
        }
    }
}

fn parameter(n: Element, span: bool, r: &mut Report) {
    let base = if span { 1520500 } else { 1520300 };
    package_attributes(
        n,
        NS,
        if span { SPAN } else { PARAMETER },
        base + 1,
        base + 3,
        r,
    );
    package_children(n, NS, &["listOfUncertParameters"], base + 2, 1520304, r);
    unique_list(n, NS, "listOfUncertParameters", 1520304, r);
    unique_list(n, MATH, "math", 1520304, r);
    let has = |key| n.attribute((NS, key)).is_some();
    let nested = children(n, NS, "listOfUncertParameters").next().is_some()
        || children(n, MATH, "math").next().is_some();
    if has("value") && has("var") {
        r.error(n, 1520350, "Choose either value or var for an uncertainty.");
    }
    if span {
        if let (Some(lower), Some(upper)) = (
            n.attribute((NS, "valueLower")),
            n.attribute((NS, "valueUpper")),
        ) && let (Ok(lo), Ok(hi)) = (lower.trim().parse::<f64>(), upper.trim().parse::<f64>())
            && lo > hi
        {
            r.error(n, 1520503, "The lower bound exceeds the upper bound.");
        }
        for (v, key, code) in [
            ("valueLower", "varLower", 1520550),
            ("valueUpper", "varUpper", 1520551),
        ] {
            if has(v) && has(key) {
                r.error(n, code, format!("Choose either {v} or {key} for a bound."));
            }
        }
    }
    match n.attribute((NS, "type")) {
        None if span => r.error(n, 1520503, "An uncertainty span requires a type."),
        Some("externalParameter")
            if n.attribute((NS, "definitionURL"))
                .is_none_or(|s| s.trim().is_empty()) =>
        {
            r.error(n, 1520309, "An external parameter needs a definitionURL.");
        }
        None | Some("externalParameter") => {}
        Some("confidenceInterval" | "credibleInterval" | "interquartileRange" | "range") => {
            if !span {
                r.error(n, 1520305, "An interval requires an uncertSpan.");
            } else {
                if has("value") || has("var") || has("definitionURL") {
                    r.error(n, 1520553, "An interval must use bounds.");
                }
                if nested {
                    r.error(n, 1520554, "An interval cannot contain math or parameters.");
                }
            }
        }
        Some(_) if span => r.error(n, 1520552, "Expected an interval or externalParameter."),
        Some("distribution") => {
            if has("value") || has("var") {
                r.error(n, 1520354, "A distribution cannot have value or var.");
            }
        }
        Some(_) => {
            if has("definitionURL") {
                r.error(n, 1520352, "A statistic cannot have a definitionURL.");
            }
            if nested {
                r.error(n, 1520353, "A statistic cannot contain math or parameters.");
            }
        }
    }
}
