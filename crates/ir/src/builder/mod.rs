//! The construction of the [`Model`] from the data model of the reader.

mod algebraic;
mod entities;
mod outputs;
mod rates;
mod stochastic;

use outputs::ordered;

use std::collections::HashMap;

use sbmlsim_sbml::math::{Distrib, Node};
use sbmlsim_sbml::{
    Event as SbmlEvent, InitialAssignment, Model as Sbml, Rule, SpeciesReference, Trigger,
};

use crate::expr::{self, Context, Scope};
use crate::order::order;
use crate::{
    Assignment, CompileError, Entity, EntityKind, Event, EventAssignment, Expr, Model, Op,
    SelectionDef, SelectionKind, SpeciesValue, Symbol, index,
};

/// What an SBML id names.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Item {
    Compartment(usize),
    Species(usize),
    Parameter(usize),
    /// A species reference with an id, by its position in `Builder::refs`.
    SpeciesReference(usize),
    Reaction(usize),
    Function(usize),
    Event,
}

/// A species reference of a reaction.
struct Ref<'m> {
    reaction: usize,
    reference: &'m SpeciesReference,
    product: bool,
}

/// Where the rate of a state comes from.
#[derive(Debug, Clone, Copy)]
enum Source {
    /// The rate rule of this position in the list of rules.
    RateRule(usize),
    /// The reactions, for the species of this position.
    Reactions(usize),
}

/// What the math needs to know of a species.
#[derive(Debug, Clone, Copy)]
struct SpeciesInfo {
    symbol: Symbol,
    compartment: Symbol,
    compartment_index: usize,
    has_only_substance_units: bool,
    value: SpeciesValue,
}

/// A draw of an initial assignment: its id and, once its arguments are built, its distribution
/// and its arguments.
type DrawSite = (String, Option<(Distrib, Vec<Expr>)>);

struct Builder<'m> {
    m: &'m Sbml,
    items: HashMap<&'m str, Item>,
    refs: Vec<Ref<'m>>,
    /// The positions in `refs` of the references of each species, in their order.
    refs_of: HashMap<&'m str, Vec<usize>>,
    symbols: HashMap<&'m str, Symbol>,
    /// The position in the list of rules of the assignment rule of an id.
    assignment_rule: HashMap<&'m str, usize>,
    /// The position in the list of rules of the rate rule of an id.
    rate_rule: HashMap<&'m str, usize>,
    /// The unknowns matched to algebraic rules.
    algebraic: std::collections::HashSet<&'m str>,
    species: Vec<SpeciesInfo>,
    /// The ids of the states, in the order of `y`.
    state_ids: Vec<&'m str>,
    sources: Vec<Source>,
    reaction_rates: HashMap<usize, Expr>,
    state_rates: HashMap<usize, Expr>,
    /// The rates being built (reaction and state ids), to name a cycle through `rateOf`.
    busy: Vec<String>,
    /// The historical rateOf guard is needed only in models using both csymbols.
    delay_seen: bool,
    rate_of_seen: bool,
    /// The ids `rateOf` reads, each once, in the order of their first read.
    rate_of: Vec<String>,
    prehistory: bool,
    /// The math being built in which a draw is compiled, an initial assignment or an event
    /// assignment; `None` for every other math.
    drawing: Option<Drawing>,
    /// The draws of the initial assignments, in the order of their sites: the id and, once its
    /// arguments are built, the distribution and the arguments.
    draws: Vec<DrawSite>,
    /// The index in `p` of the first parameter of the draws, behind those of the model.
    first_draw: usize,
    /// The ids of the draws of the event assignments, in the order of their sites: the draw
    /// `k` is the parameter `first_event_draw + k`.
    event_draws: Vec<String>,
    /// The index in `p` of the first parameter of the draws of the event assignments, behind
    /// the ones of the initial assignments.
    first_event_draw: usize,
}

/// The math in which a draw is compiled.
struct Drawing {
    /// The id of the draws of the math without their number: the target of an initial
    /// assignment, `<event>__<variable>` of an event assignment.
    id: String,
    /// The number of the draws of the math so far.
    n: usize,
    /// Whether the math is an event assignment, whose draws are drawn anew at every
    /// evaluation; a draw of an initial assignment is drawn once.
    event: bool,
}

fn invalid(message: String) -> CompileError {
    CompileError::Invalid(message)
}

fn unsupported(feature: &str, element: &str) -> CompileError {
    CompileError::Unsupported {
        feature: feature.to_string(),
        element: element.to_string(),
    }
}

/// The name of an element in an error: its id, else its kind and position.
fn name(id: Option<&String>, kind: &str, position: usize, target: Option<&str>) -> String {
    match (id, target) {
        (Some(id), _) => id.clone(),
        (None, Some(t)) => format!("{kind} #{position} ({t})"),
        (None, None) => format!("{kind} #{position}"),
    }
}

fn rule_name(position: usize, rule: &Rule) -> String {
    match rule {
        Rule::Assignment { id, variable, .. } => {
            name(id.as_ref(), "assignmentRule", position, Some(variable))
        }
        Rule::Rate { id, variable, .. } => name(id.as_ref(), "rateRule", position, Some(variable)),
        Rule::Algebraic { id, .. } => name(id.as_ref(), "algebraicRule", position, None),
    }
}

fn event_name(position: usize, event: &SbmlEvent) -> String {
    name(event.id.as_ref(), "event", position, None)
}

