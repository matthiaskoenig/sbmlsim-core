//! The fold of the changes of a plan into the numbers of its request, sbmlsim's `_Fold` of
//! `executor_core.py` (`_segment_request`, `_segment_output`, `_state_of`, `_resume_values`,
//! `_change_values`, `probe_before_events`).
//!
//! For a formula outside the ordered linear forms of the engine, the
//! planner asks the engine for the values the formula reads over the segment which ends at the
//! change, with a request of its own, and sends the number. The changes are folded in the
//! order of their times, so the request of a segment carries the changes before it, already
//! folded.
//!
//! The fold is a step at a time, so the folds of the points of a chunk run as one batch per
//! step: [`Fold::step`] gives the request of the next segment, which the host simulates,
//! [`Fold::take`] folds the change that segment was simulated for, and [`Fold::request`] is the
//! request of the plan once `step` gives nothing. A change of numbers and of formulas of the
//! time alone is folded by `step` itself, so a plan without a formula of the model asks for no
//! segment.
//!
//! The fold is a chain where a change of the targets of the model sets its whole state
//! ([`ModelInfo::resume_targets`]), a request which starts there continues exactly as the
//! request from the start does past the change ([`ModelInfo::resumes_exactly`]) and the output
//! of the plan is the one its segments give ([`chains`]): every segment resumes from the state
//! after the change before it and selects the columns of the result as well, the request of the
//! plan resumes from the state after the last formula and runs only the rest of the simulation,
//! and the output of the point is the rows of the segments followed by its own
//! ([`Fold::output`]), so the plan is integrated once, not once to every formula and once more
//! from the start. The rows are the ones of the request from the start, bitwise: CVODE starts
//! again at a change from the state after it whether the request started earlier or starts
//! there, and the output times of a segment are the ones of the plan inside it and the change.
//!
//! Every other fold integrates every segment from the start of the plan with the changes before
//! it, so a formula reads the state of the plan's own simulation: a model of events, delays,
//! algebraic rules or driven species, whose triggers, pending executions and events at the time
//! of a change (which fire after it), history, consistent initialization or paths no change
//! sets (a segment of a model of events which resumed lost an event at the time of the change
//! before it, #258), and an output of the plan with a time within the resolution before a
//! formula, which a segment leaves out and the request from the start stops at, or with a
//! formula after its last time, where the request from the start ends early. Every segment of
//! a model with discontinuities of its math carries the guard of the engine against roots which
//! chatter as the request of the plan has it at the start of the segment (the field
//! `root_guard` of `simulation/1`): the state at the start of the simulation for a segment from
//! the start, the one the segment before it reported for a segment of a chain.

//! Changes whose formulas have the operations of an engine form are sent directly. All
//! assignments at a time read the same state. Keep the whole change in the fold if any
//! formula at that time needs a segment.

use std::collections::{BTreeSet, HashMap, HashSet};

use sbmlsim_abi::{Change, Output, RootGuardState, SimulationRequest, SimulationResult};

use crate::error::ScanError;
use crate::formula::CompiledFormula;
use crate::model::ModelInfo;
use crate::plan::{Assigned, OutputMode, Plan, PlanEvent, time_tolerance};
use crate::requests::output_columns;

/// The changes of one plan, folded into the numbers of its request, see the module.
#[derive(Debug, Clone)]
pub(crate) struct Fold {
    plan: Plan,
    /// The request of the plan without its changes.
    request: SimulationRequest,
    /// The compiled formula of every assignment of every event, `None` for a number.
    formulas: Vec<Vec<Option<CompiledFormula>>>,
    /// Changes the engine evaluates directly, in event order.
    direct: Vec<Option<Change>>,
    /// The symbols of the model every change reads, sorted, by the position of its event:
    /// the state is read only where a formula reads it.
    reads: Vec<Vec<String>>,
    /// The changes which are folded, in their order.
    changes: Vec<Change>,
    /// The event which is folded next, the one a pending segment ends at.
    index: usize,
    /// The time of the last segment and the state after its change, which the next segment
    /// resumes from.
    resume: Option<(f64, Vec<(String, f64)>)>,
    /// The selections of the pending segment.
    columns: Vec<String>,
    /// Whether the fold is a chain, see the module: the segments carry the columns of the
    /// result and the request of the plan resumes from the last of them.
    chain: bool,
    /// Unshifted start of the displayed interval, if the full result is not needed.
    retain_from: Option<f64>,
    /// The rows of the result the segments of a chain gave, row major, the columns of the
    /// request of the plan.
    rows: Vec<f64>,
    /// The number of `rows`.
    n_rows: usize,
    /// The state of the guard of the engine against roots which chatter which the next request
    /// which resumes (a segment, or the request of the plan of a chain) of a model with
    /// discontinuities of its math starts with: the one the segment before it reported at its
    /// end. A segment from the start of the plan starts with the state at the start of the
    /// simulation ([`RootGuardState::fresh`]), as the request of the plan from its start does.
    /// The planner sends the field to an engine of its own release, which reads it; a host
    /// whose output drops the state ends the chain ([`Fold::take`]).
    guard: Option<RootGuardState>,
}

