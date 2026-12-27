//! The stochastic simulation algorithm of Gillespie (direct method).
//!
//! A stochastic simulation ([`Method::Gillespie`](sbmlsim_abi::Method)) fires the reactions of
//! the model one at a time. The value of the kinetic law of a reaction is its propensity, the
//! expected number of its firings per unit of time, and the amounts of the species are numbers
//! of particles. In a state with the propensities `a_j` and their sum `a0` the time to the
//! next firing is exponentially distributed with the rate `a0`, and the reaction `j` fires
//! with the probability `a_j / a0`; its firing adds the stoichiometry of the reaction to the
//! amounts of its species ([`sbmlsim_abi::Stochastic`]).
//!
//! The state is constant between two firings, so a row of an output time holds the state
//! after the last firing before it. The simulation stops where something else happens: at a
//! change of the request, at the time of a pending execution of an event and at a time a
//! trigger compares the time with. The time to the next firing is drawn again after a stop
//! (the process has no memory, so the firing times keep their distribution).
//!
//! The events are the ones of a deterministic simulation ([`crate::events`]) with a state
//! which does not move between the stops ([`Events::freeze`]). A trigger can change at a
//! firing, at a change, at an execution of an event, and, when it reads the time, at the
//! values it compares the time with ([`sbmlsim_abi::StochasticTimeRoot`]): the triggers are
//! evaluated at each of them, at the time and right after it, which is the next number after
//! the time. Nothing is located by a search and no window makes an event early.
//!
//! After a firing only the kinetic laws of the reactions which read a state the firing
//! changed are evaluated again ([`sbmlsim_abi::StochasticReaction::reads`]), each by the
//! function of the model for one reaction (`model_propensity`); a model without the function
//! evaluates them all as selections. The propensities are the leaves of a binary tree of
//! sums: a node is the floating point sum of its two children, the root the sum of all
//! propensities, and a changed propensity updates the nodes above it. So a node is a function
//! of the leaves below it alone, the sum of a state does not depend on the firings which led
//! to it and does not drift, and the reaction which fires is found by a descent of the tree.
//! The tree is the same on every host: its shape is the number of the reactions.
//!
//! The firings are drawn from one stream of xoshiro256++ of the seed of the simulation, the
//! logarithm of a firing time is the one of `sbmlsim-mathlib`, and the propensities are the
//! values of the compiled model: a simulation gives the same bits on every host.
//!
//! With a system size `omega` ([`IntegratorSettings::system_size`](sbmlsim_abi::IntegratorSettings))
//! an amount `x` of the model stands for `omega * x` particles: the firings are counted in
//! particles ([`Scratch::particles`]), the state of the model is their number over `omega`,
//! and the firings come `omega` times as fast, since the propensity of a reaction is `omega`
//! times its kinetic law. The tree holds the kinetic laws themselves, so the reaction which
//! fires is drawn as without a system size, and the system size 1 gives the bits of a
//! simulation without one.
//!
//! A model with rules of rates or algebraic rules, delays, kinetic laws which read the time
//! or a trigger which reads the time other than by comparing it is refused, as are
//! sensitivities, local errors and steady states.

use std::collections::BTreeMap;
use std::ops::Range;

use sbmlsim_abi::draws::Stream;
use sbmlsim_abi::{
    EngineError, Method, ModelDescription, NegativePropensity, SimulationRequest, SimulationStats,
};

use crate::EventLimits;
use crate::changes::Changes;
use crate::events::{BeforeEvent, Events, Probe};
use crate::model::{ModelFns, ParameterScope};
use crate::segments::Recorder;

/// The flag of a stochastic simulation which fails: a propensity which is negative or not
/// finite, an amount which becomes negative or the limit of the firings.
pub const STOCHASTIC_FLAG: i32 = -1006;

/// The salt of the stream of the firings: the seed of a simulation also seeds the order of
/// simultaneous events and the draws of distrib, which the firings do not follow.
const SALT: u64 = 0x5353_415f_4669_7265;

/// A term of the change of a state, resolved: `factor * p[stoichiometry] * p[conversion]`.
struct Term {
    factor: f64,
    stoichiometry: Option<usize>,
    conversion: Option<usize>,
}

/// A reaction, resolved.
struct Reaction {
    /// The index of its propensity among the selections.
    selection: usize,
    /// Its entries of [`Reactions::states`].
    entries: Range<usize>,
    /// Its entries of [`Reactions::dependents`].
    dependents: Range<usize>,
    /// Whether a firing changes so many propensities that the tree is summed again as a
    /// whole instead of along their paths.
    rebuild: bool,
}

