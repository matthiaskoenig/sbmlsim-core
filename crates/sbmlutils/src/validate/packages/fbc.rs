//! Flux balance constraints. Version 1 uses separate fluxBound elements.
use super::{
    FBC1, FBC3, Report, attr, children, elements, identifier, items, real, reference, unique_list,
};
use roxmltree::Node;
use std::collections::{HashMap, HashSet};

fn required(n: Node, ns: &str, name: &str, code: u32, out: &mut Report) {
    if super::package_field(n, ns, name).is_none_or(str::is_empty) {
        out.error(n, code, format!("Missing fbc:{name}."));
    }
}

fn enumeration(
    n: Node,
    ns: &str,
    name: &str,
    allowed: &[&str],
    codes: (u32, u32),
    out: &mut Report,
) {
    if let Some(value) = super::package_field(n, ns, name)
        && !allowed.contains(&value)
    {
        if !value.is_empty() {
            out.error(n, codes.0, format!("Invalid {name}: {value}"));
        }
        out.error(n, codes.1, format!("Missing valid fbc:{name}."));
    } else {
        required(n, ns, name, codes.1, out);
    }
}

fn chemistry(n: Node, ns: &str, out: &mut Report) {
    attributes(n, ns, &["charge", "chemicalFormula"], 2020301, out);
    if let Some(charge) = n.attribute((ns, "charge")) {
        if ns == FBC3 {
            if !real(charge.trim()) {
                out.error(n, 2020304, "FBC v3 charge must be a double.");
            }
        } else if charge.trim().parse::<i32>().is_err() {
            out.error(n, 2020302, "FBC charge must be an integer.");
        }
    }
    if let Some(formula) = n.attribute((ns, "chemicalFormula")) {
        let mut start = true;
        let mut digits = false;
        for c in formula.bytes() {
            if c.is_ascii_uppercase() {
                start = false;
                digits = false;
            } else if !start && c.is_ascii_digit() {
                digits = true;
            } else if start || digits || !c.is_ascii_lowercase() {
                out.error(n, 2020303, format!("Invalid chemical formula: {formula}"));
                break;
            }
        }
    }
}

fn legacy_bounds(model: Node, reactions: &HashSet<&str>, out: &mut Report) {
    let mut bounds = HashMap::new();
    for n in items(model, FBC1, "listOfFluxBounds", "fluxBound") {
        identifier(n, FBC1, "reaction", 2020404, out);
        required(n, FBC1, "reaction", 2020403, out);
        reference(
            n,
            FBC1,
            "reaction",
            2020408,
            |id| reactions.contains(id),
            out,
        );
        enumeration(
            n,
            FBC1,
            "operation",
            &["less", "lessEqual", "greater", "greaterEqual", "equal"],
            (2020406, 2020403),
            out,
        );
        required(n, FBC1, "value", 2020403, out);
        let (Some(id), Some(op), Some(text)) = (
            n.attribute((FBC1, "reaction")),
            n.attribute((FBC1, "operation")),
            n.attribute((FBC1, "value")),
        ) else {
            continue;
        };
        if text.is_empty() {
            continue;
        }
        if !real(text.trim()) {
            out.error(n, 2020407, "Invalid bound value.");
            out.error(n, 2020403, "Missing valid bound value.");
            continue;
        }
        let Ok(value) = text.trim().parse::<f64>() else {
            continue;
        };
        if value.is_nan() {
            out.error(n, 2020403, "Missing valid bound value.");
            continue;
        }
        // Equal constrains both sides. Repeated bounds agree only if their values match.
        for (side, applies) in [
            (0, matches!(op, "less" | "lessEqual" | "equal")),
            (1, matches!(op, "greater" | "greaterEqual" | "equal")),
        ] {
            if applies
                && bounds
                    .insert((id, side), value)
                    .is_some_and(|prior| prior != value)
            {
                out.error(
                    n,
                    2020409,
                    format!("Conflicting flux bounds for reaction {id}."),
                );
            }
        }
    }
}

