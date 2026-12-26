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
//! after the last firing before it. A change of the request ends a segment as in a
//! deterministic simulation: the time to the next firing is drawn again after it (the
//! process has no memory, so the firing times keep their distribution).
//!
//! The firings are drawn from one stream of xoshiro256++ of the seed of the simulation, the
//! logarithm of a firing time is the one of `sbmlsim-mathlib`, and the propensities are the
//! values of the compiled model: a simulation gives the same bits on every host.
//!
//! A model with events, rules of rates or algebraic rules, delays or kinetic laws which read
//! the time is refused, as are sensitivities, local errors and steady states.

use std::collections::BTreeMap;

use sbmlsim_abi::draws::Stream;
use sbmlsim_abi::{EngineError, Method, ModelDescription, SimulationRequest, SimulationStats};

use crate::changes::Changes;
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

/// A reaction, resolved: the index of its propensity among the selections and its entries of
/// [`Reactions::states`].
struct Reaction {
    selection: usize,
    entries: std::ops::Range<usize>,
}

/// The reactions of a model resolved for one engine.
pub(crate) struct Reactions {
    ids: Vec<String>,
    reactions: Vec<Reaction>,
    /// The state of every entry.
    states: Vec<usize>,
    /// The terms of every entry.
    terms: Vec<std::ops::Range<usize>>,
    all_terms: Vec<Term>,
    /// The mask of the selections of the propensities.
    mask: Vec<u8>,
    /// The ids of the states, for the diagnostics.
    state_ids: Vec<String>,
}

/// The workspace of the stochastic simulations of an engine.
#[derive(Default)]
pub(crate) struct Scratch {
    /// The selections of the model, of which the propensities are read.
    selections: Vec<f64>,
    /// The change of the state of every entry.
    coefficients: Vec<f64>,
}

fn refused(desc: &ModelDescription, what: &str) -> EngineError {
    EngineError::Unsupported(format!(
        "the method gillespie does not simulate model {} with {what}",
        desc.id
    ))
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
        (!desc.events.is_empty(), "events"),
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
    let mut resolved = Reactions {
        ids: Vec::with_capacity(stochastic.reactions.len()),
        reactions: Vec::with_capacity(stochastic.reactions.len()),
        states: Vec::new(),
        terms: Vec::new(),
        all_terms: Vec::new(),
        mask: vec![0; n_selections],
        state_ids: desc.states.iter().map(|e| e.id.clone()).collect(),
    };
    for reaction in &stochastic.reactions {
        let selection = *selections
            .get(&reaction.id)
            .ok_or_else(|| invalid("reaction", &reaction.id))?;
        resolved.mask[selection] = 1;
        let first = resolved.states.len();
        for change in &reaction.changes {
            let state = *states
                .get(change.state.as_str())
                .ok_or_else(|| invalid("state", &change.state))?;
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
        }
        resolved.ids.push(reaction.id.clone());
        resolved.reactions.push(Reaction {
            selection,
            entries: first..resolved.states.len(),
        });
    }
    Ok(Some(resolved))
}

impl Reactions {
    /// The change of the state of every entry for the parameters `p`.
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

/// The simulation of one run: its state and its stream.
struct Run<'a> {
    model: &'a dyn ModelFns,
    reactions: &'a Reactions,
    scratch: &'a mut Scratch,
    stream: Stream,
    firings: u64,
    limit: Option<u64>,
}