/// The reactions of a model resolved for one engine.
pub(crate) struct Reactions {
    ids: Vec<String>,
    reactions: Vec<Reaction>,
    /// The state of every entry.
    states: Vec<usize>,
    /// The terms of every entry.
    terms: Vec<Range<usize>>,
    all_terms: Vec<Term>,
    /// The reactions whose propensity a firing of a reaction changes: the ones which read a
    /// state it changes, ascending.
    dependents: Vec<usize>,
    /// Whether the model has the function of the kinetic law of one reaction; the kinetic
    /// laws are selections without it, all evaluated after every firing.
    compiled: bool,
    /// The leaves of the tree of the sums of the propensities: the power of two which holds
    /// the reactions.
    leaves: usize,
    /// The mask of the selections of the propensities.
    mask: Vec<u8>,
    /// The ids of the states, for the diagnostics.
    state_ids: Vec<String>,
    /// What a negative kinetic law does.
    negative: NegativePropensity,
    /// The system size: the particles of one unit of the amounts of the model, 1 without.
    omega: f64,
    /// Whether the model has events.
    events: bool,
    /// Per event, whether its trigger reads the time.
    timed: Vec<bool>,
    /// The root functions which compare the time with a value: the index of each and whether
    /// it is `c - time` (`time - c` without).
    time_roots: Vec<(usize, bool)>,
    /// Whether a firing may move a value the time is compared with.
    time_roots_follow_state: bool,
    /// The number of root functions of the model.
    n_roots: usize,
}

/// The workspace of the stochastic simulations of an engine.
#[derive(Default)]
pub(crate) struct Scratch {
    /// The selections of a model without the function of one kinetic law.
    selections: Vec<f64>,
    /// The tree of the sums of the propensities: the node `i` is the sum of the nodes `2 i`
    /// and `2 i + 1`, the node 1 the sum of all, and the leaf of the reaction `j`, its
    /// propensity (the absolute value of its kinetic law), is the node `leaves + j`.
    tree: Vec<f64>,
    /// Whether the kinetic law of every reaction is negative, so that it fires in reverse.
    reversed: Vec<bool>,
    /// The change of the state of every entry, in particles.
    coefficients: Vec<f64>,
    /// The number of particles of every state, which the firings change: the state of the
    /// model is `particles / omega`. Counting the particles keeps the amounts on their
    /// lattice: a whole number of particles stays one whatever the system size, where the sum
    /// of the steps `stoichiometry / omega` would drift off it and below zero.
    particles: Vec<f64>,
    /// The root functions of the model at the time 0.
    roots: Vec<f64>,
    /// The values the triggers compare the time with.
    thresholds: Vec<f64>,
    /// The state before the events of a stop, for its row.
    before: BeforeEvent,
}

fn refused(desc: &ModelDescription, what: &str) -> EngineError {
    EngineError::Unsupported(format!(
        "the method gillespie does not simulate model {} with {what}",
        desc.id
    ))
}

/// Refuses a system size which is not positive and finite.
pub(crate) fn check_system_size(system_size: Option<f64>) -> Result<(), EngineError> {
    match system_size {
        Some(omega) if !(omega > 0.0 && omega.is_finite()) => Err(EngineError::Request(format!(
            "settings.system_size {omega}: the system size of a stochastic simulation is \
             positive and finite"
        ))),
        _ => Ok(()),
    }
}