impl Fold {
    /// The fold of a plan whose request without changes is `request`.
    ///
    /// # Errors
    ///
    /// A formula which is no math of PEtab.
    pub fn new(
        plan: Plan,
        request: SimulationRequest,
        model: &ModelInfo,
        retain_from: Option<f64>,
    ) -> Result<Fold, ScanError> {
        let mut direct = Vec::with_capacity(plan.events.len());
        let mut formulas = Vec::with_capacity(plan.events.len());
        let mut reads = Vec::with_capacity(plan.events.len());
        for event in &plan.events {
            let mut compiled = Vec::with_capacity(event.assignments.len());
            let mut symbols = BTreeSet::new();
            for a in &event.assignments {
                match &a.value {
                    Assigned::Number(_) => compiled.push(None),
                    Assigned::Formula(text) => {
                        let formula = CompiledFormula::new(text).map_err(ScanError::request)?;
                        symbols.extend(formula.symbols().iter().cloned());
                        compiled.push(Some(formula));
                    }
                }
            }
            let change = direct_change(event, &compiled);
            if change.is_some() {
                symbols.clear();
            }
            direct.push(change);
            formulas.push(compiled);
            reads.push(symbols.into_iter().collect());
        }
        let chain = model.resumes_exactly() && chains(&plan, &reads);
        let guard = model
            .has_discontinuities()
            .then(|| RootGuardState::fresh(plan.start, plan.end));
        Ok(Fold {
            retain_from: retain_from
                .filter(|_| matches!(plan.output, OutputMode::Integrator))
                .map(|from| from - plan.time_shift)
                .filter(|from| *from > plan.start),
            plan,
            request,
            formulas,
            direct,
            reads,
            changes: Vec::new(),
            index: 0,
            resume: None,
            columns: Vec::new(),
            chain,
            rows: Vec::new(),
            n_rows: 0,
            guard,
        })
    }

    /// The request of the next segment of the fold, `None` once every change is folded.
    ///
    /// Every change until the next one which reads the model is folded here.
    pub fn step(&mut self, model: &ModelInfo) -> Option<SimulationRequest> {
        while self.index < self.plan.events.len() {
            let event = &self.plan.events[self.index];
            if !self.reads[self.index].is_empty() {
                let mut selections: BTreeSet<&str> =
                    self.reads[self.index].iter().map(String::as_str).collect();
                if let Some(targets) = self.resumed(model) {
                    selections.extend(targets.iter().map(String::as_str));
                }
                self.columns = if self.chain {
                    // the columns of the result first, so a segment gives its rows, then what
                    // the fold reads which they lack
                    let mut columns = self.request.selections.clone();
                    let given: HashSet<&str> = columns.iter().map(String::as_str).collect();
                    let missing: Vec<String> = selections
                        .into_iter()
                        .filter(|s| !given.contains(s))
                        .map(String::from)
                        .collect();
                    columns.extend(missing);
                    columns
                } else {
                    let selections: Vec<String> =
                        selections.into_iter().map(String::from).collect();
                    output_columns(&selections)
                };
                return Some(self.segment(event.time, model));
            }
            self.changes.push(
                self.direct[self.index]
                    .take()
                    .expect("a change without a segment"),
            );
            self.index += 1;
        }
        None
    }

