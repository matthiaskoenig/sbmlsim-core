//! The reactions of the model as a stochastic simulation fires them.

use std::collections::{BTreeMap, HashSet};

use sbmlsim_abi::{Stochastic, StochasticChange, StochasticReaction, StochasticTerm};

use super::*;

/// Whether `e` reads the time, a delay or one of the symbols of `timed`.
fn reads_time(e: &Expr, timed: &HashSet<Symbol>) -> bool {
    match e {
        Expr::Number(_) | Expr::Bool(_) => false,
        Expr::Symbol(s) => *s == Symbol::Time || timed.contains(s),
        Expr::Apply { op, args } => *op == Op::Delay || args.iter().any(|a| reads_time(a, timed)),
        Expr::Piecewise { pieces, otherwise } => {
            pieces
                .iter()
                .any(|(v, c)| reads_time(v, timed) || reads_time(c, timed))
                || otherwise.as_deref().is_some_and(|o| reads_time(o, timed))
        }
    }
}

impl Builder<'_> {
    /// The reactions of the model for a stochastic simulation, `None` for a model without
    /// reactions: the states a firing of each reaction changes, and the features of the model
    /// such a simulation refuses. `rules` are the assignment rules of the model, each its
    /// target and its math.
    pub(super) fn stochastic(
        &mut self,
        rules: &[(Symbol, Expr)],
    ) -> Result<Option<Stochastic>, CompileError> {
        let m = self.m;
        if m.reactions.is_empty() {
            return Ok(None);
        }
        let mut refused = Vec::new();
        for (_, rule) in rules_with_math(m) {
            if let Rule::Rate { variable, .. } = rule {
                refused.push(format!("the rate rule of {variable}"));
            }
        }
        if !self.algebraic.is_empty() {
            refused.push("an algebraic rule".to_string());
        }
        if self.delay_seen {
            refused.push("a delay of the math".to_string());
        }
        if self.rate_of_seen {
            refused.push("a rateOf of the math".to_string());
        }
        // the targets of the assignment rules which follow the time, to a fixed point: a rule
        // may read the target of a rule behind it
        let mut timed = HashSet::new();
        loop {
            let before = timed.len();
            for (target, e) in rules {
                if !timed.contains(target) && reads_time(e, &timed) {
                    timed.insert(*target);
                }
            }
            if timed.len() == before {
                break;
            }
        }
        // whether the value of a parameter of a term stays as the initialization left it
        let ruled = |b: &Self, id: &str| {
            b.assignment_rule.contains_key(id)
                || b.rate_rule.contains_key(id)
                || b.algebraic.contains(id)
        };
        let mut reactions = Vec::with_capacity(m.reactions.len());
        for (j, r) in m.reactions.iter().enumerate() {
            let rate = self.reaction_rate(j)?;
            if reads_time(&rate, &timed) {
                refused.push(format!(
                    "the kinetic law of {}, which depends on the time",
                    r.id
                ));
            }
            // the terms by the index of the state, in the order of the references
            let mut changes: BTreeMap<u32, (String, Vec<StochasticTerm>)> = BTreeMap::new();
            let references = r
                .reactants
                .iter()
                .map(|s| (s, -1.0))
                .chain(r.products.iter().map(|s| (s, 1.0)));
            for (reference, sign) in references {
                let Some(&Item::Species(i)) = self.items.get(reference.species.as_str()) else {
                    continue;
                };
                // a boundary or constant species is a parameter, which no reaction changes
                let Symbol::State(k) = self.species[i].symbol else {
                    continue;
                };
                if !matches!(self.sources[k as usize], Source::Reactions(_)) {
                    continue;
                }
                let (factor, stoichiometry) = match &reference.id {
                    Some(sid) => {
                        if ruled(self, sid) {
                            refused.push(format!(
                                "the stoichiometry {sid} of the reaction {}, which a rule sets",
                                r.id
                            ));
                        }
                        (sign, Some(sid.clone()))
                    }
                    // libroadrunner: a missing stoichiometry is 1
                    None => (sign * reference.stoichiometry.unwrap_or(1.0), None),
                };
                let species = &m.species[i];
                let conversion = species
                    .conversion_factor
                    .as_ref()
                    .or(m.conversion_factor.as_ref())
                    .cloned();
                if let Some(cf) = &conversion
                    && ruled(self, cf)
                {
                    refused.push(format!(
                        "the conversion factor {cf} of the species {}, which a rule sets",
                        species.id
                    ));
                }
                changes
                    .entry(k)
                    .or_insert_with(|| (species.id.clone(), Vec::new()))
                    .1
                    .push(StochasticTerm {
                        factor,
                        stoichiometry,
                        conversion,
                    });
            }
            reactions.push(StochasticReaction {
                id: r.id.clone(),
                reversible: r.reversible,
                changes: changes
                    .into_values()
                    .map(|(state, terms)| StochasticChange { state, terms })
                    .collect(),
            });
        }
        refused.sort();
        refused.dedup();
        Ok(Some(Stochastic { reactions, refused }))
    }
}