/// The reactions of the model for a request of the method of Gillespie, `None` for a
/// deterministic request; refuses the models and requests the method does not simulate.
pub(crate) fn prepare(
    desc: &ModelDescription,
    selections: &BTreeMap<String, usize>,
    n_selections: usize,
    req: &SimulationRequest,
) -> Result<Option<Reactions>, EngineError> {
    if req.settings.method != Method::Gillespie {
        return Ok(None);
    }
    for (given, what) in [
        (!req.sensitivities.is_empty(), "sensitivities"),
        (req.local_errors, "local errors"),
        (
            req.steady_state.is_some() || req.steady_state_after.is_some(),
            "a steady state",
        ),
        (req.root_guard.is_some(), "a root guard"),
        (req.before_events, "rows before events"),
    ] {
        if given {
            return Err(EngineError::Unsupported(format!(
                "the method gillespie does not compute {what}"
            )));
        }
    }
    let Some(stochastic) = &desc.stochastic else {
        return Err(EngineError::Unsupported(format!(
            "the method gillespie needs the reactions of model {}, which has none or was \
             compiled before sbmlsim-core 0.107.0: compile the model again",
            desc.id
        )));
    };
    if !stochastic.refused.is_empty() {
        return Err(refused(desc, &stochastic.refused.join(", ")));
    }
    for (given, what) in [
        (desc.n_algebraic > 0, "an algebraic rule"),
        (desc.n_delays > 0, "a delay of the math"),
        (!desc.driven.is_empty(), "a driven species"),
    ] {
        if given {
            return Err(refused(desc, what));
        }
    }
    let states: BTreeMap<&str, usize> = desc
        .states
        .iter()
        .enumerate()
        .map(|(i, e)| (e.id.as_str(), i))
        .collect();
    let parameters: BTreeMap<&str, usize> = desc
        .parameters
        .iter()
        .enumerate()
        .map(|(i, e)| (e.id.as_str(), i))
        .collect();
    let invalid = |what: &str, id: &str| {
        EngineError::Request(format!(
            "the stochastic reactions of model {} name the {what} {id}, which the model has not",
            desc.id
        ))
    };
    let parameter = |id: &Option<String>| -> Result<Option<usize>, EngineError> {
        id.as_ref()
            .map(|id| {
                parameters
                    .get(id.as_str())
                    .copied()
                    .ok_or_else(|| invalid("parameter", id))
            })
            .transpose()
    };
    let state = |id: &str| states.get(id).copied().ok_or_else(|| invalid("state", id));
    let n_roots = desc.n_roots as usize;
    let mut timed = vec![false; desc.events.len()];
    for &event in &stochastic.timed_events {
        *timed
            .get_mut(event as usize)
            .ok_or_else(|| invalid("event", &event.to_string()))? = true;
    }
    let mut time_roots = Vec::with_capacity(stochastic.time_roots.len());
    for root in &stochastic.time_roots {
        if root.root as usize >= n_roots {
            return Err(invalid("root function", &root.root.to_string()));
        }
        time_roots.push((root.root as usize, root.negated));
    }
    let mut resolved = Reactions {
        ids: Vec::with_capacity(stochastic.reactions.len()),
        reactions: Vec::with_capacity(stochastic.reactions.len()),
        states: Vec::new(),
        terms: Vec::new(),
        all_terms: Vec::new(),
        dependents: Vec::new(),
        compiled: stochastic.propensity,
        leaves: stochastic.reactions.len().next_power_of_two(),
        mask: vec![0; n_selections],
        state_ids: desc.states.iter().map(|e| e.id.clone()).collect(),
        negative: req.settings.negative_propensity,
        omega: req.settings.system_size.unwrap_or(1.0),
        events: !desc.events.is_empty(),
        timed,
        time_roots,
        time_roots_follow_state: stochastic.time_roots.iter().any(|root| root.state),
        n_roots,
    };
    // the reactions which read each state, ascending
    let mut readers = vec![Vec::new(); desc.states.len()];
    if resolved.compiled {
        for (j, reaction) in stochastic.reactions.iter().enumerate() {
            for id in &reaction.reads {
                readers[state(id)?].push(j);
            }
        }
    }
    // the nodes above a leaf
    let levels = resolved.leaves.trailing_zeros() as usize;
    for reaction in &stochastic.reactions {
        let selection = *selections
            .get(&reaction.id)
            .ok_or_else(|| invalid("reaction", &reaction.id))?;
        resolved.mask[selection] = 1;
        let first = resolved.states.len();
        let first_dependent = resolved.dependents.len();
        for change in &reaction.changes {
            let state = state(&change.state)?;
            let first_term = resolved.all_terms.len();
            for term in &change.terms {
                resolved.all_terms.push(Term {
                    factor: term.factor,
                    stoichiometry: parameter(&term.stoichiometry)?,
                    conversion: parameter(&term.conversion)?,
                });
            }
            resolved.states.push(state);
            resolved.terms.push(first_term..resolved.all_terms.len());
            resolved.dependents.extend(&readers[state]);
        }
        resolved.dependents[first_dependent..].sort_unstable();
        let mut last = None;
        let mut kept = first_dependent;
        for at in first_dependent..resolved.dependents.len() {
            let dependent = resolved.dependents[at];
            if last != Some(dependent) {
                resolved.dependents[kept] = dependent;
                kept += 1;
                last = Some(dependent);
            }
        }
        resolved.dependents.truncate(kept);
        resolved.ids.push(reaction.id.clone());
        resolved.reactions.push(Reaction {
            selection,
            entries: first..resolved.states.len(),
            dependents: first_dependent..resolved.dependents.len(),
            rebuild: (resolved.dependents.len() - first_dependent) * levels >= resolved.leaves,
        });
    }
    Ok(Some(resolved))
}

impl Reactions {
    /// The change of the state of every entry for the parameters `p`, in particles.
    fn coefficients(&self, p: &[f64], out: &mut Vec<f64>) {
        out.clear();
        out.extend(self.terms.iter().map(|terms| {
            self.all_terms[terms.clone()]
                .iter()
                .map(|term| {
                    term.factor
                        * term.stoichiometry.map_or(1.0, |i| p[i])
                        * term.conversion.map_or(1.0, |i| p[i])
                })
                .sum::<f64>()
        }));
    }
}

