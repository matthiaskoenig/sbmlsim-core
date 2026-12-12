//! The steady state before a simulation, as sbmlsim's `SteadyState` (`simulation/definition.py`)
//! and its executor (`simulator/executor.py` `steady_state`).
//!
//! The model is initialized once, with the pre-initialization values of the request and of the
//! steady state together, and integrated from the time [`STEADY_STATE_FROM`] (0, whatever the
//! start of the simulation, as sbmlsim integrates it from the time 0 of roadrunner: its
//! `steady_state(model, plan)` has `start=0.0`; probed with a rate which reads `time`, the
//! steady state of a simulation from -1000 is the one integrated from 0) over horizons which
//! grow by a factor of ten (1, 10, 100, ... time units, the last one cut at `max_time`), CVODE
//! started again at the
//! beginning of every horizon and stopped exactly at its end. After every horizon the rates of
//! the states (`model_rhs` at the end of the horizon) are compared with the criterion
//! `|dx/dt| <= absolute_tolerance + relative_tolerance * |x|`, every state in the quantity it
//! stores; the first horizon at whose end every state satisfies it is the steady state. A model
//! which does not satisfy it after `max_time` is [`EngineError::Integration`] with the flag
//! [`STEADY_STATE_FLAG`]; a rate which is NaN never satisfies it.
//!
//! The events are active: the events at the time 0 (the initialization) execute first, the
//! triggers are located and the events execute as in a simulation (`events`), the end of a
//! horizon is a stop like an output time, so an event whose trigger becomes true at the end of a
//! horizon executes once; CVODE starts again at the zero of a root function of a discontinuity
//! of the math, as in an output of times (`roots`: every horizon an interval of libroadrunner's
//! count of roots and of the budget of steps). The simulation then starts at its start from the state at the
//! steady state, with the triggers as they were at its end (an event whose trigger is false at
//! the end of the steady state and true at the start executes at the start) and every pending
//! execution with the time it had left (sbmlsim's roadrunner keeps such an execution at the time
//! of its clock; this engine moves it with the simulation).

use sbmlsim_abi::{IntegratorSettings, SteadyState, SteadyStateAfter};
use sbmlsim_csolvers::ffi::{CV_NORMAL, CV_ROOT_RETURN, CV_TSTOP_RETURN};

use crate::events::{Events, Probe};
use crate::roots::{RootGuard, stays_at_zero};
use crate::segments::{Jump, Sensitivities, carried, start_sensitivities, too_close};
use crate::solver::{Integrator, Problem};
use crate::{EngineError, STEADY_STATE_FLAG};

/// The time the integration to a steady state starts at.
pub const STEADY_STATE_FROM: f64 = 0.0;

/// Integrates the model from [`STEADY_STATE_FROM`] with the state `y` (of `problem.n` values) to
/// a steady state; `y` and `problem.p` are the state and the parameters at the steady state.
/// `start` and `end` are the times of the simulation which follows: the pending executions are
/// moved to `start`, the windows of the events are the ones of the simulation again.
#[allow(clippy::too_many_arguments)]
pub(crate) fn steady_state<'a, const DAE: bool, H: crate::delay::Mode>(
    cvode: Option<&mut Integrator<DAE, H>>,
    problem: &mut Problem<'_>,
    settings: &IntegratorSettings,
    start: f64,
    end: f64,
    y: &mut [f64],
    steady: &SteadyState,
    mut events: Option<&mut Events<'a, DAE>>,
    model_id: &str,
    rates: &mut Vec<f64>,
    constraints: Option<&mut crate::solver::Constraints<'a>>,
    mut sensitivities: Option<&mut Sensitivities>,
) -> Result<(), EngineError> {
    let m = problem.n_model;
    let from = STEADY_STATE_FROM;
    let mut jump = jump_of(&events, sensitivities.as_deref(), m);
    if let Some(events) = events.as_deref_mut() {
        // the events at the time 0 are part of the initial state
        carried(
            &mut jump,
            events,
            sensitivities.as_deref_mut(),
            from,
            &mut y[..m],
            &mut problem.p,
            |events, y, p| events.execute_at(from, y, p, Probe::Exact),
        )?;
    }
    let t = equilibrate(
        cvode,
        problem,
        settings,
        from,
        y,
        &Criterion {
            absolute_tolerance: steady.absolute_tolerance,
            relative_tolerance: steady.relative_tolerance,
            sensitivity_relative_tolerance: steady
                .sensitivity_relative_tolerance
                .unwrap_or(steady.relative_tolerance),
            max_time: steady.max_time,
        },
        events.as_deref_mut(),
        model_id,
        rates,
        constraints,
        sensitivities,
        &mut jump,
    )?;
    if let Some(events) = events {
        events.rebase(t, start);
        events.set_window(start, end);
    }
    Ok(())
}