fn association(n: Node, ns: &str, out: &mut Report) {
    let (minimum, maximum, code) = match n.tag_name().name() {
        "geneProductAssociation" => (1, 1, 2020805),
        "and" => (2, usize::MAX, 2021003),
        "or" => (2, usize::MAX, 2021103),
        _ => return,
    };
    let count = n
        .children()
        .filter(|child| {
            child.tag_name().namespace() == Some(ns)
                && matches!(child.tag_name().name(), "geneProductRef" | "and" | "or")
        })
        .count();
    if !(minimum..=maximum).contains(&count) {
        out.error(
            n,
            code,
            format!("Unexpected number of gene association children: {count}"),
        );
    }
}

fn attributes(node: Node, ns: &str, allowed: &[&str], code: u32, report: &mut Report) {
    for a in node.attributes().filter(|a| a.namespace() == Some(ns)) {
        if !allowed.contains(&a.name()) {
            report.error(
                node,
                code,
                format!("Unexpected fbc:{} attribute.", a.name()),
            );
        }
    }
}

// Level 3 Version 2 moved id and name onto SBase. In particular, an
// objective can carry an unqualified id in addition to its fbc:id.
fn core_attributes(n: Node, v2: bool, code: u32, out: &mut Report) {
    for a in n.attributes().filter(|a| a.namespace().is_none()) {
        match a.name() {
            "metaid" | "sboTerm" => (),
            "id" | "name" if v2 => (),
            key => out.error(
                n,
                code,
                format!(
                    "Unexpected Core attribute {key} on {}.",
                    n.tag_name().name()
                ),
            ),
        }
    }
}

fn structure(model: Node, ns: &str, out: &mut Report) {
    // Core and FBC share the SId space. Index Core first so forward references
    // and collisions are handled the same way regardless of document order.
    let mut ids = super::global_ids(model, ns);
    let v2 = model.document().root_element().attribute("version") == Some("2");
    let associations = &["geneProductRef", "and", "or"];
    for n in elements(model).filter(|n| n.tag_name().namespace() == Some(ns)) {
        let tag = n.tag_name().name();
        let list = match tag {
            "listOfObjectives" => Some(("objective", 2020204, 2020206, 2020202)),
            "listOfGeneProducts" => Some(("geneProduct", 2020211, 2020212, 2020202)),
            "listOfFluxBounds" => Some(("fluxBound", 2020203, 2020205, 2020202)),
            "listOfUserDefinedConstraints" => {
                Some(("userDefinedConstraint", 2020213, 2020214, 2020202))
            }
            "listOfFluxObjectives" | "listOfFluxes" => {
                Some(("fluxObjective", 2020508, 2020509, 2020507))
            }
            "listOfUserDefinedConstraintComponents" => {
                Some(("userDefinedConstraintComponent", 2021408, 2021409, 2021404))
            }
            _ => None,
        };
        if let Some((item, child_code, attr_code, empty_code)) = list {
            let allowed: &[&str] = if tag == "listOfObjectives" {
                &["activeObjective"]
            } else {
                &[]
            };
            core_attributes(n, v2, attr_code, out);
            attributes(n, ns, allowed, attr_code, out);
            super::package_children(n, ns, &[item], child_code, child_code, out);
            if children(n, ns, item).next().is_none() {
                out.error(
                    n,
                    empty_code,
                    format!("{tag} requires at least one {item}."),
                );
            }
            continue;
        }
        let (base, attrs, nested, nested_code): (u32, &[&str], &[&str], u32) = match tag {
            "fluxBound" => (
                2020400,
                &["id", "name", "reaction", "operation", "value"],
                &[],
                2020402,
            ),
            "objective" => (
                2020500,
                &["id", "name", "type"],
                &["listOfFluxObjectives", "listOfFluxes"],
                2020506,
            ),
            "fluxObjective" if ns == FBC3 => (
                2020600,
                &[
                    "id",
                    "name",
                    "reaction",
                    "coefficient",
                    "variableType",
                    "reaction2",
                ],
                &[],
                2020602,
            ),
            "fluxObjective" => (
                2020600,
                &["id", "name", "reaction", "coefficient"],
                &[],
                2020602,
            ),
            "geneProductAssociation" => (2020800, &["id", "name"], associations, 2020805),
            "geneProductRef" => (2020900, &["id", "geneProduct"], &[], 2020902),
            "and" => (2021000, &[], associations, 2021003),
            "or" => (2021100, &[], associations, 2021103),
            "geneProduct" => (
                2021200,
                &["id", "name", "label", "associatedSpecies"],
                &[],
                2021202,
            ),
            "userDefinedConstraintComponent" => (
                2021300,
                &[
                    "id",
                    "name",
                    "coefficient",
                    "variable",
                    "variable2",
                    "variableType",
                ],
                &[],
                2021302,
            ),
            "userDefinedConstraint" => (
                2021400,
                &["id", "name", "lowerBound", "upperBound"],
                &["listOfUserDefinedConstraintComponents"],
                2021404,
            ),
            _ => continue,
        };
        core_attributes(n, v2, base + 1, out);
        attributes(n, ns, attrs, base + 3, out);
        super::package_children(n, ns, nested, base + 2, nested_code, out);
        if let Some(id) = super::package_field(n, ns, "id") {
            identifier(
                n,
                ns,
                "id",
                if tag == "geneProductAssociation" {
                    2020804
                } else {
                    2010302
                },
                out,
            );
            if ids.insert(id, n).is_some() {
                out.error(n, 2010301, format!("Duplicate FBC identifier: {id}"));
            }
        }
    }
}