/// The number of particles of the amount `x` of the system size `omega`: `omega * x`, as the
/// whole number next to it when the two differ by the rounding of the product alone (0.07 of
/// the system size 100 is 7 particles, not 7.000000000000001). The system size 1 converts
/// nothing and rounds nothing.
fn particles_of(x: f64, omega: f64) -> f64 {
    if omega == 1.0 {
        return x;
    }
    let n = x * omega;
    let whole = n.round();
    if (n - whole).abs() <= 4.0 * f64::EPSILON * n.abs() {
        whole
    } else {
        n
    }
}

fn failed(time: f64, message: String) -> EngineError {
    EngineError::Integration {
        flag: STOCHASTIC_FLAG,
        time,
        message,
    }
}

/// A uniform number of the open interval (0, 1): the upper 52 bits `k` of a draw as
/// `(k + 0.5) 2^-52`.
fn open_unit(stream: &mut Stream) -> f64 {
    ((stream.next_u64() >> 12) as f64 + 0.5) * (1.0 / (1u64 << 52) as f64)
}

/// What a stochastic simulation runs: the model, its reactions and the request.
pub(crate) struct Setup<'a> {
    pub model: &'a dyn ModelFns,
    pub desc: &'a ModelDescription,
    pub reactions: &'a Reactions,
    /// The seed of the simulation: of the firings and of the order of simultaneous events.
    pub seed: u64,
    /// The most firings.
    pub limit: Option<u64>,
    pub start: f64,
    pub end: f64,
    /// The output times, `None` for a row per firing.
    pub times: Option<&'a [f64]>,
    pub changes: &'a Changes,
    pub event_limits: EventLimits,
}

/// The firings between two checks of the error of the model: a model which failed gives no
/// propensity, so the check is of the model code alone and not of the simulation.
const CHECK_EVERY: u64 = 256;

/// The simulation of one run: its propensities and its stream.
struct Run<'a> {
    model: &'a dyn ModelFns,
    reactions: &'a Reactions,
    scratch: &'a mut Scratch,
    stream: Stream,
    firings: u64,
    limit: Option<u64>,
}

