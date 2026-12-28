//! Structural overdetermination (Level 3 Core, rule 10601).
use super::{Report, symbols::attr};
use roxmltree::Node;
use sbmlsim_sbml::math::MATHML_NS;
use std::collections::HashSet;

type Element<'a> = Node<'a, 'a>;

fn mutable(n: Node) -> bool {
    matches!(attr(n, "constant"), Some("false" | "0"))
}

pub(super) fn check<'a>(
    model: Element<'a>,
    elements: &[Element<'a>],
    symbols: &super::symbols::Index<'a>,
    before: (usize, usize),
    out: &mut Report,
) {
    // A species balance has only one possible target. Multiple reactions
    // contribute to the same balance, so reserve that species only once.
    let algebraic = out.options.overdetermined_model
        && elements.iter().any(|n| {
            n.has_tag_name("algebraicRule")
                && n.children().any(|c| c.has_tag_name((MATHML_NS, "math")))
        });
    // Use the symbol slots directly while keeping first-seen variable order
    // for the deterministic matching algorithm and its work limit.
    let mut reserved = if algebraic {
        vec![false; symbols.names.len()]
    } else {
        Vec::new()
    };
    let mut conflicts = HashSet::new();
    for &n in elements {
        if !n.has_tag_name("speciesReference") {
            continue;
        }
        let Some(id) = attr(n, "species").and_then(|name| symbols.names.lookup(name)) else {
            continue;
        };
        let Some(species) = symbols.declaration(id) else {
            continue;
        };
        if !species.has_tag_name("species")
            || !matches!(attr(species, "boundaryCondition"), Some("false" | "0"))
        {
            continue;
        }
        let constant = matches!(attr(species, "constant"), Some("true" | "1"));
        let defined = symbols.has_rule(id);
        if (defined || constant) && conflicts.insert(id) {
            if defined {
                out.error(species, 20610, "A non-boundary reactant or product cannot also be the target of an assignment or rate rule.");
            }
            if constant {
                out.error(
                    species,
                    20611,
                    "A non-boundary reactant or product cannot be constant.",
                );
            }
        }
        if algebraic
            && let Some(reaction) = n.parent_element().and_then(|list| list.parent_element())
            && reaction.children().any(|c| {
                c.has_tag_name("kineticLaw") && c.tag_name().namespace() == n.tag_name().namespace()
            })
        {
            reserved[id.index()] = true;
        }
    }
    if !algebraic || out.findings.len() != before.0 {
        return;
    }
    // libSBML's equation graph includes mutable names from both sides of
    // assignment and rate rules, and the reaction and formula of each law.
    let mut variables = vec![None; reserved.len()];
    let mut count = 0;
    for &n in elements {
        let target = match n.tag_name().name() {
            "species" | "parameter" | "compartment" | "speciesReference" if mutable(n) => {
                symbols.names.cached(n)
            }
            "kineticLaw" => n.parent_element().and_then(|r| symbols.names.cached(r)),
            _ => None,
        };
        if let Some(slot) = target.map(|id| id.index())
            && !reserved[slot]
            && variables[slot].is_none()
        {
            variables[slot] = Some(count);
            count += 1;
        }
    }
    let mut equations = Vec::new();
    for &rule in elements {
        let target = match rule.tag_name().name() {
            "rateRule" | "assignmentRule" => symbols.names.cached(rule),
            "kineticLaw" => rule.parent_element().and_then(|r| symbols.names.cached(r)),
            "algebraicRule" => None,
            _ => continue,
        };
        let mut row = Vec::new();
        if let Some(id) = target.and_then(|id| variables[id.index()]) {
            row.push(id);
        }
        // A kinetic law can shadow a mutable model variable. Such a local
        // constant cannot satisfy another equation in the global system.
        let mut locals = HashSet::new();
        if out.options.specification && rule.has_tag_name("kineticLaw") {
            let ns = rule.tag_name().namespace();
            locals.extend(
                rule.children()
                    .filter(|n| {
                        n.tag_name().namespace() == ns && n.has_tag_name("listOfLocalParameters")
                    })
                    .flat_map(|list| list.children())
                    .filter(|n| n.tag_name().namespace() == ns && n.has_tag_name("localParameter"))
                    .filter_map(|n| attr(n, "id")),
            );
        }
        for ci in rule
            .children()
            .filter(|n| n.has_tag_name((MATHML_NS, "math")))
            .flat_map(super::dependencies::identifiers)
        {
            let name = ci.text().unwrap_or_default().trim();
            if !locals.contains(name)
                && let Some(slot) = symbols
                    .names
                    .cached(ci)
                    .or_else(|| symbols.names.lookup(name))
                && let Some(id) = variables[slot.index()]
            {
                row.push(id);
            }
        }
        row.sort_unstable();
        row.dedup();
        equations.push(row);
    }
    match cover(&equations, count) {
        Some(true) => {}
        Some(false) => {
            out.warnings.truncate(before.1);
            out.error(
                model,
                10601,
                "The algebraic equations cannot be assigned distinct free variables.",
            );
        }
        None => out.skipped.push("algebraic matching work limit"),
    }
}

// Iterative augmenting paths. Stamps avoid clearing arrays on every search.
// None is inconclusive, never an assertion of invalidity.
fn cover(rows: &[Vec<usize>], count: usize) -> Option<bool> {
    if rows.len() > count {
        return Some(false);
    }
    const FREE: usize = usize::MAX;
    let mut owner = vec![FREE; count];
    let mut previous = vec![FREE; rows.len()];
    let mut matched = vec![FREE; rows.len()];
    let mut visited = vec![FREE; rows.len()];
    let mut queue = Vec::new();
    let mut budget = 32_000_000usize;
    for start in 0..rows.len() {
        queue.clear();
        queue.push(start);
        visited[start] = start;
        let mut cursor = 0;
        'search: loop {
            let Some(&row) = queue.get(cursor) else {
                return Some(false);
            };
            cursor += 1;
            budget = budget.checked_sub(rows[row].len())?;
            for &variable in &rows[row] {
                let next = owner[variable];
                if next == FREE {
                    let (mut current, mut free) = (row, variable);
                    loop {
                        owner[free] = current;
                        free = std::mem::replace(&mut matched[current], free);
                        if current == start {
                            break 'search;
                        }
                        current = previous[current];
                    }
                }
                if visited[next] != start {
                    visited[next] = start;
                    previous[next] = row;
                    queue.push(next);
                }
            }
        }
    }
    Some(true)
}

#[cfg(test)]
mod tests {
    use super::cover;

    #[test]
    fn alternating_paths_and_local_deficiency() {
        assert_eq!(cover(&[vec![0, 1], vec![0]], 2), Some(true));
        assert_eq!(cover(&[vec![0], vec![0], vec![1, 2]], 3), Some(false));
        let mut chain: Vec<_> = (0..10000).map(|i| vec![i, i + 1]).collect();
        chain.push(vec![0]);
        assert_eq!(cover(&chain, 10001), Some(true));
    }
}