impl Run<'_> {
    /// The sum of the propensities at the time `t`, which `scratch.selections` holds.
    fn propensities(&mut self, t: f64, y: &[f64], p: &[f64]) -> Result<f64, EngineError> {
        let selections = &mut self.scratch.selections;
        self.model
            .selections(t, y, p, &self.reactions.mask, selections);
        self.model.check_error()?;
        let mut sum = 0.0;
        for (reaction, id) in self.reactions.reactions.iter().zip(&self.reactions.ids) {
            let a = selections[reaction.selection];
            // also a NaN
            if !(a >= 0.0 && a.is_finite()) {
                return Err(failed(
                    t,
                    format!(
                        "the propensity of the reaction {id} is {a}: the kinetic law of a \
                         stochastic simulation is not negative (split a reversible reaction \
                         into its two directions)"
                    ),
                ));
            }
            sum += a;
        }
        Ok(sum)
    }

    /// The time of the next firing after `t` for the sum of the propensities `a0`, infinite
    /// when no reaction can fire.
    fn next(&mut self, t: f64, a0: f64) -> f64 {
        if a0 > 0.0 {
            t - sbmlsim_mathlib::arm::log(open_unit(&mut self.stream)) / a0
        } else {
            f64::INFINITY
        }
    }

    /// Fires one reaction at the time `t`, drawn with the propensities of the last call of
    /// [`Run::propensities`] and their sum `a0`.
    fn fire(&mut self, t: f64, a0: f64, y: &mut [f64]) -> Result<(), EngineError> {
        if self.limit.is_some_and(|limit| self.firings >= limit) {
            return Err(failed(
                t,
                format!(
                    "the simulation reached its {} firings (maximum_num_firings)",
                    self.firings
                ),
            ));
        }
        let target = self.stream.uniform() * a0;
        let mut cumulative = 0.0;
        let mut fired = None;
        for (j, reaction) in self.reactions.reactions.iter().enumerate() {
            let a = self.scratch.selections[reaction.selection];
            if a > 0.0 {
                // the last reaction which can fire takes the rounding of the sum
                fired = Some(j);
                cumulative += a;
                if target < cumulative {
                    break;
                }
            }
        }
        let j = fired.expect("a positive sum of the propensities");
        for entry in self.reactions.reactions[j].entries.clone() {
            let state = self.reactions.states[entry];
            let change = self.scratch.coefficients[entry];
            let before = y[state];
            let mut after = before + change;
            if after < 0.0 {
                // the rounding of an amount which is no whole number is no negative amount
                if after < -4.0 * f64::EPSILON * (before.abs() + change.abs()) {
                    return Err(failed(
                        t,
                        format!(
                            "the reaction {} takes the amount of {} from {before} to {after}: \
                             its kinetic law does not vanish with its reactant",
                            self.reactions.ids[j], self.reactions.state_ids[state]
                        ),
                    ));
                }
                after = 0.0;
            }
            y[state] = after;
        }
        self.firings += 1;
        Ok(())
    }
}

/// Simulates the model stochastically from `start` with the state `y` and the parameters `p`
/// to `end`, with the changes at their times, and records its output: the rows of `times`,
/// or one row per firing (and at the start, the changes and the end) without.
#[allow(clippy::too_many_arguments)]
pub(crate) fn simulate(
    model: &dyn ModelFns,
    reactions: &Reactions,
    scratch: &mut Scratch,
    seed: u64,
    limit: Option<u64>,
    start: f64,
    end: f64,
    times: Option<&[f64]>,
    changes: &Changes,
    y: &mut [f64],
    p: &mut [f64],
    recorder: &mut Recorder<'_>,
    stats: &mut SimulationStats,
) -> Result<(), EngineError> {
    scratch.selections.clear();
    scratch.selections.resize(reactions.mask.len(), 0.0);
    let mut run = Run {
        model,
        reactions,
        scratch,
        stream: Stream::new(seed ^ SALT),
        firings: 0,
        limit,
    };
    let mut k = 0;
    if changes.time(0) == Some(start) {
        changes.apply(0, model, y, p)?;
        k = 1;
    }
    let mut t = start;
    let mut next = 0;
    if times.is_none() {
        recorder.row(start, y, p)?;
    }
    let outcome = loop {
        // the segment to the next change, in which the parameters stay
        let change = changes.time(k);
        let stop = change.unwrap_or(f64::INFINITY);
        run.reactions.coefficients(p, &mut run.scratch.coefficients);
        let segment = (|| {
            let _parameters = ParameterScope::new(model, p);
            loop {
                let a0 = run.propensities(t, y, p)?;
                let fire = run.next(t, a0);
                if let Some(times) = times {
                    while next < times.len() && times[next] < stop && times[next] < fire {
                        recorder.row(times[next], y, p)?;
                        next += 1;
                    }
                    // nothing after the last output time is seen
                    if next == times.len() {
                        return Ok(true);
                    }
                } else if fire >= stop.min(end) {
                    if change.is_none() {
                        if end != start {
                            recorder.row(end, y, p)?;
                        }
                        return Ok(true);
                    }
                    // the state before the change, the one after it starts the next segment
                    recorder.row(stop, y, p)?;
                    return Ok(false);
                }
                if fire >= stop {
                    // the state before the change at an output time; the rows of the state
                    // after it are the ones of the next segment
                    if times.is_some_and(|times| times[next] == stop) {
                        recorder.row(stop, y, p)?;
                    }
                    return Ok(false);
                }
                t = fire;
                run.fire(t, a0, y)?;
                if times.is_none() {
                    recorder.row(t, y, p)?;
                }
            }
        })();
        match segment {
            Ok(true) => break Ok(()),
            Ok(false) => {}
            Err(error) => break Err(error),
        }
        t = stop;
        if let Err(error) = changes.apply(k, model, y, p) {
            break Err(error);
        }
        k += 1;
        if times.is_none()
            && let Err(error) = recorder.row(t, y, p)
        {
            break Err(error);
        }
    };
    stats.steps = run.firings;
    outcome
}
