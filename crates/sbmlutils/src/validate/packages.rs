//! Package checks on the supplied XML only. See PACKAGES.md for coverage.
mod comp;
mod fbc;
use super::numeric::real;
use super::{Report, symbols::attr};
use crate::valid_sid;
use roxmltree::Node;

const FBC1: &str = "http://www.sbml.org/sbml/level3/version1/fbc/version1";
const FBC2: &str = "http://www.sbml.org/sbml/level3/version1/fbc/version2";
const FBC3: &str = "http://www.sbml.org/sbml/level3/version1/fbc/version3";
pub(super) const COMP: &str = "http://www.sbml.org/sbml/level3/version1/comp/version1";
const DISTRIB: &str = "http://www.sbml.org/sbml/level3/version1/distrib/version1";

/// Supported package namespaces for callers choosing a validation backend.
pub const NAMESPACES: [&str; 5] = [FBC1, FBC2, FBC3, COMP, DISTRIB];

type Element<'a> = Node<'a, 'a>;

fn children<'a>(
    parent: Element<'a>,
    ns: &'a str,
    tag: &'a str,
) -> impl Iterator<Item = Element<'a>> {
    parent.children().filter(move |n| n.has_tag_name((ns, tag)))
}

pub(super) fn items<'a>(
    parent: Element<'a>,
    ns: &'a str,
    list: &'a str,
    tag: &'a str,
) -> impl Iterator<Item = Element<'a>> {
    children(parent, ns, list).flat_map(move |l| children(l, ns, tag))
}

// Do not interpret example markup embedded in notes, annotations or math.
fn elements<'a>(parent: Element<'a>) -> impl Iterator<Item = Element<'a>> {
    let mut skip = 0;
    parent.descendants().filter(move |n| {
        if !n.is_element() || n.range().start < skip {
            return false;
        }
        if matches!(n.tag_name().name(), "notes" | "annotation" | "math") {
            skip = n.range().end;
            return false;
        }
        true
    })
}

pub(super) fn check(root: Node, model: Node, report: &mut Report) {
    for ns in NAMESPACES {
        if !root.namespaces().any(|decl| decl.uri() == ns) {
            continue;
        }
        let (package, missing, wrong) = match ns {
            COMP => ("comp", 1020201, 1020212),
            DISTRIB => ("distrib", 1520101, 1520103),
            _ => ("fbc", 2020101, 2020103),
        };
        let expected = matches!(ns, COMP | DISTRIB);
        match root.attribute((ns, "required")) {
            Some("true" | "1") if expected => {}
            Some("false" | "0") if !expected => {}
            Some("true" | "1" | "false" | "0") => report.error(
                root,
                wrong,
                format!("{package}:required must be {expected}."),
            ),
            value => {
                if value.is_some_and(|s| !s.is_empty()) {
                    if ns != DISTRIB {
                        report.error(root, 1016, "Expected an XML Boolean.");
                    }
                    report.error(
                        root,
                        missing + 1,
                        format!("Invalid {package}:required Boolean."),
                    );
                }
                report.error(root, missing, format!("Missing {package}:required."));
            }
        }
        if ns == COMP {
            comp::check(root, model, report);
            continue;
        }
        // Each definition owns an independent symbol table. Check unused
        // definitions too, before they can disappear during flattening.
        let definitions = items(root, COMP, "listOfModelDefinitions", "modelDefinition");
        for scope in std::iter::once(model).chain(definitions) {
            if ns == DISTRIB {
                distrib(scope, report);
            } else {
                fbc::check(scope, root.tag_name().namespace().unwrap(), ns, report);
            }
        }
    }
}

fn unique_list(parent: Node, ns: &str, tag: &str, code: u32, out: &mut Report) {
    for duplicate in children(parent, ns, tag).skip(1) {
        out.error(duplicate, code, format!("Multiple {tag} elements."));
    }
}

fn identifier(n: Node, ns: &str, name: &str, code: u32, out: &mut Report) {
    if let Some(id) = n.attribute((ns, name))
        && !id.is_empty()
        && !valid_sid(id)
    {
        out.error(n, code, format!("Invalid {name} identifier: {id}"));
    }
}

fn reference(
    node: Node,
    ns: &str,
    key: &str,
    code: u32,
    exists: impl FnOnce(&str) -> bool,
    report: &mut Report,
) {
    if let Some(id) = node.attribute((ns, key)).filter(|s| !s.is_empty())
        && !exists(id)
    {
        report.error(
            node,
            code,
            format!("{key} does not resolve to the expected object: {id}"),
        );
    }
}

fn distrib(model: Node, report: &mut Report) {
    for n in elements(model).filter(|n| n.tag_name().namespace() == Some(DISTRIB)) {
        match n.tag_name().name() {
            "uncertainty" => {
                identifier(n, DISTRIB, "id", 1510302, report);
                continue;
            }
            "uncertParameter" | "uncertSpan" => {}
            _ => continue,
        }
        for (name, code) in [
            ("id", 1510302),
            ("var", 1520306),
            ("units", 1520307),
            ("varLower", 1520504),
            ("varUpper", 1520506),
        ] {
            identifier(n, DISTRIB, name, code, report);
        }
        for (name, code) in [
            ("value", 1520305),
            ("valueLower", 1520505),
            ("valueUpper", 1520507),
        ] {
            if let Some(v) = n.attribute((DISTRIB, name))
                && !v.is_empty()
                && !real(v.trim())
            {
                report.error(n, code, format!("Invalid {name} number: {v}"));
            }
        }
        match n.attribute((DISTRIB, "type")) {
            None => report.error(n, 1520303, "Missing uncertainty type."),
            // libSBML accepts both the original spelling and its correction.
            Some(
                "distribution"
                | "externalParameter"
                | "coeffientOfVariation"
                | "coefficientOfVariation"
                | "kurtosis"
                | "mean"
                | "median"
                | "mode"
                | "sampleSize"
                | "skewness"
                | "standardDeviation"
                | "standardError"
                | "variance"
                | "confidenceInterval"
                | "credibleInterval"
                | "interquartileRange"
                | "range",
            ) => {}
            Some(name) => {
                report.error(n, 1520308, format!("Unknown uncertainty type: {name}"));
                report.error(n, 1520303, "Missing valid uncertainty type.");
            }
        }
    }
}