pub(super) fn check(model: Node, core: &str, ns: &str, report: &mut Report) {
    structure(model, ns, report);
    let parameters: HashMap<_, _> = items(model, core, "listOfParameters", "parameter")
        .filter_map(|n| Some((attr(n, "id")?, n)))
        .collect();
    let reactions: HashSet<_> = items(model, core, "listOfReactions", "reaction")
        .filter_map(|n| attr(n, "id"))
        .collect();
    let species: HashSet<_> = items(model, core, "listOfSpecies", "species")
        .filter_map(|n| attr(n, "id"))
        .collect();
    if ns == FBC1 {
        legacy_bounds(model, &reactions, report);
    } else {
        attributes(model, ns, &["strict"], 2010100, report);
        enumeration(
            model,
            ns,
            "strict",
            &["true", "false", "0", "1"],
            (2020210, 2020209),
            report,
        );
    }
    for tag in [
        "listOfObjectives",
        "listOfGeneProducts",
        "listOfFluxBounds",
        "listOfUserDefinedConstraints",
    ] {
        unique_list(model, ns, tag, 2020201, report);
    }
    for n in items(model, core, "listOfSpecies", "species") {
        chemistry(n, ns, report);
    }
    let mut labels = HashSet::new();
    let mut genes = HashSet::new();
    for gene in items(model, ns, "listOfGeneProducts", "geneProduct") {
        required(gene, ns, "id", 2021203, report);
        required(gene, ns, "label", 2021203, report);

        genes.extend(super::package_field(gene, ns, "id"));
        if let Some(label) = gene.attribute((ns, "label"))
            && !labels.insert(label)
        {
            report.error(
                gene,
                2021205,
                format!("Duplicate gene product label: {label}"),
            );
        }
        reference(
            gene,
            ns,
            "associatedSpecies",
            2021207,
            |id| species.contains(id),
            report,
        );
    }

    for list in children(model, ns, "listOfObjectives") {
        required(list, ns, "activeObjective", 2020207, report);
        identifier(list, ns, "activeObjective", 2020207, report);
        reference(
            list,
            ns,
            "activeObjective",
            2020208,
            |id| {
                children(list, ns, "objective")
                    .any(|n| super::package_field(n, ns, "id") == Some(id))
            },
            report,
        );
        for objective in children(list, ns, "objective") {
            required(objective, ns, "id", 2020503, report);
            enumeration(
                objective,
                ns,
                "type",
                &["maximize", "minimize"],
                (2020505, 2020503),
                report,
            );
            // libSBML also accepts the early FBC spelling listOfFluxes.
            let flux_lists = children(objective, ns, "listOfFluxObjectives").chain(children(
                objective,
                ns,
                "listOfFluxes",
            ));
            let mut list_count = 0;
            for list in flux_lists {
                list_count += 1;
                for flux in children(list, ns, "fluxObjective") {
                    required(flux, ns, "reaction", 2020603, report);
                    identifier(flux, ns, "reaction", 2020605, report);
                    required(flux, ns, "coefficient", 2020603, report);
                    if let Some(text) = flux.attribute((ns, "coefficient"))
                        && !text.is_empty()
                    {
                        if !real(text.trim()) {
                            report.error(flux, 2020607, "Invalid objective coefficient.");
                            report.error(flux, 2020603, "Missing valid coefficient.");
                        } else if matches!(model.attribute((ns, "strict")), Some("true" | "1"))
                            && text
                                .trim()
                                .parse::<f64>()
                                .is_ok_and(|value| !value.is_finite())
                        {
                            report.error(
                                flux,
                                2020608,
                                "Strict flux objective coefficient must be finite.",
                            );
                        }
                    }
                    if ns == FBC3 {
                        enumeration(
                            flux,
                            ns,
                            "variableType",
                            &["linear", "quadratic"],
                            (2020609, 2020601),
                            report,
                        );
                        identifier(flux, ns, "reaction2", 2020610, report);
                    }
                    reference(
                        flux,
                        ns,
                        "reaction",
                        2020606,
                        |id| reactions.contains(id),
                        report,
                    );
                    if ns == FBC3 {
                        reference(
                            flux,
                            ns,
                            "reaction2",
                            2020611,
                            |id| reactions.contains(id),
                            report,
                        );
                    }
                }
            }
            if list_count != 1 {
                report.error(
                    objective,
                    2020506,
                    "Expected exactly one list of flux objectives.",
                );
            }
        }
    }
    if ns == FBC3 {
        for constraint in items(
            model,
            ns,
            "listOfUserDefinedConstraints",
            "userDefinedConstraint",
        ) {
            if children(constraint, ns, "listOfUserDefinedConstraintComponents").count() != 1 {
                report.error(
                    constraint,
                    2021404,
                    "Expected exactly one list of constraint components.",
                );
            }
            for (key, code) in [("lowerBound", 2021405), ("upperBound", 2021406)] {
                required(constraint, ns, key, 2021403, report);
                reference(
                    constraint,
                    ns,
                    key,
                    code,
                    |id| parameters.contains_key(id),
                    report,
                );
            }
            for part in items(
                constraint,
                ns,
                "listOfUserDefinedConstraintComponents",
                "userDefinedConstraintComponent",
            ) {
                required(part, ns, "coefficient", 2021303, report);
                required(part, ns, "variable", 2021303, report);
                enumeration(
                    part,
                    ns,
                    "variableType",
                    &["linear", "quadratic"],
                    (2021306, 2021303),
                    report,
                );
                reference(
                    part,
                    ns,
                    "coefficient",
                    2021304,
                    |id| parameters.contains_key(id),
                    report,
                );
                for (key, code) in [("variable", 2021305), ("variable2", 2021308)] {
                    reference(
                        part,
                        ns,
                        key,
                        code,
                        |id| parameters.contains_key(id) || reactions.contains(id),
                        report,
                    );
                }
            }
        }
    }
    let strict = matches!(model.attribute((ns, "strict")), Some("true" | "1"));
    let assigned: HashSet<_> = items(model, core, "listOfInitialAssignments", "initialAssignment")
        .filter_map(|n| attr(n, "symbol"))
        .collect();
    for reaction in items(model, core, "listOfReactions", "reaction") {
        attributes(
            reaction,
            ns,
            &["lowerFluxBound", "upperFluxBound"],
            2020702,
            report,
        );
        unique_list(reaction, ns, "geneProductAssociation", 2020701, report);
        for tree in children(reaction, ns, "geneProductAssociation") {
            for gene in elements(tree).filter(|n| n.tag_name().namespace() == Some(ns)) {
                association(gene, ns, report);
                if !gene.has_tag_name((ns, "geneProductRef")) {
                    continue;
                }

                required(gene, ns, "geneProduct", 2020903, report);
                identifier(gene, ns, "geneProduct", 2020904, report);
                reference(
                    gene,
                    ns,
                    "geneProduct",
                    2020908,
                    |id| genes.contains(id),
                    report,
                );
            }
        }
        if ns == FBC1 {
            continue;
        }
        if strict {
            for side in ["listOfReactants", "listOfProducts"] {
                for part in items(reaction, core, side, "speciesReference") {
                    if attr(part, "id").is_some_and(|id| assigned.contains(id)) {
                        report.error(
                            part,
                            2020716,
                            "Strict FBC species references cannot have initial assignments.",
                        );
                    }
                    if matches!(attr(part, "constant"), Some("false" | "0")) {
                        report.error(
                            part,
                            2020714,
                            "Strict FBC species references must be constant.",
                        );
                    }
                    if attr(part, "stoichiometry").is_none_or(|v| {
                        !real(v.trim()) || v.trim().parse::<f64>().is_ok_and(|v| !v.is_finite())
                    }) {
                        report.error(part, 2020715, "Strict FBC requires finite stoichiometry.");
                    }
                }
            }
        }
        identifier(reaction, ns, "lowerFluxBound", 2020703, report);
        identifier(reaction, ns, "upperFluxBound", 2020704, report);
        let bounds = [
            reaction.attribute((ns, "lowerFluxBound")),
            reaction.attribute((ns, "upperFluxBound")),
        ];
        if strict && bounds.iter().any(|id| id.is_none_or(str::is_empty)) {
            report.error(
                reaction,
                2020707,
                "Strict FBC reactions require both flux bounds.",
            );
        }
        let mut resolved = [None, None];
        for (i, id) in bounds.into_iter().enumerate() {
            let Some(id) = id.filter(|s| !s.is_empty()) else {
                continue;
            };
            resolved[i] = parameters.get(id).copied();
            if resolved[i].is_none() {
                report.error(
                    reaction,
                    if i == 0 { 2020705 } else { 2020706 },
                    format!("Flux bound must reference a global parameter: {id}"),
                );
            }
        }
        // libSBML evaluates these rules once per reaction, after both references resolve.
        let [Some(lower), Some(upper)] = resolved else {
            continue;
        };
        if !strict {
            continue;
        }
        let pair = [lower, upper];
        if pair
            .iter()
            .any(|&p| matches!(attr(p, "constant"), Some("false" | "0")))
        {
            report.error(reaction, 2020708, "Both flux bounds must be constant.");
        }
        if bounds.iter().flatten().any(|id| assigned.contains(id)) {
            report.error(
                reaction,
                2020710,
                "Flux bounds cannot have initial assignments.",
            );
        }
        let values = pair.map(|parameter| {
            attr(parameter, "value")
                .filter(|v| real(v.trim()))
                .and_then(|v| v.trim().parse::<f64>().ok())
                .filter(|v| !v.is_nan())
        });
        if values.contains(&None) {
            report.error(reaction, 2020709, "Both flux bounds need numeric values.");
        }
        if values[0] == Some(f64::INFINITY) {
            report.error(
                reaction,
                2020711,
                "The lower flux bound cannot be positive infinity.",
            );
        } else if values[1] == Some(f64::NEG_INFINITY) {
            report.error(
                reaction,
                2020712,
                "The upper flux bound cannot be negative infinity.",
            );
        } else if let [Some(lo), Some(hi)] = values
            && lo > hi
        {
            report.error(
                reaction,
                2020713,
                "The lower flux bound exceeds the upper bound.",
            );
        }
    }
}