    /// Folds the change the segment of [`Fold::step`] was simulated for.
    ///
    /// # Errors
    ///
    /// An output without the state at the change, the failure of the point in words.
    pub fn take(&mut self, output: &SimulationResult, model: &ModelInfo) -> Result<(), String> {
        let event = &self.plan.events[self.index];
        let start = self.resume.as_ref().map_or(self.plan.start, |r| r.0);
        let state = state_of(output, event.time, start)?;
        for symbol in &self.columns {
            if !state.contains_key(symbol.as_str()) {
                return Err(format!(
                    "KeyError: The output of the segment which ends at the change at the time \
                     {} has no column '{symbol}'.",
                    crate::text::number(event.time)
                ));
            }
        }
        let values = change_values(event, &self.formulas[self.index], &state);
        let time = event.time;
        if self.guard.is_some() {
            match &output.root_guard {
                Some(guard) => self.guard = Some(guard.clone()),
                // a host which drops the state of the guard (an older engine refuses the field
                // instead, which fails the point) cannot continue it: the fold is no chain and
                // resumes no segment, its later segments and its plan from the start
                None => {
                    self.guard = None;
                    self.chain = false;
                    self.resume = None;
                    self.rows.clear();
                    self.n_rows = 0;
                }
            }
        }
        if self.chain {
            self.keep_rows(output, time, start)?;
        }
        if let Some(targets) = self.resumed(model) {
            self.resume = Some((time, resume_values(targets, model, &state, &values)));
        }
        self.changes.push(Change {
            time,
            values,
            ..Change::default()
        });
        self.index += 1;
        Ok(())
    }

    /// The request of the plan, its changes folded; call it once [`Fold::step`] gives nothing.
    ///
    /// The request of a chain resumes from the state after its last formula and runs the rest
    /// of the plan, whose output follows the rows of the segments ([`Fold::output`]).
    pub fn request(&self) -> SimulationRequest {
        debug_assert!(self.index == self.plan.events.len(), "a fold is done");
        match (&self.resume, self.chain) {
            (Some((at, state)), true) => {
                let mut request = SimulationRequest {
                    start: *at,
                    output: match self.plan.output {
                        OutputMode::Integrator => Output::IntegratorSteps,
                        OutputMode::Times => Output::Times(
                            self.plan
                                .times
                                .iter()
                                .copied()
                                .filter(|t| t >= at)
                                .collect(),
                        ),
                    },
                    root_guard: self.guard.clone(),
                    ..self.request.clone()
                };
                resume_from(&mut request, *at, state, &self.changes);
                request
            }
            _ => SimulationRequest {
                changes: self.changes.clone(),
                ..self.request.clone()
            },
        }
    }

    /// The output of the point from the output of the request of the plan: the rows of the
    /// segments of a chain followed by its own, the output itself for a fold which is no
    /// chain.
    ///
    /// # Errors
    ///
    /// An output of other columns than the rows of the segments, the failure of the point in
    /// words.
    pub fn output(&mut self, output: SimulationResult) -> Result<SimulationResult, String> {
        let mut output = output;
        if let Some(from) = self.retain_from {
            let width = output.columns.len();
            if width == 0 || output.n_rows.checked_mul(width) != Some(output.values.len()) {
                return Err("ValueError: Invalid timecourse dimensions.".to_string());
            }
            if let Some(skip) = before_window(&output, from, output.n_rows) {
                output.values.drain(..skip * width);
                output.n_rows -= skip;
                // The sample preceding the window is already in this segment.
                self.rows.clear();
                self.n_rows = 0;
            }
        }
        if !self.chain || self.n_rows == 0 {
            return Ok(output);
        }
        let width = self.request.selections.len();
        if output.columns.len() != width || output.values.len() != output.n_rows * width {
            return Err(format!(
                "ValueError: The output of the end of the simulation from the time {} has {} \
                 columns, its segments have {width}.",
                crate::text::number(self.resume.as_ref().map_or(self.plan.start, |r| r.0)),
                output.columns.len()
            ));
        }
        // This is the last round. Move the accumulated history instead of
        // allocating and copying it again for every chronic dosing arm.
        let mut values = std::mem::take(&mut self.rows);
        values.extend_from_slice(&output.values);
        Ok(SimulationResult {
            n_rows: self.n_rows + output.n_rows,
            values,
            ..output
        })
    }

    /// Keeps the rows of the output of a segment of a chain which are rows of the result: its
    /// columns of the result, every row but the state before the change at its end where the
    /// result has none, a change at the start of the plan (whose state before it is no row) and
    /// a change at no output time of the plan.
    fn keep_rows(
        &mut self,
        output: &SimulationResult,
        time: f64,
        start: f64,
    ) -> Result<(), String> {
        let width = self.request.selections.len();
        let n = output.columns.len();
        if n < width || output.columns[..width] != self.request.selections[..] {
            return Err(format!(
                "ValueError: The output of the segment which ends at the change at the time {} \
                 does not start with the columns of the result.",
                crate::text::number(time)
            ));
        }
        let before = time > start
            && match self.plan.output {
                OutputMode::Integrator => true,
                OutputMode::Times => self.plan.times.contains(&time),
            };
        let rows = output.n_rows - usize::from(!before);
        let skip = self
            .retain_from
            .and_then(|from| before_window(output, from, rows));
        if skip.is_some() {
            self.rows.clear();
            self.n_rows = 0;
        }
        let skip = skip.unwrap_or_default();
        for row in output.values.chunks_exact(n).take(rows).skip(skip) {
            self.rows.extend_from_slice(&row[..width]);
        }
        self.n_rows += rows - skip;
        Ok(())
    }

