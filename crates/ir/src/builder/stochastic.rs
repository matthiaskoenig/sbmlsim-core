//! The reactions of the model as a stochastic simulation fires them.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use sbmlsim_abi::{
    Stochastic, StochasticChange, StochasticReaction, StochasticTerm, StochasticTimeRoot,
};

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

/// The symbols `e` reads, into `out`.
fn symbols(e: &Expr, out: &mut BTreeSet<Symbol>) {
    match e {
        Expr::Number(_) | Expr::Bool(_) => {}
        Expr::Symbol(s) => {
            out.insert(*s);
        }
        Expr::Apply { args, .. } => args.iter().for_each(|a| symbols(a, out)),
        Expr::Piecewise { pieces, otherwise } => {
            for (v, c) in pieces {
                symbols(v, out);
                symbols(c, out);
            }
            if let Some(o) = otherwise {
                symbols(o, out);
            }
        }
    }
}

/// The states the values of expressions follow: the ones they read, directly or through the
/// assignment rules.
struct StateReads {
    /// The states the target of every assignment rule follows.
    rules: HashMap<Symbol, BTreeSet<u32>>,
}

impl StateReads {
    fn new(rules: &[(Symbol, Expr)]) -> Self {
        let direct: Vec<(Symbol, BTreeSet<Symbol>)> = rules
            .iter()
            .map(|(target, e)| {
                let mut read = BTreeSet::new();
                symbols(e, &mut read);
                (*target, read)
            })
            .collect();
        let mut reads = StateReads {
            rules: rules.iter().map(|(t, _)| (*t, BTreeSet::new())).collect(),
        };
        // to a fixed point: a rule may read the target of a rule behind it
        loop {
            let mut grown = false;
            for (target, read) in &direct {
                let states = reads.of_symbols(read);
                let known = reads.rules.get_mut(target).expect("the target of a rule");
                if states.len() > known.len() {
                    *known = states;
                    grown = true;
                }
            }
            if !grown {
                break;
            }
        }
        reads
    }

    fn of_symbols(&self, read: &BTreeSet<Symbol>) -> BTreeSet<u32> {
        let mut states = BTreeSet::new();
        for symbol in read {
            match (self.rules.get(symbol), symbol) {
                (Some(followed), _) => states.extend(followed),
                (None, Symbol::State(k)) => {
                    states.insert(*k);
                }
                (None, _) => {}
            }
        }
        states
    }

    /// The states `e` follows, ascending.
    fn of(&self, e: &Expr) -> BTreeSet<u32> {
        let mut read = BTreeSet::new();
        symbols(e, &mut read);
        self.of_symbols(&read)
    }
}

/// Whether the trigger `e` reads the time only as a side of a comparison whose other side
/// does not read it (`time >= c`, `c < time`, a chain `a < time <= b`): between two firings
/// such a trigger changes only at the values the time is compared with.
fn compares_time(e: &Expr, timed: &HashSet<Symbol>) -> bool {
    match e {
        Expr::Number(_) | Expr::Bool(_) => true,
        Expr::Symbol(s) => *s != Symbol::Time && !timed.contains(s),
        Expr::Apply {
            op: Op::Eq | Op::Neq | Op::Gt | Op::Geq | Op::Lt | Op::Leq,
            args,
        } => {
            let time = |a: &Expr| *a == Expr::Symbol(Symbol::Time);
            args.iter().all(|a| time(a) || !reads_time(a, timed))
                && args
                    .windows(2)
                    .all(|pair| !(time(&pair[0]) && time(&pair[1])))
        }
        Expr::Apply { op, args } => {
            *op != Op::Delay && args.iter().all(|a| compares_time(a, timed))
        }
        Expr::Piecewise { pieces, otherwise } => {
            pieces
                .iter()
                .all(|(v, c)| compares_time(v, timed) && compares_time(c, timed))
                && otherwise.as_deref().is_none_or(|o| compares_time(o, timed))
        }
    }
}

impl Builder<'_> {
    /// The reactions of the model for a stochastic simulation, `None` for a model without
    /// reactions: the states a firing of each reaction changes, and the features of the model
    /// such a simulation refuses. `rules` are the assignment rules of the model, each its
    /// target and its math, and `events` its events.
    pub(super) fn stochastic(
        &mut self,
        rules: &[(Symbol, Expr)],
        events: &[Event],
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
        let state_reads = StateReads::new(rules);
        // the triggers which read the time: the root functions of their comparisons with it
        let mut timed_events = Vec::new();
        let mut time_roots = Vec::new();
        let mut first_root = 0;
        for (i, event) in events.iter().enumerate() {
            let roots = event.root_functions();
            if reads_time(&event.trigger, &timed) {
                if compares_time(&event.trigger, &timed) {
                    timed_events.push(index(i));
                    for (k, root) in roots.iter().enumerate() {
                        let Expr::Apply {
                            op: Op::Minus,
                            args,
                        } = root
                        else {
                            continue;
                        };
                        let negated = match args.as_slice() {
                            [Expr::Symbol(Symbol::Time), _] => false,
                            [_, Expr::Symbol(Symbol::Time)] => true,
                            _ => continue,
                        };
                        let value = &args[usize::from(!negated)];
                        time_roots.push(StochasticTimeRoot {
                            root: index(first_root + k),
                            negated,
                            state: !state_reads.of(value).is_empty(),
                        });
                    }
                } else {
                    refused.push(format!(
                        "the trigger of the event {}, which depends on the time other than by a \
                         comparison of the time with a value",
                        event.id.clone().unwrap_or_else(|| format!("#{i}"))
                    ));
                }
            }
            first_root += roots.len();
        }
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
                reads: state_reads
                    .of(&rate)
                    .into_iter()
                    .map(|k| self.state_ids[k as usize].to_string())
                    .collect(),
                changes: changes
                    .into_values()
                    .map(|(state, terms)| StochasticChange { state, terms })
                    .collect(),
            });
        }
        refused.sort();
        refused.dedup();
        Ok(Some(Stochastic {
            reactions,
            refused,
            timed_events,
            time_roots,
            // the code generation sets it for a model whose code has the function
            propensity: false,
        }))
    }
}
