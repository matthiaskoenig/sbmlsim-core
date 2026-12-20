//! Package checks on the supplied XML only. See PACKAGES.md for coverage.
mod comp;
pub(super) mod distributions;
mod fbc;
mod groups;
mod layout;
mod multi;
mod qual;
mod render;
mod spatial;
use super::numeric::real;
use super::{Report, symbols::attr};
use crate::valid_sid;
use roxmltree::Node;

const FBC1: &str = "http://www.sbml.org/sbml/level3/version1/fbc/version1";
const FBC2: &str = "http://www.sbml.org/sbml/level3/version1/fbc/version2";
const FBC3: &str = "http://www.sbml.org/sbml/level3/version1/fbc/version3";
pub(super) const COMP: &str = "http://www.sbml.org/sbml/level3/version1/comp/version1";
const GROUPS: &str = "http://www.sbml.org/sbml/level3/version1/groups/version1";
const LAYOUT: &str = "http://www.sbml.org/sbml/level3/version1/layout/version1";
const RENDER: &str = "http://www.sbml.org/sbml/level3/version1/render/version1";
const MULTI: &str = "http://www.sbml.org/sbml/level3/version1/multi/version1";
const SPATIAL: &str = "http://www.sbml.org/sbml/level3/version1/spatial/version1";
const QUAL: &str = "http://www.sbml.org/sbml/level3/version1/qual/version1";
const DISTRIB: &str = "http://www.sbml.org/sbml/level3/version1/distrib/version1";
const EXTENDED: &str = "http://www.sbml.org/sbml/level3/version1/l3v2extendedmath/version1";

/// Supported package namespaces for callers choosing a validation backend.
pub const NAMESPACES: [&str; 12] = [
    LAYOUT, RENDER, FBC1, FBC2, FBC3, COMP, DISTRIB, GROUPS, QUAL, MULTI, SPATIAL, EXTENDED,
];

// Multi derives this element from Core Reaction. Its children, attributes,
// symbols and mathematical expressions still follow the Core rules.
pub(super) fn intra_reaction(n: Node) -> bool {
    n.has_tag_name((MULTI, "intraSpeciesReaction"))
        && n.parent_element().is_some_and(|p| {
            p.has_tag_name("listOfReactions")
                && p.tag_name().namespace() == n.document().root_element().tag_name().namespace()
        })
}

pub(super) fn core_kind<'a>(n: Node<'a, '_>) -> &'a str {
    if intra_reaction(n) {
        "reaction"
    } else {
        n.tag_name().name()
    }
}

// These packages attach children to Core objects, but only some of their
// extensions define attributes. Package-specific passes check the allowed
// fields on those owners. Reject stray attributes on the remaining owners.
pub(super) fn misplaced_attribute(ns: &str, tag: &str) -> bool {
    match ns {
        COMP | DISTRIB => true,
        FBC1 | FBC2 | FBC3 => !matches!(tag, "model" | "species" | "reaction"),
        SPATIAL => matches!(tag, "model" | "compartment" | "parameter"),
        _ => false,
    }
}

type Element<'a> = Node<'a, 'a>;

// In Level 3 Version 2 id and name live on SBase. Package writers
// (including libSBML) may serialize them without the package prefix.
fn core_field(n: Node, name: &str) -> bool {
    matches!(name, "id" | "name") && n.document().root_element().attribute("version") == Some("2")
}

fn package_field<'a>(n: Element<'a>, ns: &str, name: &str) -> Option<&'a str> {
    n.attribute((ns, name)).or_else(|| {
        if n.tag_name().namespace() == Some(ns) && core_field(n, name) {
            n.attribute(name)
        } else {
            None
        }
    })
}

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
        if matches!(
            n.tag_name().name(),
            "notes" | "annotation" | "math" | "message"
        ) {
            skip = n.range().end;
            return false;
        }
        true
    })
}

// Inspect only live package expressions. Never interpret MathML in a
// note, annotation, constraint message, or embedded MathML annotation.
pub(super) fn formulas<'a>(
    model: Element<'a>,
    core_scope_only: bool,
) -> impl Iterator<Item = Element<'a>> {
    let present =
        model.document().root_element().namespaces().any(|ns| {
            ns.uri() == DISTRIB || (!core_scope_only && matches!(ns.uri(), QUAL | SPATIAL))
        });
    present
        .then_some(model)
        .into_iter()
        .flat_map(elements)
        .filter(move |node| match node.tag_name().namespace() {
            Some(DISTRIB) => matches!(node.tag_name().name(), "uncertParameter" | "uncertSpan"),
            Some(SPATIAL) if !core_scope_only => node.has_tag_name("analyticVolume"),
            Some(QUAL) if !core_scope_only => node.has_tag_name("functionTerm"),
            _ => false,
        })
        .flat_map(|owner| owner.children().filter(|n| n.has_tag_name("math")))
}