    /// The targets the next segment resumes from, `None` for a fold which is no chain, whose
    /// segments start at the start of the plan.
    ///
    /// A segment which resumes continues as the request of the plan from its start only where
    /// the fold is a chain: the model resumes exactly ([`ModelInfo::resumes_exactly`]) and the
    /// output of the plan is the one the segments give ([`chains`]). A segment of a model of
    /// events, delays, algebraic rules or driven species which resumed lost what no change sets:
    /// the triggers of the events, their pending executions and the events which fire at the
    /// time of a change after it, the history of a delay, so a later formula read the state of
    /// another simulation than the plan's (#258); a segment which resumed across an output time
    /// within the resolution before a change, which the request from the start stops at, ended
    /// in another state in the last bits.
    fn resumed<'m>(&self, model: &'m ModelInfo) -> Option<&'m [String]> {
        if self.chain {
            model.resume_targets()
        } else {
            None
        }
    }

    /// The request which reads the state of the model at the time of a change, sbmlsim's
    /// `_segment_request`.
    ///
    /// The segment ends at the change and carries no steady state after the end. Its output
    /// at the end is the state before the events of that time for a model with events
    /// (`before_events`), the state sbmlsim's executor of roadrunner applies a change to. The
    /// first segment starts at the start of the plan with its pre-initialization and its
    /// presimulation; a later one resumes from the state after the change before it, which a
    /// change at its start sets, keeps the pre-initialization of the plan and of its steady
    /// state (so every value which is no state is the one of the plan) and runs no
    /// presimulation.
    fn segment(&self, time: f64, model: &ModelInfo) -> SimulationRequest {
        let start = self.resume.as_ref().map_or(self.plan.start, |r| r.0);
        let mut segment = SimulationRequest {
            start,
            end: time,
            output: segment_output(&self.plan, start, time),
            selections: self.columns.clone(),
            before_events: model.has_events(),
            steady_state_after: None,
            root_guard: match &self.resume {
                Some(_) => self.guard.clone(),
                None => model
                    .has_discontinuities()
                    .then(|| RootGuardState::fresh(self.plan.start, self.plan.end)),
            },
            ..self.request.clone()
        };
        match &self.resume {
            None => segment.changes = self.changes.clone(),
            Some((at, state)) => resume_from(&mut segment, *at, state, &self.changes),
        }
        segment
    }
}

/// Keep the last sample before the interval, also for a segment that
/// ends entirely before it. Every subsequent segment can replace that sample.
fn before_window(output: &SimulationResult, from: f64, rows: usize) -> Option<usize> {
    output
        .values
        .chunks_exact(output.columns.len())
        .take(rows)
        .take_while(|row| row[0] < from)
        .count()
        .checked_sub(1)
}

/// Makes a request resume from the state after the change at `at`: the change at its start
/// sets that state, the changes after it follow, the pre-initialization of the plan and of its
/// steady state are kept (so every value which is no state is the one of the plan) and no
/// presimulation runs.
fn resume_from(
    request: &mut SimulationRequest,
    at: f64,
    state: &[(String, f64)],
    changes: &[Change],
) {
    if let Some(steady) = request.steady_state.take() {
        request.preinit.extend(steady.preinit);
    }
    request.changes = std::iter::once(Change {
        time: at,
        values: state.to_vec(),
        ..Change::default()
    })
    .chain(changes.iter().filter(|c| c.time > at).cloned())
    .collect();
}

/// Whether the fold of a plan can be a chain, see the module: it has a formula which reads the
/// model, and its rows are the ones of the request from the start, which for an output of times
/// needs every formula before the last output time (the request from the start ends there) and
/// no output time within the resolution before a formula (which a segment leaves out).
fn chains(plan: &Plan, reads: &[Vec<String>]) -> bool {
    let mut folded = plan
        .events
        .iter()
        .zip(reads)
        .filter(|(_, r)| !r.is_empty())
        .map(|(e, _)| e.time)
        .peekable();
    if folded.peek().is_none() {
        return false;
    }
    match plan.output {
        OutputMode::Integrator => true,
        OutputMode::Times => {
            let tolerance = time_tolerance(plan.start, plan.end);
            let last = plan.times.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            folded.all(|time| {
                time <= last
                    && !plan
                        .times
                        .iter()
                        .any(|&t| time - tolerance <= t && t < time)
            })
        }
    }
}