/// The jumps of `sensitivities` at the stops of a model of `m` states with `events`, `None`
/// for a run without either.
fn jump_of<const DAE: bool>(
    events: &Option<&mut Events<'_, DAE>>,
    sensitivities: Option<&Sensitivities>,
    m: usize,
) -> Option<Jump> {
    events.as_ref()?;
    sensitivities.map(|sensitivities| Jump::new(sensitivities, m))
}

/// The criterion of a steady state, which [`SteadyState`] and [`SteadyStateAfter`] share.
struct Criterion {
    absolute_tolerance: f64,
    relative_tolerance: f64,
    /// The relative tolerance of the sensitivities, `relative_tolerance` unless the request
    /// gives its own.
    sensitivity_relative_tolerance: f64,
    max_time: f64,
}

/// Integrates the model from `from` with the state `y` over horizons which grow by a factor of
/// ten until the criterion holds at the end of one of them, and answers the time it reached.
///
/// With `sensitivities` (the forward sensitivities of the run) they are integrated along: the
/// steady state is the state at the end of the integration, so its sensitivities are the ones
/// of that state, which carry a direction the dynamics forget (a decay to the steady state) as
/// well as one they keep (a conserved moiety, whose steady state depends on the initial
/// values). The events carry them across with `jump`, as in a simulation, and the steady state
/// is the one of the sensitivities as well: their rates at the end of a horizon meet the
/// criterion, weighed by the value of their target.
///
/// This is the loop the pre-equilibration and the steady state after the end share; what
/// differs is what the caller does before it (the events of the initialization, or the pending
/// executions moved to `from`) and after it (the pending executions moved to the start of the
/// simulation, or nothing, the simulation being over).
#[allow(clippy::too_many_arguments)]
fn equilibrate<'a, const DAE: bool, H: crate::delay::Mode>(
    mut cvode: Option<&mut Integrator<DAE, H>>,
    problem: &mut Problem<'_>,
    settings: &IntegratorSettings,
    from: f64,
    y: &mut [f64],
    criterion: &Criterion,
    mut events: Option<&mut Events<'a, DAE>>,
    model_id: &str,
    rates: &mut Vec<f64>,
    mut constraints: Option<&mut crate::solver::Constraints<'a>>,
    mut sensitivities: Option<&mut Sensitivities>,
    jump: &mut Option<Jump>,
) -> Result<f64, EngineError> {
    let m = problem.n_model;
    let model = problem.model;
    rates.clear();
    rates.resize(m, 0.0);
    let mut t = from;
    let mut horizon = 1.0f64;
    // the rates of the sensitivities at the end of a horizon, and how much a sensitivity
    // weighs: the value of its target or 1, whichever is larger
    let mut sensitivity_rates = sensitivities
        .as_deref()
        .map_or(Vec::new(), |sensitivities| {
            vec![0.0; sensitivities.states.len()]
        });
    let weights: Vec<f64> = sensitivities
        .as_deref()
        .map_or(Vec::new(), |sensitivities| {
            sensitivities
                .steps
                .iter()
                .map(|step| (step / f64::EPSILON.sqrt()).max(1.0))
                .collect()
        });
    loop {
        let stop = from + horizon.min(criterion.max_time);
        // whether CVODE integrated to the end of the horizon and nothing changed the state
        // after it, so that its interpolation gives the rates of the sensitivities there
        let mut current = false;
        match (cvode.as_deref_mut(), events.as_deref_mut()) {
            (Some(cvode), Some(events)) => {
                events.set_window(from, stop);
                current = with_events(
                    cvode,
                    problem,
                    settings,
                    t,
                    stop,
                    y,
                    events,
                    sensitivities.as_deref_mut(),
                    jump,
                )?;
            }
            (Some(cvode), None) if !too_close(t, stop) => {
                cvode.start(t, y, stop, settings, 0)?;
                start_sensitivities(cvode, problem, sensitivities.as_deref())?;
                cvode.integrate(problem, stop, CV_NORMAL)?;
                if let Some(sensitivities) = sensitivities.as_deref_mut() {
                    cvode.sensitivities(&mut sensitivities.states)?;
                }
                y.copy_from_slice(cvode.state());
                current = true;
            }
            _ => {}
        }
        // the sensitivities are steady where their rates are, by the criterion of the states
        // in what a change of their target by its own value moves a state by
        let mut sensitivities_steady = true;
        if let Some(sensitivities) = sensitivities.as_deref() {
            sensitivities_steady = match cvode.as_deref_mut() {
                Some(cvode) if current => {
                    cvode.sensitivity_rates(stop, &mut sensitivity_rates)?;
                    let n = sensitivity_rates.len() / weights.len().max(1);
                    sensitivity_rates
                        .chunks(n.max(1))
                        .zip(sensitivities.states.chunks(n.max(1)))
                        .zip(&weights)
                        .all(|((rates, states), weight)| {
                            rates.iter().zip(states).all(|(r, x)| {
                                weight * r.abs()
                                    <= criterion.absolute_tolerance
                                        + criterion.sensitivity_relative_tolerance
                                            * weight
                                            * x.abs()
                            })
                        })
                }
                _ => false,
            };
        }
        t = stop;
        problem.counts.steady_state_rhs += 1;
        model.rhs(t, &y[..m], &problem.p, rates);
        model.check_error()?;
        if DAE
            && let Some(projection) = events
                .as_deref_mut()
                .and_then(|events| events.constraints.as_deref_mut())
                .or(constraints.as_deref_mut())
        {
            projection.algebraic_rates(t, &y[..m], &problem.p, rates)?;
        }
        let steady_now = rates.iter().zip(&y[..m]).all(|(r, x)| {
            r.abs() <= criterion.absolute_tolerance + criterion.relative_tolerance * x.abs()
        });
        if steady_now && sensitivities_steady {
            return Ok(t);
        }
        if t - from >= criterion.max_time {
            if steady_now {
                return Err(EngineError::Integration {
                    flag: STEADY_STATE_FLAG,
                    time: t,
                    message: format!(
                        "the forward sensitivities of the model {model_id} did not reach a \
                         steady state up to the time {}",
                        criterion.max_time
                    ),
                });
            }
            let worst = rates.iter().map(|r| r.abs()).fold(0.0, f64::max);
            return Err(EngineError::Integration {
                flag: STEADY_STATE_FLAG,
                time: t,
                message: format!(
                    "the model {model_id} did not reach a steady state up to the time {}, the \
                     largest rate of change is {worst:e}",
                    criterion.max_time
                ),
            });
        }
        horizon *= 10.0;
    }
}