impl Run<'_> {
    /// The kinetic law `a` of the reaction `j` as its propensity, the leaf of the tree.
    #[inline]
    fn read(&mut self, j: usize, a: f64, t: f64) -> Result<(), EngineError> {
        let leaf = self.reactions.leaves + j;
        // a NaN is neither
        if a >= 0.0 && a.is_finite() {
            self.scratch.tree[leaf] = a;
            self.scratch.reversed[j] = false;
            return Ok(());
        }
        if a < 0.0 && a.is_finite() && self.reactions.negative == NegativePropensity::Reverse {
            self.scratch.tree[leaf] = -a;
            self.scratch.reversed[j] = true;
            return Ok(());
        }
        Err(self.unusable(j, a, t))
    }

    /// The error of the kinetic law `a` of the reaction `j`, which is no propensity; the
    /// error of the model when it failed.
    #[cold]
    fn unusable(&self, j: usize, a: f64, t: f64) -> EngineError {
        if let Err(error) = self.model.check_error() {
            return error;
        }
        let id = &self.reactions.ids[j];
        let why = if a < 0.0 {
            "the kinetic law of a stochastic simulation is not negative (split a reversible \
             reaction into its two directions, or fire a net rate in reverse with the setting \
             negative_propensity)"
        } else {
            "the kinetic law of a stochastic simulation is finite"
        };
        failed(
            t,
            format!("the propensity of the reaction {id} is {a}: {why}"),
        )
    }

    /// Sums the tree from its leaves.
    fn sum(&mut self) {
        let tree = &mut self.scratch.tree;
        for i in (1..self.reactions.leaves).rev() {
            tree[i] = tree[2 * i] + tree[2 * i + 1];
        }
    }

    /// The sum of the propensities.
    #[inline]
    fn total(&self) -> f64 {
        self.scratch.tree[1]
    }

    /// Evaluates every propensity at the time `t` and sums them.
    fn propensities(&mut self, t: f64, y: &[f64], p: &[f64]) -> Result<(), EngineError> {
        let reactions = self.reactions;
        let n = reactions.reactions.len();
        if reactions.compiled {
            for j in 0..n {
                let a = self.model.propensity(j as u32, t, y, p);
                self.read(j, a, t)?;
            }
        } else {
            self.model
                .selections(t, y, p, &reactions.mask, &mut self.scratch.selections);
            for j in 0..n {
                let a = self.scratch.selections[reactions.reactions[j].selection];
                self.read(j, a, t)?;
            }
        }
        self.model.check_error()?;
        self.sum();
        Ok(())
    }

    /// Evaluates the propensities which the firing of the reaction `fired` changed, at the
    /// time `t`, and the sums above them.
    #[inline]
    fn update(&mut self, fired: usize, t: f64, y: &[f64], p: &[f64]) -> Result<(), EngineError> {
        let reactions = self.reactions;
        if !reactions.compiled {
            return self.propensities(t, y, p);
        }
        let reaction = &reactions.reactions[fired];
        let dependents = &reactions.dependents[reaction.dependents.clone()];
        for &j in dependents {
            let a = self.model.propensity(j as u32, t, y, p);
            self.read(j, a, t)?;
        }
        if reaction.rebuild {
            self.sum();
        } else {
            let tree = &mut self.scratch.tree;
            for &j in dependents {
                let mut i = (reactions.leaves + j) / 2;
                while i > 0 {
                    tree[i] = tree[2 * i] + tree[2 * i + 1];
                    i /= 2;
                }
            }
        }
        if self.firings.is_multiple_of(CHECK_EVERY) {
            self.model.check_error()?;
        }
        Ok(())
    }

    /// The time of the next firing after `t`, infinite when no reaction can fire. The sum of
    /// the propensities is the one of the kinetic laws times the system size.
    #[inline]
    fn next(&mut self, t: f64) -> Result<f64, EngineError> {
        let a0 = self.total() * self.reactions.omega;
        if a0 > 0.0 && a0 < f64::INFINITY {
            Ok(t - sbmlsim_mathlib::arm::log(open_unit(&mut self.stream)) / a0)
        } else if a0 > 0.0 {
            Err(self.unbounded(t))
        } else {
            Ok(f64::INFINITY)
        }
    }

    /// The error of a sum of the propensities which is not finite: the time would not move.
    #[cold]
    fn unbounded(&self, t: f64) -> EngineError {
        failed(
            t,
            format!(
                "the sum of the propensities is not finite: the kinetic laws sum to {} and the \
                 system size is {}",
                self.total(),
                self.reactions.omega
            ),
        )
    }

    /// The numbers of particles of the amounts `y` which are not the amounts of the
    /// particles: at the start, and where a change of the request or an event set an amount.
    /// An amount the firings left alone keeps its particles, to the bit.
    fn count(&mut self, t: f64, y: &[f64]) -> Result<(), EngineError> {
        let omega = self.reactions.omega;
        for (i, (n, &x)) in self.scratch.particles.iter_mut().zip(y).enumerate() {
            if (*n / omega).to_bits() != x.to_bits() {
                *n = particles_of(x, omega);
                if x.is_finite() && !n.is_finite() {
                    return Err(failed(
                        t,
                        format!(
                            "the amount {x} of {} is no finite number of particles of the \
                             system size {omega}",
                            self.reactions.state_ids[i]
                        ),
                    ));
                }
            }
        }
        Ok(())
    }

    /// Fires one reaction at the time `t`, drawn with the propensities of the tree, and gives
    /// its index.
    fn fire(&mut self, t: f64, y: &mut [f64]) -> Result<usize, EngineError> {
        if self.limit.is_some_and(|limit| self.firings >= limit) {
            return Err(failed(
                t,
                format!(
                    "the simulation reached its {} firings (maximum_num_firings)",
                    self.firings
                ),
            ));
        }
        // the descent of the tree: into the left child when the target is below its sum,
        // else into the right one with the target less that sum. A child without a sum is
        // never entered, so the rounding of the sums ends at a reaction which can fire.
        let leaves = self.reactions.leaves;
        let tree = &self.scratch.tree;
        let mut target = self.stream.uniform() * tree[1];
        let mut i = 1;
        while i < leaves {
            let (left, right) = (tree[2 * i], tree[2 * i + 1]);
            // without a branch, which a uniform number would mispredict at every level
            let down = (target < left && left > 0.0) || right <= 0.0;
            target -= if down { 0.0 } else { left };
            i = 2 * i + usize::from(!down);
        }
        let j = i - leaves;
        let reversed = self.scratch.reversed[j];
        let omega = self.reactions.omega;
        for entry in self.reactions.reactions[j].entries.clone() {
            let state = self.reactions.states[entry];
            let change = if reversed {
                -self.scratch.coefficients[entry]
            } else {
                self.scratch.coefficients[entry]
            };
            // in particles: whole numbers of them add without an error
            let before = self.scratch.particles[state];
            let mut after = before + change;
            if after < 0.0 {
                // the rounding of a number of particles which is no whole number is no
                // negative amount
                if after < -4.0 * f64::EPSILON * (before.abs() + change.abs()) {
                    return Err(self.negative(j, state, reversed, before, after, t));
                }
                after = 0.0;
            }
            self.scratch.particles[state] = after;
            y[state] = after / omega;
        }
        self.firings += 1;
        Ok(j)
    }

    /// The error of a firing of the reaction `j` which takes the particles of `state` from
    /// `before` to `after` below zero, with the amounts in the units of the model.
    #[cold]
    fn negative(
        &self,
        j: usize,
        state: usize,
        reversed: bool,
        before: f64,
        after: f64,
        t: f64,
    ) -> EngineError {
        let omega = self.reactions.omega;
        let direction = if reversed { " in reverse" } else { "" };
        let particles = if omega == 1.0 {
            String::new()
        } else {
            format!(" ({before} to {after} particles of the system size {omega})")
        };
        // a law which vanishes with its reactant still fires on a part of a particle
        let why = if before > 0.0 && before != before.round() {
            "the amount is no whole number of particles, and the firing takes more of them \
             than there are"
        } else {
            "its kinetic law does not vanish with its reactant"
        };
        failed(
            t,
            format!(
                "the reaction {}{direction} takes the amount of {} from {} to {}{particles}: \
                 {why}",
                self.reactions.ids[j],
                self.reactions.state_ids[state],
                before / omega,
                after / omega
            ),
        )
    }

    /// The values the triggers compare the time with, for the state `y` and the parameters
    /// `p`: a root function `time - c` is `-c` at the time 0 and `c - time` is `c`, to the bit.
    fn thresholds(&mut self, y: &[f64], p: &[f64]) -> Result<(), EngineError> {
        self.model.roots(0.0, y, p, &mut self.scratch.roots);
        self.model.check_error()?;
        self.scratch.thresholds.clear();
        for &(root, negated) in &self.reactions.time_roots {
            let g = self.scratch.roots[root];
            self.scratch.thresholds.push(if negated { g } else { -g });
        }
        Ok(())
    }
}