/// The rules with math, by their position in the list of rules: libroadrunner ignores a rule
/// without math as if it were not there.
fn rules_with_math(m: &Sbml) -> impl Iterator<Item = (usize, &Rule)> {
    m.rules
        .iter()
        .enumerate()
        .filter(|(_, r)| r.math().is_some())
}

/// The initial assignments with math, by their position: libroadrunner ignores one without math.
fn initial_assignments_with_math(m: &Sbml) -> impl Iterator<Item = (usize, &InitialAssignment)> {
    m.initial_assignments
        .iter()
        .enumerate()
        .filter(|(_, a)| a.math.is_some())
}

/// The events with a trigger with math, by their position: libroadrunner ignores an event
/// without a trigger or whose trigger has no math, with everything in it.
fn events_with_trigger(m: &Sbml) -> impl Iterator<Item = (usize, &SbmlEvent, &Trigger, &Node)> {
    m.events.iter().enumerate().filter_map(|(k, e)| {
        let t = e.trigger.as_ref()?;
        Some((k, e, t, t.math.as_ref()?))
    })
}

/// A sum of terms as written, `0` without terms.
fn sum(mut terms: Vec<Expr>) -> Expr {
    match terms.len() {
        0 => Expr::Number(0.0),
        1 => terms.pop().expect("one term"),
        _ => Expr::apply(Op::Plus, terms),
    }
}

pub(crate) fn build(m: &Sbml) -> Result<Model, CompileError> {
    build_with_history(m, false)
}

fn build_with_history(m: &Sbml, prehistory: bool) -> Result<Model, CompileError> {
    if let Some(r) = m.reactions.iter().find(|r| r.fast) {
        return Err(unsupported("fast reaction", &r.id));
    }
    let mut b = Builder::new(m)?;
    b.prehistory = prehistory;
    b.classify()?;
    let (mut states, mut parameters) = b.entities();

    let mut rates = (0..b.sources.len())
        .map(|k| b.state_rate(k))
        .collect::<Result<Vec<_>, _>>()?;

    if !b.algebraic.is_empty() {
        for (position, rule) in rules_with_math(m) {
            if let Rule::Algebraic {
                math: Some(math), ..
            } = rule
            {
                let element = rule_name(position, rule);
                rates.push(expr::build(math, &mut b, &Scope::global(&element))?);
            }
        }
    }

    // the assignment rules, built once for both lists
    let mut rules = Vec::new();
    for (position, rule) in rules_with_math(m) {
        if let Rule::Assignment {
            variable,
            math: Some(math),
            ..
        } = rule
        {
            let element = rule_name(position, rule);
            let e = expr::build(math, &mut b, &Scope::global(&element))?;
            rules.push((b.symbols[variable.as_str()], e));
        }
    }
    // the initial values and assignments, and the hidden parameters of their draws
    b.first_draw = parameters.len();
    let mut initial_entries = b.initial_values()?;
    initial_entries.extend(b.initial_assignments()?);
    initial_entries.extend(b.draw_parameters(&mut parameters)?);
    let id_of = |s: Symbol| match s {
        Symbol::State(i) => states[i as usize].id.clone(),
        Symbol::Param(i) => parameters[i as usize].id.clone(),
        Symbol::Time => "time".to_string(),
        Symbol::Derivative(_) => unreachable!("no rule assigns a derivative"),
        Symbol::Common(_) => unreachable!("no rule assigns a common subexpression"),
        Symbol::Constant(_) => unreachable!("no rule assigns a constant of the optimizer"),
    };
    let rules_of = rules.clone();
    let assignment_rules = ordered(rules.clone(), id_of, "assignment rules")?;
    let mut entries = initial_entries;
    entries.extend(rules);
    let initial = ordered(entries, id_of, "initial assignments and assignment rules")?;

    b.first_event_draw = parameters.len();
    let events: Vec<Event> = events_with_trigger(m)
        .map(|(k, e, trigger, math)| b.event(k, e, trigger, math))
        .collect::<Result<_, _>>()?;
    b.event_draw_parameters(&mut parameters)?;
    let mut selections = b.selections()?;
    let stochastic = b.stochastic(&rules_of, &events)?;
    if b.delay_seen && b.rate_of_seen && !prehistory {
        return build_with_history(m, true);
    }
    // the units are derived from the maths once the build accepted them (their depth and the
    // size of their inlined function definitions), see `crate::units`
    let (units, unit_definitions) = crate::units::units_of(m);
    for e in states.iter_mut().chain(parameters.iter_mut()) {
        let id = match e.kind {
            EntityKind::Species {
                value: SpeciesValue::Concentration,
                ..
            } => format!("[{}]", e.id),
            EntityKind::SpeciesReference => continue,
            _ => e.id.clone(),
        };
        e.unit = units.get(&id).cloned();
    }
    for s in &mut selections {
        if s.kind != SelectionKind::SpeciesReference {
            s.unit = units.get(&s.id).cloned();
        }
    }
    Ok(Model {
        id: m.id.clone(),
        n_algebraic: index(b.algebraic.len()),
        states,
        parameters,
        assignment_rules,
        initial,
        rates,
        events,
        selections,
        rate_rules: rules_with_math(m)
            .filter_map(|(_, rule)| match rule {
                Rule::Rate { variable, .. } => Some(variable.clone()),
                _ => None,
            })
            .collect(),
        rate_of: b.rate_of,
        driven: Vec::new(),
        t_ref: None,
        time_unit: units.get("time").cloned(),
        units,
        unit_definitions,
        draws: b.draws.into_iter().map(|(id, _)| id).collect(),
        stochastic,
    })
}