/// Integrates the model to a steady state **after** the end of a simulation, from the state `y`
/// the timecourse ended in at the time `end`, with the triggers of its events as it left them.
///
/// The pending executions are moved from `end` to [`SteadyStateAfter::from`], as the
/// pre-equilibration moves them to the start of the simulation which follows it, and nothing
/// follows this one: the caller records the row of the steady state and the request is done.
///
/// The events are not executed at `from` first, unlike the pre-equilibration, where they are
/// the events of the initialization at the time 0: the model is in the middle of its
/// simulation here, so an event which executed during the timecourse does not execute again at
/// the same threshold, which is what libroadrunner does when it continues from the state of its
/// model.
#[allow(clippy::too_many_arguments)]
pub(crate) fn steady_state_after<'a, const DAE: bool, H: crate::delay::Mode>(
    cvode: Option<&mut Integrator<DAE, H>>,
    problem: &mut Problem<'_>,
    settings: &IntegratorSettings,
    end: f64,
    y: &mut [f64],
    steady: &SteadyStateAfter,
    mut events: Option<&mut Events<'a, DAE>>,
    model_id: &str,
    rates: &mut Vec<f64>,
    constraints: Option<&mut crate::solver::Constraints<'a>>,
    sensitivities: Option<&mut Sensitivities>,
) -> Result<(), EngineError> {
    let from = steady.from;
    let mut jump = jump_of(&events, sensitivities.as_deref(), problem.n_model);
    if let Some(events) = events.as_deref_mut() {
        events.rebase(end, from);
    }
    equilibrate(
        cvode,
        problem,
        settings,
        from,
        y,
        &Criterion {
            absolute_tolerance: steady.absolute_tolerance,
            relative_tolerance: steady.relative_tolerance,
            sensitivity_relative_tolerance: steady
                .sensitivity_relative_tolerance
                .unwrap_or(steady.relative_tolerance),
            max_time: steady.max_time,
        },
        events,
        model_id,
        rates,
        constraints,
        sensitivities,
        &mut jump,
    )?;
    Ok(())
}