/// The output of the segment of a change from a start to its time, sbmlsim's
/// `_segment_output`: the steps of the integrator, or the output times of the plan inside the
/// segment and its end, an output time within the resolution of the time of the change left
/// out.
fn segment_output(plan: &Plan, start: f64, time: f64) -> Output {
    match plan.output {
        OutputMode::Integrator => Output::IntegratorSteps,
        OutputMode::Times => {
            let tolerance = time_tolerance(plan.start, plan.end);
            let mut times: Vec<f64> = plan
                .times
                .iter()
                .copied()
                .filter(|&t| start <= t && t < time - tolerance)
                .collect();
            times.push(time);
            Output::Times(times)
        }
    }
}

/// The state at the time of a change, sbmlsim's `_state_of`: the last row of the output of the
/// segment, the first for a change at the start of the segment, by column (a later column of
/// the same name wins, as a dictionary of python keeps it).
fn state_of(
    output: &SimulationResult,
    time: f64,
    start: f64,
) -> Result<HashMap<&str, f64>, String> {
    let width = output.columns.len();
    if output.n_rows == 0 || output.values.len() != output.n_rows * width {
        return Err(format!(
            "IndexError: The output of the segment which ends at the change at the time {} has \
             no row of its state.",
            crate::text::number(time)
        ));
    }
    let row = if time > start { output.n_rows - 1 } else { 0 };
    let values = &output.values[row * width..(row + 1) * width];
    Ok(output
        .columns
        .iter()
        .map(String::as_str)
        .zip(values.iter().copied())
        .collect())
}

/// Numbers and time-only expressions stay values. A model expression must be an
/// ordered form or the whole event requires a probe of the state.
fn direct_change(event: &PlanEvent, formulas: &[Option<CompiledFormula>]) -> Option<Change> {
    let mut change = Change {
        time: event.time,
        ..Change::default()
    };
    for (a, formula) in event.assignments.iter().zip(formulas) {
        let value = match (&a.value, formula) {
            (Assigned::Number(value), _) => *value,
            (_, Some(f)) if f.symbols().is_empty() => f.evaluate(&[], event.time),
            (_, Some(f)) => {
                change.forms.push(f.form(&a.target, event.time)?);
                continue;
            }
            _ => unreachable!("a compiled formula"),
        };
        change.values.push((a.target.clone(), value));
    }
    Some(change)
}

/// The values of a change, sbmlsim's `_change_values`: a number as it is, a formula evaluated
/// with the state before the change and its time.
fn change_values(
    event: &PlanEvent,
    formulas: &[Option<CompiledFormula>],
    state: &HashMap<&str, f64>,
) -> Vec<(String, f64)> {
    event
        .assignments
        .iter()
        .zip(formulas)
        .map(|(a, formula)| {
            let value = match (&a.value, formula) {
                (Assigned::Number(x), _) => *x,
                (Assigned::Formula(_), Some(formula)) => {
                    let values: Vec<f64> = formula
                        .symbols()
                        .iter()
                        .map(|s| state[s.as_str()])
                        .collect();
                    formula.evaluate(&values, event.time)
                }
                (Assigned::Formula(_), None) => unreachable!("every formula is compiled"),
            };
            (a.target.clone(), value)
        })
        .collect()
}

/// The values the next segment resumes from, sbmlsim's `_resume_values`: the state at the time
/// of the change of every target the change does not set (matched by its entity, so a change
/// of `[S]` replaces the amount `S`), then the values of the change. A target whose value is
/// not finite is left out where it is no state: its value is one of the model, which the
/// initialization of the segment computes again from the pre-initialization it keeps.
fn resume_values(
    targets: &[String],
    model: &ModelInfo,
    state: &HashMap<&str, f64>,
    values: &[(String, f64)],
) -> Vec<(String, f64)> {
    let assigned: HashSet<&str> = values.iter().map(|(t, _)| ModelInfo::entity(t)).collect();
    targets
        .iter()
        .filter(|t| !assigned.contains(ModelInfo::entity(t)))
        .filter_map(|t| {
            let value = state[t.as_str()];
            (model.is_state(ModelInfo::entity(t)) || value.is_finite()).then(|| (t.clone(), value))
        })
        .chain(values.iter().cloned())
        .collect()
}