pub(super) fn check(
    root: Node,
    model: Option<Node>,
    sources: Option<&std::collections::HashMap<String, String>>,
    report: &mut Report,
) {
    for ns in NAMESPACES {
        if !root.namespaces().any(|decl| decl.uri() == ns) {
            continue;
        }
        let code = match ns {
            LAYOUT => 6020101,
            RENDER => 1320101,
            GROUPS => 4020101,
            QUAL => 3020101,
            MULTI => 7020101,
            SPATIAL => 1220101,
            EXTENDED => 1420101,
            _ => 0,
        };
        if code != 0 {
            match root.attribute((ns, "required")) {
                None => report.unset(root, "required", code, true),
                Some("true" | "1") if matches!(ns, GROUPS | LAYOUT | RENDER) => {
                    report.persistent_id_error(root, code + 2, "This package must be optional.")
                }
                Some("false" | "0") if matches!(ns, MULTI | SPATIAL | EXTENDED) => {
                    report.persistent_id_error(root, code + 2, "This package must be required.")
                }
                Some("false" | "0")
                    if ns == QUAL
                        && model.is_some_and(|m| {
                            items(m, QUAL, "listOfTransitions", "transition")
                                .next()
                                .is_some()
                        }) =>
                {
                    report.error(
                        root,
                        3020103,
                        "Qualitative transitions require the Qual package.",
                    )
                }
                Some("true" | "false" | "0" | "1") => {}
                _ => {
                    report.error(root, code + 1, "The package required flag must be Boolean.");
                    report.unset(root, "required", code, false);
                }
            }
            for scope in model.into_iter().chain(items(
                root,
                COMP,
                "listOfModelDefinitions",
                "modelDefinition",
            )) {
                match ns {
                    LAYOUT => layout::check(scope, report),
                    RENDER => render::check(scope, report),
                    GROUPS => groups::check(scope, report),
                    QUAL => qual::check(scope, report),
                    MULTI => multi::check(scope, report),
                    SPATIAL => spatial::check(scope, report),
                    EXTENDED => (),
                    _ => unreachable!(),
                }
            }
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
            comp::check(root, model, sources, report);
            continue;
        }
        // Each definition owns an independent symbol table. Check unused
        // definitions too, before they can disappear during flattening.
        let definitions = items(root, COMP, "listOfModelDefinitions", "modelDefinition");
        for scope in model.into_iter().chain(definitions) {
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
    if let Some(id) = package_field(n, ns, name)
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
    if report.options.specification {
        distributions::check(model, report);
    }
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

// Groups and Qual extend the model-wide SId namespace. Local parameters and
// unit definitions have separate namespaces. Exclude opaque extension payloads.
fn global_ids<'a>(model: Element<'a>, ns: &str) -> std::collections::HashMap<&'a str, Element<'a>> {
    let core = model.document().root_element().tag_name().namespace();
    elements(model)
        .filter_map(|n| {
            let uri = n.tag_name().namespace();
            if uri == Some(ns) || matches!(n.tag_name().name(), "localParameter" | "unitDefinition")
            {
                return None;
            }
            let id = if uri == core || intra_reaction(n) {
                attr(n, "id")?
            } else {
                let uri = uri.filter(|u| NAMESPACES.contains(u))?;
                package_field(n, uri, "id")?
            };
            Some((id, n))
        })
        .collect()
}

// The package and Core vocabularies use distinct rule numbers even when
// the unexpected attribute has the same local name.
fn package_attributes(
    n: Node,
    ns: &str,
    allowed: &[&str],
    core_code: u32,
    package_code: u32,
    out: &mut Report,
) {
    for a in n.attributes() {
        let code = match a.namespace() {
            None if !matches!(a.name(), "metaid" | "sboTerm") && !core_field(n, a.name()) => {
                core_code
            }
            Some(uri) if uri == ns && !allowed.contains(&a.name()) => package_code,
            _ => continue,
        };
        out.error(
            n,
            code,
            format!(
                "Unexpected attribute '{}' on {}.",
                a.name(),
                n.tag_name().name()
            ),
        );
    }
}

fn package_children(
    n: Node,
    ns: &str,
    allowed: &[&str],
    core_code: u32,
    package_code: u32,
    out: &mut Report,
) {
    let core = n.document().root_element().tag_name().namespace();
    for child in n.children().filter(Node::is_element) {
        let tag = child.tag_name();
        let code = if tag.namespace() == core && !matches!(tag.name(), "notes" | "annotation") {
            core_code
        } else if tag.namespace() == Some(ns) && !allowed.contains(&tag.name()) {
            package_code
        } else {
            continue;
        };
        out.error(
            child,
            code,
            format!("Unexpected {} inside {}.", tag.name(), n.tag_name().name()),
        );
    }
}