/// Integrates a model with events from `t` to `stop` without output: CVODE locates the zeros
/// of the root functions and stops at every pending execution, the events execute at every stop
/// ([`Events::execute`], `stop` included) and CVODE starts again after an execution and at a
/// zero of a root function of a discontinuity. `sensitivities` are carried across the stops
/// with `jump` ([`carried`]). Returns whether CVODE integrated to `stop` and nothing changed the
/// state after it, so that its interpolation holds at `stop`.
#[allow(clippy::too_many_arguments)]
fn with_events<const DAE: bool, H: crate::delay::Mode>(
    cvode: &mut Integrator<DAE, H>,
    problem: &mut Problem<'_>,
    settings: &IntegratorSettings,
    mut t: f64,
    stop: f64,
    y: &mut [f64],
    events: &mut Events<'_, DAE>,
    mut sensitivities: Option<&mut Sensitivities>,
    jump: &mut Option<Jump>,
) -> Result<bool, EngineError> {
    let m = problem.n_model;
    let mut started = false;
    // whether the last call of CVODE returned at a zero of a root function
    let mut at_root = false;
    let mut interpolates = false;
    let mut current = stop;
    // a horizon is an interval of libroadrunner's count of roots and of the budget of steps
    let mut guard = RootGuard::new(t, settings, true, cvode.steps(), 0.0);
    while !(t >= stop || too_close(t, stop)) {
        let tstop = events.next_time().map_or(stop, |x| x.min(stop));
        if let Some(jump) = jump.as_mut() {
            jump.fixed();
        }
        interpolates = false;
        if too_close(t, tstop) {
            t = tstop;
        } else {
            // CVODE goes on from its last return at a zero of a root function, which the guard
            // did not start it again at
            let goes_on_at_root = started && at_root;
            if !started {
                cvode.start(t, y, tstop, settings, problem.n_roots)?;
                start_sensitivities(cvode, problem, sensitivities.as_deref())?;
                started = true;
                current = tstop;
            } else if tstop != current {
                if tstop < current {
                    cvode.start(t, y, tstop, settings, problem.n_roots)?;
                    start_sensitivities(cvode, problem, sensitivities.as_deref())?;
                } else {
                    cvode.set_stop(tstop)?;
                }
                current = tstop;
            }
            guard.limit(cvode, t)?;
            let (tret, flag) = match cvode.integrate(problem, tstop, CV_NORMAL) {
                // a root function which stays at that zero: CVODE starts again there
                Err(error) if goes_on_at_root && stays_at_zero(&error) => {
                    started = false;
                    at_root = false;
                    continue;
                }
                called => called?,
            };
            at_root = flag == CV_ROOT_RETURN;
            t = if flag == CV_TSTOP_RETURN || (flag != CV_ROOT_RETURN && tret >= tstop) {
                tstop
            } else {
                tret
            };
            y.copy_from_slice(cvode.state());
            interpolates = t >= stop;
            if let Some(sensitivities) = sensitivities.as_deref_mut() {
                cvode.sensitivities(&mut sensitivities.states)?;
            }
            // a zero of a root function of a discontinuity: CVODE starts again from the state
            // there (unless the guard of the restarts ignores it)
            if flag == CV_ROOT_RETURN {
                interpolates = false;
                let found = cvode.at_discontinuity(problem)?;
                let restarts = guard.root(t, found, cvode.steps())?;
                if restarts {
                    started = false;
                }
                // where the time of the stop moves along the sensitivities
                if let (Some(jump), Some(sensitivities)) = (jump.as_mut(), sensitivities.as_deref())
                {
                    jump.root(
                        cvode,
                        problem,
                        t,
                        &y[..m],
                        events.window(),
                        sensitivities,
                        restarts,
                    )?;
                }
            }
        }
        if carried(
            jump,
            events,
            sensitivities.as_deref_mut(),
            t,
            &mut y[..m],
            &mut problem.p,
            |events, y, p| events.execute(t, y, p, false),
        )? {
            started = false;
            guard.executed(t, cvode.steps());
            interpolates = false;
        }
    }
    Ok(interpolates)
}
