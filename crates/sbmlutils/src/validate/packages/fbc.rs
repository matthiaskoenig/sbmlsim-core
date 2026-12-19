//! Flux balance constraints. Version 1 uses separate fluxBound elements.
use super::{
    FBC1, FBC3, Report, attr, children, elements, identifier, items, real, reference, unique_list,
};
use roxmltree::Node;
use std::collections::{HashMap, HashSet};

fn required(n: Node, ns: &str, name: &str, code: u32, out: &mut Report) {
    if n.attribute((ns, name)).is_none_or(str::is_empty) {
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
    if let Some(value) = n.attribute((ns, name))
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
    if let Some(charge) = n.attribute((ns, "charge"))
        && charge.trim().parse::<i32>().is_err()
    {
        out.error(n, 2020302, "FBC charge must be an integer.");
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
        if !matches!(a.name(), "id" | "name") && !allowed.contains(&a.name()) {
            report.error(
                node,
                code,
                format!("Unexpected fbc:{} attribute.", a.name()),
            );
        }
    }
}

pub(super) fn check(model: Node, core: &str, ns: &str, report: &mut Report) {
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
    for tag in ["listOfObjectives", "listOfGeneProducts", "listOfFluxBounds"] {
        unique_list(model, ns, tag, 2020201, report);
    }
    for n in items(model, core, "listOfSpecies", "species") {
        chemistry(n, ns, report);
    }
    let mut labels = HashSet::new();
    let mut genes = HashSet::new();
    for gene in items(model, ns, "listOfGeneProducts", "geneProduct") {
        attributes(gene, ns, &["label", "associatedSpecies"], 2021203, report);
        required(gene, ns, "id", 2021203, report);
        required(gene, ns, "label", 2021203, report);
        identifier(gene, ns, "id", 10310, report);
        genes.extend(gene.attribute((ns, "id")));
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
    let mut objective_ids = HashSet::new();
    for list in children(model, ns, "listOfObjectives") {
        attributes(list, ns, &["activeObjective"], 2020206, report);
        required(list, ns, "activeObjective", 2020207, report);
        identifier(list, ns, "activeObjective", 2020207, report);
        reference(
            list,
            ns,
            "activeObjective",
            2020208,
            |id| children(list, ns, "objective").any(|n| n.attribute((ns, "id")) == Some(id)),
            report,
        );
        for objective in children(list, ns, "objective") {
            attributes(objective, ns, &["type"], 2020503, report);
            required(objective, ns, "id", 2020503, report);
            identifier(objective, ns, "id", 2010302, report);
            if let Some(id) = objective.attribute((ns, "id"))
                && (!objective_ids.insert(id)
                    || parameters.contains_key(id)
                    || species.contains(id)
                    || reactions.contains(id))
            {
                report.error(
                    objective,
                    2010301,
                    format!("Duplicate objective identifier: {id}"),
                );
            }
            enumeration(
                objective,
                ns,
                "type",
                &["maximize", "minimize"],
                (2020505, 2020503),
                report,
            );
            if children(objective, ns, "listOfFluxObjectives").count() != 1
                || items(objective, ns, "listOfFluxObjectives", "fluxObjective")
                    .next()
                    .is_none()
            {
                report.error(
                    objective,
                    2020506,
                    "Expected one nonempty list of flux objectives.",
                );
            }
            for flux in items(objective, ns, "listOfFluxObjectives", "fluxObjective") {
                let allowed: &[&str] = if ns == FBC3 {
                    &["reaction", "coefficient", "variableType", "reaction2"]
                } else {
                    &["reaction", "coefficient"]
                };
                attributes(flux, ns, allowed, 2020603, report);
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
    }
    if ns == FBC3 {
        for constraint in items(
            model,
            ns,
            "listOfUserDefinedConstraints",
            "userDefinedConstraint",
        ) {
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
            attributes(tree, ns, &[], 2020803, report);
            for gene in elements(tree).filter(|n| n.tag_name().namespace() == Some(ns)) {
                association(gene, ns, report);
                if !gene.has_tag_name((ns, "geneProductRef")) {
                    continue;
                }
                attributes(gene, ns, &["geneProduct"], 2020903, report);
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