/// The rows of the output.
struct Rows<'r, 'a> {
    recorder: &'r mut Recorder<'a>,
    /// The output times, `None` for a row per firing.
    times: Option<&'r [f64]>,
    /// The next output time.
    next: usize,
    /// The next output time itself, infinite when none is left or the rows are of the
    /// firings.
    pending: f64,
    /// The time of the last row.
    last: f64,
}

impl Rows<'_, '_> {
    fn row(&mut self, t: f64, y: &[f64], p: &[f64]) -> Result<(), EngineError> {
        self.last = t;
        self.recorder.row(t, y, p)
    }

    /// The rows of the output times before `t`, and at `t` with `at`.
    #[inline]
    fn until(&mut self, t: f64, at: bool, y: &[f64], p: &[f64]) -> Result<(), EngineError> {
        // most firings are before the next output time
        if self.pending < t || (at && self.pending == t) {
            self.write(t, at, y, p)
        } else {
            Ok(())
        }
    }

    /// [`Rows::until`] with a row to write.
    fn write(&mut self, t: f64, at: bool, y: &[f64], p: &[f64]) -> Result<(), EngineError> {
        let Some(times) = self.times else {
            return Ok(());
        };
        while self.next < times.len() && (times[self.next] < t || (at && times[self.next] == t)) {
            self.recorder.row(times[self.next], y, p)?;
            self.next += 1;
        }
        self.pending = times.get(self.next).copied().unwrap_or(f64::INFINITY);
        Ok(())
    }

    /// Whether the output times are all written: nothing after the last one is seen.
    fn done(&self) -> bool {
        self.times.is_some_and(|times| self.next == times.len())
    }
}

/// Simulates the model stochastically from the start with the state `y` and the parameters
/// `p` to the end, with the changes and the events at their times, and records its output:
/// the rows of the output times, or without them one row at the start, after every firing and
/// at the end, and two rows at a change and at a stop at which events execute, the state
/// before and after them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn simulate(
    setup: &Setup<'_>,
    scratch: &mut Scratch,
    events: &mut crate::events::Scratch,
    y: &mut [f64],
    p: &mut [f64],
    recorder: &mut Recorder<'_>,
    stats: &mut SimulationStats,
) -> Result<(), EngineError> {
    let reactions = setup.reactions;
    let n = reactions.reactions.len();
    scratch.selections.clear();
    scratch.selections.resize(reactions.mask.len(), 0.0);
    scratch.tree.clear();
    scratch.tree.resize(2 * reactions.leaves, 0.0);
    scratch.reversed.clear();
    scratch.reversed.resize(n, false);
    scratch.roots.clear();
    scratch.roots.resize(reactions.n_roots, 0.0);
    // no amount is the one of these particles, so the first count takes them all
    scratch.particles.clear();
    scratch.particles.resize(y.len(), f64::NAN);
    let mut before = std::mem::take(&mut scratch.before);
    let mut run = Run {
        model: setup.model,
        reactions,
        scratch,
        stream: Stream::new(setup.seed ^ SALT),
        firings: 0,
        limit: setup.limit,
    };
    let mut events = reactions.events.then(|| {
        let mut events = Events::<false>::with_scratch(
            setup.model,
            setup.desc,
            setup.seed,
            setup.start,
            setup.end,
            setup.event_limits,
            events,
        );
        events.freeze(&reactions.timed);
        events
    });
    let mut rows = Rows {
        recorder,
        times: setup.times,
        next: 0,
        pending: setup
            .times
            .and_then(|times| times.first().copied())
            .unwrap_or(f64::INFINITY),
        last: f64::NAN,
    };
    let outcome = segments(
        setup,
        &mut run,
        events.as_mut(),
        &mut rows,
        &mut before,
        y,
        p,
    );
    stats.steps = run.firings;
    run.scratch.before = before;
    outcome?;
    // the firings between two checks of the model
    setup.model.check_error()
}

