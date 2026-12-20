//! SBO membership and placement according to the reference ontology snapshot.
use super::{Report, symbols::attr};
use roxmltree::Node;

#[path = "sbo_terms.rs"]
mod terms;
use terms::*;

pub(super) fn check(n: Node, out: &mut Report) {
    if !out.options.sbo_consistency {
        return;
    }
    let Some(text) = attr(n, "sboTerm").and_then(|s| s.strip_prefix("SBO:")) else {
        return;
    };
    if text.len() != 7 || !text.bytes().all(|b| b.is_ascii_digit()) {
        return; // Syntax is checked by numeric::check.
    }
    let Ok(term) = text.parse::<usize>() else {
        return;
    };
    let flags = TERMS.get(term).copied().unwrap_or_default();
    let tag = super::packages::core_kind(n);
    let (branch, code) = match tag {
        "sbml" => (FRAMEWORK, 10719),
        "model" | "modelDefinition" => (FRAMEWORK | INTERACTION, 10701),
        "functionDefinition" => (MATH, 10702),
        "parameter" => (PARAMETER, 10703),
        "initialAssignment" => (MATH, 10704),
        "assignmentRule" | "algebraicRule" | "rateRule" => (MATH, 10705),
        "constraint" => (MATH, 10706),
        "reaction" => (INTERACTION, 10707),
        "speciesReference" => (PARTICIPANT, 10708),
        "modifierSpeciesReference" => (MODIFIER, 10708),
        "kineticLaw" => (RATE, 10709),
        "event" => (INTERACTION, 10710),
        "eventAssignment" => (MATH, 10711),
        "compartment" => (MATERIAL, 10712),
        "species" => (MATERIAL, 10713),
        "trigger" => (MATH, 10716),
        "delay" => (MATH, 10717),
        "localParameter" => (PARAMETER, 10718),
        _ => return,
    };
    if !matches!(tag, "sbml" | "localParameter") {
        if flags & OBSOLETE != 0 {
            out.warning(n, 99702, format!("SBO:{text} is obsolete."));
        } else if flags & KNOWN == 0 {
            out.warning(
                n,
                99701,
                format!("SBO:{text} is absent from the reference ontology."),
            );
            return;
        }
    }
    if flags & branch == 0 {
        out.warning(
            n,
            code,
            format!("SBO:{text} is outside the expected branch for {tag}."),
        );
    }
}

/// Known ontology branches used to detect conflicting group classifications.
/// Ignore term status and avoid inferring incompatibility for unclassified terms.
pub(super) fn branch(id: usize) -> Option<u16> {
    TERMS.get(id).map(|v| v & !(KNOWN | OBSOLETE))
}