/// The loop of [`simulate`].
fn segments(
    setup: &Setup<'_>,
    run: &mut Run<'_>,
    mut events: Option<&mut Events<'_, false>>,
    rows: &mut Rows<'_, '_>,
    before: &mut BeforeEvent,
    y: &mut [f64],
    p: &mut [f64],
) -> Result<(), EngineError> {
    let (model, reactions, changes) = (setup.model, setup.reactions, setup.changes);
    let steps = setup.times.is_none();
    // the time after which nothing is seen: at it the rows hold the state after every event
    let last = match setup.times {
        Some(times) => times.last().copied().unwrap_or(f64::NEG_INFINITY),
        None => setup.end,
    };
    // the round of the triggers right after a time, which only a trigger of the time needs
    let timed = reactions.timed.contains(&true);
    // the parameters stay between two changes but for the events, which the model applies
    let mut scope = ParameterScope::new(model, p);

    // the start: the events at the start are part of the initial state; a change at the start
    // is applied after them, and the events it triggers execute with it
    let mut t = setup.start;
    if let Some(events) = events.as_deref_mut() {
        events.execute_at(t, y, p, Probe::Exact)?;
    }
    let mut k = 0;
    if changes.time(0) == Some(t) {
        drop(scope);
        changes.apply(0, model, y, p)?;
        scope = ParameterScope::new(model, p);
        if let Some(events) = events.as_deref_mut() {
            events.execute_at(t, y, p, Probe::Change)?;
        }
        k = 1;
    }
    after(events.as_deref_mut(), rows, t, t >= last, y, p)?;

    // whether the parameters or the state changed otherwise than by the firing `fired`
    let mut changed = true;
    let mut fired = None;
    // the next change and the next stop which is no firing: a change, a pending execution of
    // an event, or a value a trigger compares the time with
    let mut change = f64::INFINITY;
    let mut stop = f64::INFINITY;
    loop {
        if changed {
            run.count(t, y)?;
            reactions.coefficients(p, &mut run.scratch.coefficients);
            run.propensities(t, y, p)?;
            if !reactions.time_roots.is_empty() {
                run.thresholds(y, p)?;
            }
        } else if let Some(fired) = fired {
            run.update(fired, t, y, p)?;
            if reactions.time_roots_follow_state {
                run.thresholds(y, p)?;
            }
        }
        // without events the stop is the next change, which stays between two changes
        if changed || events.is_some() {
            change = changes.time(k).unwrap_or(f64::INFINITY);
            stop = change;
            if let Some(events) = events.as_deref() {
                stop = stop.min(events.next_time().unwrap_or(f64::INFINITY));
            }
            for &threshold in &run.scratch.thresholds {
                if threshold > t {
                    stop = stop.min(threshold);
                }
            }
        }
        changed = false;
        fired = None;
        let fire = run.next(t)?;
        rows.until(fire.min(stop), false, y, p)?;
        if rows.done() {
            return Ok(());
        }
        if stop <= fire && (!steps || stop <= setup.end) {
            // a pending execution is never behind the time
            t = stop.max(t);
            if stop == change {
                // the state before the change, the change, the events it triggers, the
                // state after them, and the executions which were pending at its time
                if steps {
                    rows.row(t, y, p)?;
                } else if setup.times.is_some_and(|times| times[rows.next] == t) {
                    rows.recorder.row(t, y, p)?;
                }
                drop(scope);
                changes.apply(k, model, y, p)?;
                scope = ParameterScope::new(model, p);
                k += 1;
                if let Some(events) = events.as_deref_mut() {
                    events.execute_at(t, y, p, Probe::Change)?;
                }
                after(events.as_deref_mut(), rows, t, t >= last, y, p)?;
                changed = true;
            } else if let Some(events) = events.as_deref_mut() {
                changed = stopped(events, rows, before, t, t >= last, timed, false, y, p)?;
            }
            continue;
        }
        if steps && fire >= setup.end {
            if rows.last != setup.end {
                rows.row(setup.end, y, p)?;
            }
            return Ok(());
        }
        t = fire;
        fired = Some(run.fire(t, y)?);
        match events.as_deref_mut() {
            Some(events) => {
                changed = stopped(events, rows, before, t, t >= last, timed, true, y, p)?;
            }
            None if steps => rows.row(t, y, p)?,
            None => {}
        }
    }
}

/// The rows of the state after a change or the events of the start at the time `t`, and the
/// events right after it: the executions which were pending at `t`, which wait for this
/// round ([`Probe::Change`]), and the strict comparisons of the time at their threshold. At
/// the end the rows hold the state after them.
fn after(
    events: Option<&mut Events<'_, false>>,
    rows: &mut Rows<'_, '_>,
    t: f64,
    at_end: bool,
    y: &mut [f64],
    p: &mut [f64],
) -> Result<(), EngineError> {
    let Some(events) = events else {
        if rows.times.is_none() {
            rows.row(t, y, p)?;
        }
        return rows.until(t, true, y, p);
    };
    if rows.times.is_none() {
        rows.row(t, y, p)?;
        if events.execute_at(t, y, p, Probe::After)? {
            rows.row(t, y, p)?;
        }
    } else if at_end {
        events.execute_at(t, y, p, Probe::After)?;
        rows.until(t, true, y, p)?;
    } else {
        rows.until(t, true, y, p)?;
        events.execute_at(t, y, p, Probe::After)?;
    }
    Ok(())
}

/// The events of a stop at the time `t`, after a firing (`fired`) or at the time of a pending
/// execution or of a trigger: the triggers at `t`, then right after it for a model with a
/// trigger of the time (`timed`). An output time at `t` holds the state between the two, as
/// in a deterministic simulation, and the state after both at the end. Returns whether an
/// event executed.
#[allow(clippy::too_many_arguments)]
fn stopped(
    events: &mut Events<'_, false>,
    rows: &mut Rows<'_, '_>,
    before: &mut BeforeEvent,
    t: f64,
    at_end: bool,
    timed: bool,
    fired: bool,
    y: &mut [f64],
    p: &mut [f64],
) -> Result<bool, EngineError> {
    let probe = timed.then_some(Probe::After);
    if rows.times.is_none() {
        // the state after the firing, then the one after the events; at a stop which is no
        // firing the state before the events and the one after them
        if fired {
            rows.row(t, y, p)?;
        }
        let executed = events.execute_stop(t, y, p, probe, Some(before))?;
        if executed {
            if !fired {
                rows.row(t, &before.y, &before.p)?;
            }
            rows.row(t, y, p)?;
        }
        return Ok(executed);
    }
    let mut executed = events.execute_at(t, y, p, Probe::Exact)?;
    if at_end {
        if let Some(probe) = probe {
            executed |= events.execute_at(t, y, p, probe)?;
        }
        rows.until(t, true, y, p)?;
    } else {
        rows.until(t, true, y, p)?;
        if let Some(probe) = probe {
            executed |= events.execute_at(t, y, p, probe)?;
        }
    }
    Ok(executed)
}

#[cfg(test)]
mod tests {
    use super::particles_of;

    #[test]
    fn the_particles_of_an_amount_are_whole_within_the_rounding_of_the_product() {
        // the product alone is no whole number
        assert_ne!(0.07 * 100.0, 7.0);
        assert_eq!(particles_of(0.07, 100.0), 7.0);
        assert_eq!(particles_of(1e-8, 1e10), 100.0);
        assert_eq!(particles_of(0.0, 5.0), 0.0);
        // a part of a particle stays one
        assert_eq!(particles_of(0.005, 100.0), 0.5);
        assert_eq!(particles_of(0.4, 3.0), 0.4 * 3.0);
        assert_eq!(particles_of(1e-8, 1e6), 0.01);
        // the system size 1 rounds nothing
        assert_eq!(particles_of(7.000000000000001, 1.0), 7.000000000000001);
        assert_ne!(particles_of(7.000000000000001, 2.0), 14.000000000000002);
        // the amount of a number of particles is counted as that number
        for omega in [0.3, 3.0, 7.0, 10.0, 100.0, 1e3, 6.022e14, 1e10] {
            for n in (0..2000u64).chain([123_456_789, 1 << 40]) {
                let n = n as f64;
                assert_eq!(particles_of(n / omega, omega), n, "{n} of {omega}");
            }
        }
    }
}
