//! The fit of a host which simulates itself: the optimizers of a fit driven ask/tell.
//!
//! A page has no thread of its own to block on a simulation: its engine runs on the workers of
//! JavaScript, which answer later. So the optimizer cannot call the objective, it asks for it:
//! [`Asking::ask`] runs the optimizer until it needs an evaluation the host has not given yet
//! and answers the simulations of that evaluation ([`Simulation`]), the host simulates them on
//! its workers, next to each other, and hands the tables back ([`Asking::tell`]). The next ask
//! continues the optimizer with those evaluations, until it gives the fit ([`Ask::Done`]).
//!
//! What the optimizer asks for is what [`Problem::optimize`] evaluates on the batch, so the
//! simulations and their order of a step are the ones of the batch, and the optimizer is the
//! same:
//!
//! - the residuals of a point are one simulation per condition,
//! - the jacobian of a point of the trust region is `k` such evaluations, the point shifted by
//!   the step of every column of the forward differences of scipy (its residuals are known),
//!   and the one of the Levenberg-Marquardt `k + 1`, the point and every column
//!   ([`Problem::step`]); a table a host hands in carries no sensitivities,
//! - a generation of a differential evolution is one evaluation per member, which are asked
//!   for together, since the members of a generation do not depend on each other.
//!
//! - the gradient of an optimizer of basin (L-BFGS-B, TNC, SLSQP) is the residuals and the
//!   jacobian of the differences of its point, asked for as the ones of the
//!   Levenberg-Marquardt, and a generation of a population of basin (CMA-ES, the particle
//!   swarm, DIRECT) is one evaluation per member, asked for together.
//!
//! An optimizer runs a step in one call and cannot wait inside it, so a step which misses an
//! evaluation is abandoned and run again once the host told it. The trust region and the
//! evolution (`crate::trf`, `crate::evolution`) change only when a step completes, so they
//! run again from the step before; an optimizer of basin is run step by step as the executor
//! of the batch runs it, and is kept at the boundary of every step it completes as an exact
//! checkpoint of its solver and its state (`Course`), from which the next ask resumes it. So
//! an optimizer runs every step it completes once, and the step it misses in once more per
//! ask, and the work of a fit grows with its steps, not with their square. A fit keeps the
//! evaluations of the step in progress and the ones of the point of its optimizer, and drops
//! the others once a step completes, so its memory stays within one step. The
//! Levenberg-Marquardt of basin is the exception: its solver neither clones nor encodes, so it
//! runs again from its start, which repeats its arithmetic and none of its simulations, and
//! keeps every evaluation of its run; it takes few steps. A population is
//! given a placeholder for every member the host has not told, so that its step reaches every
//! member of the generation; the step is abandoned all the same.
//!
//! The loop of a step is the one of the batch: the iteration limit, then the convergence of
//! the optimizer, then the step. The time of the settings is no limit here, as a module of
//! `wasm32-unknown-unknown` has no clock; a host stops a fit by its own clock
//! ([`Asking::stop`]), and a fit which is stopped takes the steps whose evaluations the host
//! has told and ends before the first which needs a simulation more, so that a stop wastes none
//! of them.
//!
//! A fit of several starts runs them one after the other, every one with the optimizer of the
//! run it is (an evolution draws from the stream of its run), and gives the best of them, the
//! first of the lowest cost, as the fit on the batch does; [`Asking::runs`] are all of them.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use basin::{
    ApplicationStop, BoxBounds, Checkpoint, ConstraintDescription, ConstraintSet,
    ConstraintSolveError, Constraints, CostFunction, CountsMirror, DenseMatrix, EvalCounts,
    EvaluationKind, ExecutionLimit, Executor, Gradient, InitialState, Jacobian, PointState,
    Problem as Wrapped, Residual, Solver, SolverInit, State, StepOutcome, Stepper, Termination,
    TerminationReport, TerminationStage,
};
use sbmlsim_abi::{EngineError, HostObservables, HostObserved, SimulationResult};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::misfit::CostChange;
use crate::objective::Objective;
use crate::optimize::{
    Driver, Halt, Minimum, best_cost, best_param, current_cost, levenberg_marquardt, record,
};
use crate::problem::{FitError, Opening, Problem, Simulation};
use crate::{Algorithm, Fit, Settings};

/// What a fit asks of its host; a later release may ask for more, so a host matches the asks
/// it answers and refuses the others.
#[derive(Debug)]
#[non_exhaustive]
pub enum Ask {
    /// Simulate these and tell their results, in this order ([`Asking::tell`]).
    Simulate(Vec<Simulation>),
    /// Answer the observables of the host of the simulations told last, the curves of the host
    /// of a fit ([`crate::Reduction::Host`]), and tell the answer ([`Asking::tell_observed`]).
    Observe(HostObservables),
    /// The fit is done: the best of its runs.
    Done(Fit),
}

/// A point of the search space as a key: the bits of its values.
type Key = Vec<u64>;

fn key(x: &[f64]) -> Key {
    x.iter().map(|value| value.to_bits()).collect()
}

/// An evaluation an optimizer asked for and the host has not given yet.
#[derive(Clone, Debug, PartialEq)]
enum Wanted {
    /// The residuals of a point.
    Residuals(Vec<f64>),
    /// The jacobian of the differences of [`Problem::differences`] at a point, which the
    /// Levenberg-Marquardt of basin asks for.
    Jacobian(Vec<f64>),
}

/// The evaluations of a run: the ones the host gave and the ones it is asked for.
#[derive(Debug, Default)]
struct Evaluations {
    residuals: HashMap<Key, Vec<f64>>,
    jacobians: HashMap<Key, Vec<f64>>,
    /// The evaluations an attempt of the optimizer missed, in the order it asked for them.
    missed: Vec<Wanted>,
    /// The steps the optimizers of the fit ran, see [`Asking::steps`].
    steps: u64,
}

impl Evaluations {
    fn miss(&mut self, wanted: Wanted) {
        if !self.missed.contains(&wanted) {
            self.missed.push(wanted);
        }
    }
}

/// The evaluations of a run, shared by the problem of every attempt of its optimizer.
type Shared = Arc<Mutex<Evaluations>>;

fn lock(shared: &Shared) -> MutexGuard<'_, Evaluations> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// An evaluation the host has not given yet: the attempt of the step is abandoned.
#[derive(Debug)]
struct Pending;

impl std::fmt::Display for Pending {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("an evaluation the host has not given yet")
    }
}

/// The error of an attempt of an optimizer over the evaluations of a host: a miss, or an
/// error of the fit.
#[derive(Debug)]
enum Missed {
    Pending,
    Failed(FitError),
}

impl From<FitError> for Missed {
    fn from(error: FitError) -> Missed {
        Missed::Failed(error)
    }
}

/// The evaluations of a host as the objective of the trust region and the evolution: a point
/// it told is its residuals, every point of a call it has not told is noted and the call is a
/// miss, so a generation and the columns of a difference quotient are asked for together.
struct Asked<'a> {
    evaluations: &'a Shared,
}

impl Objective for Asked<'_> {
    type Error = Missed;

    fn residuals(&mut self, points: &[Vec<f64>]) -> Result<Vec<Vec<f64>>, Missed> {
        let mut told = lock(self.evaluations);
        let mut found = Vec::with_capacity(points.len());
        let mut missing = false;
        for x in points {
            match told.residuals.get(&key(x)) {
                Some(residuals) => found.push(residuals.clone()),
                None => {
                    told.miss(Wanted::Residuals(x.clone()));
                    missing = true;
                }
            }
        }
        if missing {
            Err(Missed::Pending)
        } else {
            Ok(found)
        }
    }

    /// A table a host hands in carries no sensitivities: the optimizer takes the forward
    /// differences.
    fn sensitive(&self) -> bool {
        false
    }

    fn jacobian(&mut self, _: &[f64]) -> Result<Vec<f64>, Missed> {
        Err(Missed::Failed(FitError::Optimizer(
            "asked a host for the sensitivities, which its tables do not carry".to_string(),
        )))
    }

    /// A completed step needs none of the evaluations before it again.
    fn completed(&mut self) {
        let mut told = lock(self.evaluations);
        told.steps += 1;
        told.residuals.clear();
        told.jacobians.clear();
    }
}

/// The problem of a step of the Levenberg-Marquardt of basin: the evaluations of the host, and
/// a miss for the ones it has not given.
struct Told {
    problem: Arc<Problem>,
    evaluations: Shared,
    lower: Vec<f64>,
    upper: Vec<f64>,
}

impl Told {
    fn new(problem: &Arc<Problem>, evaluations: &Shared) -> Told {
        let (lower, upper) = problem.bounds();
        Told {
            problem: Arc::clone(problem),
            evaluations: Arc::clone(evaluations),
            lower,
            upper,
        }
    }
}

impl Residual for Told {
    type Param = Vec<f64>;
    type Output = Vec<f64>;
    type Error = Pending;

    fn residual(&self, x: &Vec<f64>) -> Result<Vec<f64>, Pending> {
        let mut evaluations = lock(&self.evaluations);
        if let Some(residuals) = evaluations.residuals.get(&key(x)) {
            return Ok(residuals.clone());
        }
        evaluations.miss(Wanted::Residuals(x.clone()));
        Err(Pending)
    }
}

impl Jacobian for Told {
    type Jacobian = DenseMatrix;

    fn jacobian(&self, x: &Vec<f64>) -> Result<DenseMatrix, Pending> {
        let mut evaluations = lock(&self.evaluations);
        if let Some(jacobian) = evaluations.jacobians.get(&key(x)) {
            return Ok(DenseMatrix::from_row_slice(
                self.problem.n_residuals(),
                self.problem.parameters().len(),
                jacobian,
            ));
        }
        evaluations.miss(Wanted::Jacobian(x.clone()));
        Err(Pending)
    }

    /// The residuals and the jacobian of a point, asked for together: the residuals are the
    /// first of the `k + 1` evaluations of the jacobian, so they cost no simulation of their
    /// own and the step waits for the host once.
    fn residual_and_jacobian(&self, x: &Vec<f64>) -> Result<(Vec<f64>, DenseMatrix), Pending> {
        let k = key(x);
        {
            let mut evaluations = lock(&self.evaluations);
            if !(evaluations.residuals.contains_key(&k) && evaluations.jacobians.contains_key(&k)) {
                evaluations.miss(Wanted::Residuals(x.clone()));
                evaluations.miss(Wanted::Jacobian(x.clone()));
                return Err(Pending);
            }
        }
        Ok((self.residual(x)?, self.jacobian(x)?))
    }
}

impl CostFunction for Told {
    type Param = Vec<f64>;
    type Output = f64;
    type Error = Pending;

    fn cost(&self, x: &Vec<f64>) -> Result<f64, Pending> {
        let residuals = self.residual(x)?;
        Ok(0.5 * crate::loss::dot(&residuals, &residuals))
    }
}

impl Constraints for Told {
    type Set = ConstraintSet<BoxBounds<Vec<f64>>>;

    fn constraints(&self) -> <Self::Set as ConstraintDescription>::Borrowed<'_> {
        ConstraintSet::new().with_bounds(BoxBounds::new(Some(&self.lower), Some(&self.upper)))
    }
}

/// The error of the Levenberg-Marquardt of an attempt: a miss, or a failure of the optimizer.
fn missed(error: ConstraintSolveError<Pending>) -> Result<(), FitError> {
    match error {
        ConstraintSolveError::Evaluation(Pending) => Ok(()),
        ConstraintSolveError::InvalidConstraints(error) => Err(FitError::Optimizer(format!(
            "refused the bounds of the fit: {error}"
        ))),
        other => Err(FitError::Optimizer(format!("failed: {other}"))),
    }
}

/// Where an optimizer ended: its point, the residuals there where it has them, and what it took.
struct Ended {
    x: Vec<f64>,
    residuals: Option<Vec<f64>>,
    iterations: u64,
    evaluations: u64,
    jacobians: u64,
    status: String,
    polish_status: Option<String>,
    trace: Vec<f64>,
}

impl Ended {
    fn of(minimum: Minimum) -> Ended {
        Ended {
            x: minimum.x,
            residuals: Some(minimum.residuals),
            iterations: minimum.iterations,
            evaluations: minimum.evaluations,
            jacobians: minimum.jacobians,
            status: minimum.status,
            polish_status: minimum.polish_status,
            trace: minimum.trace,
        }
    }
}

/// The progress of an attempt of an optimizer.
enum Progress {
    /// It misses evaluations, which [`Evaluations::missed`] holds.
    Missing,
    /// It ended.
    Ended(Ended),
}

/// An optimizer run step by step on the evaluations of a host.
trait Run {
    /// Runs the optimizer as far as the evaluations of the host reach.
    fn advance(
        &mut self,
        problem: &Arc<Problem>,
        evaluations: &Shared,
        stop: bool,
    ) -> Result<Progress, FitError>;

    /// The cost at the start and after every step it completed, see [`Fit::trace`].
    fn trace(&self) -> &[f64];
}

/// The trust region or the evolution of a fit with its polish.
struct Driven(Driver);

impl Run for Driven {
    fn advance(
        &mut self,
        _: &Arc<Problem>,
        evaluations: &Shared,
        stop: bool,
    ) -> Result<Progress, FitError> {
        let mut objective = Asked { evaluations };
        match self.0.advance(&mut objective, &mut || None) {
            Ok(minimum) => Ok(Progress::Ended(Ended::of(minimum))),
            Err(Missed::Failed(error)) => Err(error),
            Err(Missed::Pending) if stop => {
                // a fit which is stopped ends at the step before the one which misses a
                // simulation, or evaluates the residuals of the point it ends at
                let mut told = lock(evaluations);
                told.steps += 1;
                told.missed.clear();
                drop(told);
                if let Some(minimum) = self.0.halt(Halt::Stopped) {
                    return Ok(Progress::Ended(Ended::of(minimum)));
                }
                let mut objective = Asked { evaluations };
                match self.0.advance(&mut objective, &mut || None) {
                    Ok(minimum) => Ok(Progress::Ended(Ended::of(minimum))),
                    Err(Missed::Failed(error)) => Err(error),
                    Err(Missed::Pending) => Ok(Progress::Missing),
                }
            }
            Err(Missed::Pending) => {
                // the step which misses an evaluation runs again once the host told it
                lock(evaluations).steps += 1;
                Ok(Progress::Missing)
            }
        }
    }

    fn trace(&self) -> &[f64] {
        self.0.trace()
    }
}

/// The Levenberg-Marquardt of basin, which runs again from its start on every attempt: its
/// solver neither clones nor encodes, so it has no checkpoint the optimizers of [`Stepped`]
/// resume from, and an attempt repeats the arithmetic of every step before it, though none of
/// the simulations, as every evaluation of the run is kept. It takes few steps, each of a
/// jacobian of the differences, so its arithmetic stays small next to its simulations.
///
/// basin 4.1 gives `BoundedLevenbergMarquardt` neither `Clone` nor serde; once it does
/// (jolars/basin#164) it can resume from a checkpoint as [`Stepped`] does.
struct Marquardt {
    settings: Settings,
    start: Vec<f64>,
    /// The trace of its last attempt, whose steps are the ones of every attempt before it.
    trace: Vec<f64>,
}

impl Marquardt {
    /// The end of the optimizer at a state, with the termination of its report.
    fn ended(
        state: &PointState<Vec<f64>, f64>,
        termination: Termination<f64>,
        stage: TerminationStage,
        trace: &[f64],
    ) -> Progress {
        let counts: EvalCounts = *state.counts();
        let report = TerminationReport::new(termination, stage, state.iter());
        Progress::Ended(Ended {
            x: state.param().clone(),
            residuals: None,
            iterations: state.iter(),
            evaluations: counts.residual_evals.max(counts.cost_evals),
            jacobians: counts.jacobian_evals,
            status: crate::misfit::status(&report),
            polish_status: None,
            trace: trace.to_vec(),
        })
    }

    /// A step which misses evaluations: the host is asked for them, or, for a fit which is
    /// stopped, the optimizer ends at the state before the step.
    fn missing(
        before: Option<PointState<Vec<f64>, f64>>,
        evaluations: &Shared,
        trace: &[f64],
    ) -> Progress {
        match before {
            None => Progress::Missing,
            Some(state) => {
                lock(evaluations).missed.clear();
                let termination =
                    Termination::Application(ApplicationStop::new("the fit was stopped"));
                Marquardt::ended(&state, termination, TerminationStage::Boundary, trace)
            }
        }
    }
}

impl Run for Marquardt {
    fn advance(
        &mut self,
        problem: &Arc<Problem>,
        evaluations: &Shared,
        stop: bool,
    ) -> Result<Progress, FitError> {
        // the test of the cost relative to the misfit, in place of basin's own where the
        // residuals carry constants
        let change = CostChange::of(&self.settings, problem.data_rows());
        let settings = CostChange::basin_settings(&self.settings, change.as_ref());
        let solver = levenberg_marquardt!(&settings);
        let state: PointState<Vec<f64>, f64> = solver.seed(&self.start);
        self.trace.clear();
        attempt(
            solver,
            state,
            self.settings.max_iterations,
            (problem, evaluations),
            stop,
            &mut self.trace,
            change,
        )
    }

    fn trace(&self) -> &[f64] {
        &self.trace
    }
}

/// An attempt of the Levenberg-Marquardt from its start, as far as the evaluations of the host
/// reach, noting the cost of its state at the start and at the boundary of every step in
/// `trace`, as the check of a stop of the batch sees them, where the test of the cost relative
/// to the misfit (`change`) runs as well.
fn attempt<So>(
    mut solver: So,
    mut state: PointState<Vec<f64>, f64>,
    max_iterations: u64,
    (problem, evaluations): (&Arc<Problem>, &Shared),
    stop: bool,
    trace: &mut Vec<f64>,
    mut change: Option<CostChange>,
) -> Result<Progress, FitError>
where
    So: Solver<Told, PointState<Vec<f64>, f64>, Error = ConstraintSolveError<Pending>>,
{
    let mut wrapped = Wrapped::new(Told::new(problem, evaluations));
    // the start of the attempt, initialized as `Executor::into_stepper` initializes it
    state.reset_selection();
    solver.reset_convergence();
    let outcome = match solver.init(&mut wrapped, &mut state) {
        Ok(outcome) => outcome,
        Err(error) => {
            missed(error)?;
            return Ok(Progress::Missing);
        }
    };
    if !lock(evaluations).missed.is_empty() {
        return Ok(Progress::Missing);
    }
    state.mirror(wrapped.counts());
    state.publish_selection();
    // a stop of the initialization ends the run before the checks of the first boundary
    if let SolverInit::Stopped {
        termination,
        resumable,
    } = outcome
    {
        return Ok(Marquardt::ended(
            &state,
            termination,
            TerminationStage::Initialization { resumable },
            trace,
        ));
    }
    loop {
        record(trace, state.iter(), current_cost(&state));
        // the boundary of a step, as `step_once` of the executor of basin checks it: the
        // iteration limit, the stops of the application (the test of the misfit, which the
        // batch runs with the check of a stop), then the convergence of the solver
        if state.iter() >= max_iterations {
            let limit = ExecutionLimit::Iterations {
                observed: state.iter(),
                limit: max_iterations,
            };
            return Ok(Marquardt::ended(
                &state,
                Termination::Limit(vec![limit]),
                TerminationStage::Boundary,
                trace,
            ));
        }
        if let Some(stop) = change.as_mut().and_then(|change| {
            change.check_told(&state, |x| {
                lock(evaluations).residuals.get(&key(x)).cloned()
            })
        }) {
            return Ok(Marquardt::ended(
                &state,
                Termination::Application(stop),
                TerminationStage::Boundary,
                trace,
            ));
        }
        if let Some(termination) = solver.check_convergence(&wrapped, &state) {
            return Ok(Marquardt::ended(
                &state,
                termination,
                TerminationStage::Boundary,
                trace,
            ));
        }
        // a step updates the state in place, which a step that misses an evaluation leaves
        // half done: a fit which is stopped ends at the state before it
        let before = stop.then(|| state.clone());
        lock(evaluations).steps += 1;
        let step = match solver.next_iter(&mut wrapped, &mut state) {
            Ok(step) => step,
            Err(error) => {
                missed(error)?;
                return Ok(Marquardt::missing(before, evaluations, trace));
            }
        };
        if !lock(evaluations).missed.is_empty() {
            return Ok(Marquardt::missing(before, evaluations, trace));
        }
        let (completed, termination) = (step.completed, step.termination);
        state.mirror(wrapped.counts());
        if completed {
            state.increment_iter();
        }
        state.publish_selection();
        if let Some(termination) = termination {
            record(trace, state.iter(), current_cost(&state));
            return Ok(Marquardt::ended(
                &state,
                termination,
                TerminationStage::Step { completed },
                trace,
            ));
        }
    }
}

/// The cost of a point whose residuals a host has not told yet, which a population which asks
/// for all of its members together is given in the meantime: the cost of a point whose every
/// residual failed. The step is abandoned once it ends.
fn placeholder(problem: &Problem) -> f64 {
    0.5 * problem.n_residuals() as f64 * crate::FAILED_RESIDUAL * crate::FAILED_RESIDUAL
}

/// The problem of a step of an optimizer of basin besides the Levenberg-Marquardt: the cost of
/// the fit of the evaluations of the host and its gradient `Jᵀ r`, as the batch evaluates them
/// ([`crate::solvers`]).
///
/// An optimizer which evaluates a population (`collect`) is given a placeholder for every
/// member the host has not told, so that the step goes on to its end and every member of the
/// generation is asked for together; any other misses its first point.
struct Minimized {
    told: Told,
    collect: bool,
}

impl Minimized {
    /// The residuals of a point as the optimizers see them, or a miss.
    fn residuals(&self, x: &[f64]) -> Option<Vec<f64>> {
        let mut evaluations = lock(&self.told.evaluations);
        if let Some(residuals) = evaluations.residuals.get(&key(x)) {
            return Some(crate::solvers::finite(residuals.clone()));
        }
        evaluations.miss(Wanted::Residuals(x.to_vec()));
        None
    }
}

impl CostFunction for Minimized {
    type Param = Vec<f64>;
    type Output = f64;
    type Error = Pending;

    fn cost(&self, x: &Vec<f64>) -> Result<f64, Pending> {
        match self.residuals(x) {
            Some(residuals) => Ok(0.5 * crate::loss::dot(&residuals, &residuals)),
            None if self.collect => Ok(placeholder(&self.told.problem)),
            None => Err(Pending),
        }
    }
}

impl Gradient for Minimized {
    type Gradient = Vec<f64>;

    /// The gradient out of the residuals and the jacobian of the differences of a point,
    /// asked for together as the residuals and the jacobian of the Levenberg-Marquardt are.
    fn gradient(&self, x: &Vec<f64>) -> Result<Vec<f64>, Pending> {
        self.cost_and_gradient(x).map(|(_, gradient)| gradient)
    }

    fn cost_and_gradient(&self, x: &Vec<f64>) -> Result<(f64, Vec<f64>), Pending> {
        let (residuals, jacobian) = {
            let k = key(x);
            let mut evaluations = lock(&self.told.evaluations);
            match (evaluations.residuals.get(&k), evaluations.jacobians.get(&k)) {
                (Some(residuals), Some(jacobian)) => (residuals.clone(), jacobian.clone()),
                _ => {
                    evaluations.miss(Wanted::Residuals(x.clone()));
                    evaluations.miss(Wanted::Jacobian(x.clone()));
                    return Err(Pending);
                }
            }
        };
        let residuals = crate::solvers::finite(residuals);
        let cost = 0.5 * crate::loss::dot(&residuals, &residuals);
        Ok((
            cost,
            crate::solvers::gradient_of(jacobian, &residuals, x.len()),
        ))
    }
}

impl Constraints for Minimized {
    type Set = ConstraintSet<BoxBounds<Vec<f64>>>;

    fn constraints(&self) -> <Self::Set as ConstraintDescription>::Borrowed<'_> {
        self.told.constraints()
    }
}

/// The end of an optimizer of basin at a state: its best point, with the termination of its
/// report, as the batch reports it.
fn ended_at<S>(
    state: &S,
    counts: EvalCounts,
    report: &TerminationReport<f64>,
    trace: &[f64],
) -> Progress
where
    S: State<Param = Vec<f64>, Float = f64>,
{
    Progress::Ended(Ended {
        x: best_param(state).clone(),
        residuals: None,
        iterations: state.iter(),
        evaluations: counts.cost_evals + counts.residual_evals,
        jacobians: counts.gradient_evals + counts.jacobian_evals,
        status: crate::misfit::status(report),
        polish_status: None,
        trace: trace.to_vec(),
    })
}

/// The limits of a run of basin: the ones of the batch but its time, as a module of
/// `wasm32-unknown-unknown` has no clock; a host stops a fit by its own ([`Asking::stop`]).
#[derive(Clone, Copy)]
struct Limits {
    iterations: u64,
    evaluations: Option<u64>,
}

/// An optimizer of basin besides the Levenberg-Marquardt ([`crate::solvers`]), run step by step
/// as the executor of the batch runs it ([`Executor::into_stepper`]), every ask from the exact
/// checkpoint of the last step it completed ([`Course`]).
struct Stepped {
    settings: Settings,
    start: Vec<f64>,
    /// The index of the run, which the seed of a stochastic optimizer derives from.
    run: u64,
    course: Course,
}

impl Run for Stepped {
    fn advance(
        &mut self,
        problem: &Arc<Problem>,
        evaluations: &Shared,
        stop: bool,
    ) -> Result<Progress, FitError> {
        let told = Told::new(problem, evaluations);
        let course = &mut self.course;
        // the test of the cost relative to the misfit, in place of basin's own where the
        // residuals carry constants, from the start of the run and then from its checkpoint
        if course.checkpoint.is_none() {
            course.change = CostChange::of(&self.settings, problem.data_rows());
        }
        let settings = &CostChange::basin_settings(&self.settings, course.change.as_ref());
        let sigma = crate::solvers::sigma_of(&told.lower, &told.upper);
        // the optimizers whose step evaluates a generation whose members do not depend on
        // each other
        let collect = matches!(
            settings.algorithm,
            Algorithm::CmaEs(_) | Algorithm::ParticleSwarm(_) | Algorithm::Direct(_)
        );
        let minimized = Minimized { told, collect };
        let limits = Limits {
            iterations: settings.max_iterations,
            evaluations: settings.max_evaluations,
        };
        macro_rules! go {
            ($solver:expr, from $from:expr) => {{
                let solver = $solver;
                let state = InitialState::<Vec<f64>>::seed(&solver, &$from.to_vec());
                course.advance(minimized, solver, state, limits, evaluations, stop)
            }};
            ($solver:expr, state $state:expr) => {
                course.advance(minimized, $solver, $state, limits, evaluations, stop)
            };
        }
        // a host is asked for the members of a generation in their order
        macro_rules! serial {
            ($solver:expr) => {
                $solver
            };
        }
        crate::solvers::basin_solver!(settings, self.run, sigma, &self.start, go, serial)
    }

    fn trace(&self) -> &[f64] {
        &self.course.trace
    }
}

/// Where an optimizer of basin is: the exact checkpoint of the boundary of the last step it
/// completed and its trace.
///
/// A step which misses an evaluation is abandoned, and the next ask runs it again from the
/// checkpoint, so the optimizer runs every step it completes once and the step it misses in
/// once more per ask. The solvers of basin do not clone: the checkpoint is encoded as basin
/// encodes its exact checkpoints (postcard), which keeps every bit of the solver, of its state
/// and of the stream of a stochastic one, so the steps after it are the ones of a run which
/// was never interrupted.
#[derive(Default)]
struct Course {
    /// The solver, the state and the counts of the evaluations of the optimizer at the
    /// boundary of the last step it completed, `None` until it evaluated its start.
    checkpoint: Option<Vec<u8>>,
    /// The test of the cost relative to the misfit at the checkpoint, which runs with the
    /// stops of the executor as it does on the batch.
    change: Option<CostChange>,
    /// The cost at the start and at the boundary of every step it completed, as the check of
    /// a stop of the batch sees it.
    trace: Vec<f64>,
}

impl Course {
    /// Runs the optimizer from its checkpoint, or from its start (`solver` and `state`, the
    /// ones of the settings, which a checkpoint replaces) before it has one, as far as the
    /// evaluations of the host reach.
    fn advance<P, So, S>(
        &mut self,
        problem: P,
        solver: So,
        state: S,
        limits: Limits,
        evaluations: &Shared,
        stop: bool,
    ) -> Result<Progress, FitError>
    where
        So: Solver<P, S, Error = ConstraintSolveError<Pending>> + Serialize + DeserializeOwned,
        S: State<Param = Vec<f64>, Float = f64> + CountsMirror + Serialize + DeserializeOwned,
    {
        // the test of the misfit as it was at the checkpoint: a boundary which a step after it
        // saw again tests nothing again
        let change = Arc::new(Mutex::new(self.change.clone()));
        let test = {
            let change = Arc::clone(&change);
            let evaluations = Arc::clone(evaluations);
            move |state: &S| -> Option<ApplicationStop> {
                change
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .as_mut()
                    .and_then(|change| {
                        change.check_told(state, |x| {
                            lock(&evaluations)
                                .residuals
                                .get(&key(x))
                                .map(|residuals| crate::solvers::finite(residuals.clone()))
                        })
                    })
            }
        };
        let mut executor = match &self.checkpoint {
            Some(checkpoint) => Executor::resume_from_checkpoint(problem, restore(checkpoint)?),
            None => Executor::new(problem, solver, state),
        }
        .max_iter(limits.iterations)
        .stop_when(test);
        if let Some(limit) = limits.evaluations {
            executor = executor.max_evaluations(EvaluationKind::Cost, limit);
        }
        let missed_any = || !lock(evaluations).missed.is_empty();
        let mut stepper = match executor.into_stepper() {
            Ok(stepper) => stepper,
            Err(_) if missed_any() => return Ok(Progress::Missing),
            Err(error) => {
                missed(error)?;
                return Ok(Progress::Missing);
            }
        };
        if missed_any() {
            return Ok(Progress::Missing);
        }
        if self.checkpoint.is_none() {
            record(
                &mut self.trace,
                stepper.state().iter(),
                best_cost(stepper.state()),
            );
            self.keep(&stepper, evaluations, &change)?;
        }
        loop {
            lock(evaluations).steps += 1;
            match stepper.step() {
                Ok(_) if missed_any() => {
                    return self.missing::<So, S>(evaluations, stop);
                }
                Ok(StepOutcome::Continue) => {
                    let state = stepper.state();
                    record(&mut self.trace, state.iter(), best_cost(state));
                    self.keep(&stepper, evaluations, &change)?;
                }
                Ok(StepOutcome::Stopped(report)) => {
                    let state = stepper.state();
                    record(&mut self.trace, state.iter(), best_cost(state));
                    return Ok(ended_at(state, *stepper.counts(), &report, &self.trace));
                }
                Err(_) if missed_any() => {
                    return self.missing::<So, S>(evaluations, stop);
                }
                Err(error) => {
                    missed(error)?;
                    return self.missing::<So, S>(evaluations, stop);
                }
            }
        }
    }

    /// Keeps the optimizer at the boundary of a step it completed as its checkpoint, with the
    /// test of the misfit as it is there, and drops the evaluations before it: the steps after
    /// it need none of them, but its point and its best point, whose residuals the run ends
    /// with and the test of the misfit reads.
    fn keep<P, So, S>(
        &mut self,
        stepper: &Stepper<P, S, So>,
        evaluations: &Shared,
        change: &Mutex<Option<CostChange>>,
    ) -> Result<(), FitError>
    where
        So: Solver<P, S> + Serialize,
        S: State<Param = Vec<f64>, Float = f64> + CountsMirror + Serialize,
    {
        let state = stepper.state();
        let checkpoint = postcard::to_allocvec(&(stepper.solver(), state, stepper.counts()))
            .map_err(|error| {
                FitError::Optimizer(format!("could not keep the checkpoint of a step: {error}"))
            })?;
        self.checkpoint = Some(checkpoint);
        self.change = change
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let kept = [key(state.param()), key(best_param(state))];
        let mut told = lock(evaluations);
        told.residuals.retain(|at, _| kept.contains(at));
        told.jacobians.retain(|at, _| kept.contains(at));
        Ok(())
    }

    /// A step which misses evaluations: the host is asked for them, or, for a fit which is
    /// stopped, the optimizer ends at its checkpoint, the boundary before the step.
    fn missing<So, S>(&self, evaluations: &Shared, stop: bool) -> Result<Progress, FitError>
    where
        So: DeserializeOwned,
        S: State<Param = Vec<f64>, Float = f64> + DeserializeOwned,
    {
        let Some(checkpoint) = self.checkpoint.as_ref().filter(|_| stop) else {
            return Ok(Progress::Missing);
        };
        let (_, state, counts) = restore::<So, S>(checkpoint)?.into_parts();
        lock(evaluations).missed.clear();
        let termination = Termination::Application(ApplicationStop::new("the fit was stopped"));
        let report = TerminationReport::new(termination, TerminationStage::Boundary, state.iter());
        Ok(ended_at(&state, counts, &report, &self.trace))
    }
}

/// The optimizer of a checkpoint which [`Course::keep`] encoded.
fn restore<So, S>(checkpoint: &[u8]) -> Result<Checkpoint<So, S>, FitError>
where
    So: DeserializeOwned,
    S: DeserializeOwned,
{
    let (solver, state, counts): (So, S, EvalCounts) =
        postcard::from_bytes(checkpoint).map_err(|error| {
            FitError::Optimizer(format!(
                "could not resume from the checkpoint of a step: {error}"
            ))
        })?;
    Ok(Checkpoint::from_parts(solver, state, counts))
}

/// The phase of a fit.
enum Phase {
    /// The tables of the conditions at the start are asked for, against which the definition
    /// is resolved.
    Opening(Box<Opening>),
    /// An optimizer runs.
    Running,
    /// The optimizer ended at a point whose residuals are asked for.
    Ending,
    /// The fit is done.
    Done,
}

/// A fit whose simulations a host runs: the optimizers of [`Problem::optimize`], driven
/// ask/tell.
///
/// ```text
/// let mut fit = Asking::open(opening, settings, starts)?;   // or Asking::new(problem, settings, from)
/// loop {
///     match fit.ask()? {
///         Ask::Simulate(simulations) => fit.tell(simulate(simulations))?,
///         Ask::Observe(question) => fit.tell_observed(observe(question))?,
///         Ask::Done(fit) => break fit,
///     }
/// }
/// ```
///
/// The fit is the one the batch gives, to the bit when the host simulates as the engine of the
/// batch does: the same optimizer, the same evaluations in the same order, the same counts of
/// iterations and evaluations; its time is the host's to measure, [`Fit::seconds`] is zero.
pub struct Asking {
    settings: Settings,
    phase: Phase,
    problem: Option<Arc<Problem>>,
    /// The starts of the runs, the values of the parameters on the linear scale; the start of
    /// the parameters when it is empty.
    starts: Vec<Vec<f64>>,
    /// The points of the runs, once the problem is resolved.
    points: Vec<Vec<f64>>,
    evaluations: Shared,
    run: Option<Box<dyn Run>>,
    ended: Option<Ended>,
    /// The fits of the runs which ended, in the order of their starts.
    runs: Vec<Fit>,
    /// Why every run of `runs` failed, `None` for a run which ended, see [`Asking::messages`].
    messages: Vec<Option<String>>,
    /// The fit which the next ask answers with, once its last run failed.
    done: Option<Fit>,
    /// The error of the host while the fit opened, before any run started, which every ask
    /// answers with: an error of the fit, see [`Asking::fail`].
    failed_open: Option<String>,
    /// The simulations of the last ask, which the next tell answers.
    asked: Vec<Simulation>,
    /// The values of the varying targets of each of them, as the key of its output.
    asked_at: Vec<Key>,
    /// The evaluations those simulations are for.
    wanted: Vec<Wanted>,
    /// The evaluations whose simulations were told and whose observables of the host the host
    /// is asked for, see [`Ask::Observe`].
    observing: Option<Observing>,
    stopped: bool,
    /// The number of its first run in a fit of several runs, see [`Asking::numbered_from`].
    first_run: u64,
}

/// An evaluation whose simulations were told: the values of its varying targets and the outputs
/// of its conditions.
type ToldEvaluation = (Vec<f64>, Vec<Option<Vec<f64>>>);

/// Evaluations which wait for the answer of the host to their question.
struct Observing {
    /// The evaluations the optimizer wants.
    wanted: Vec<Wanted>,
    /// The values of the varying targets of every evaluation of them, in their order, and the
    /// outputs of its conditions.
    evaluations: Vec<ToldEvaluation>,
    /// The question of the host of those evaluations.
    question: HostObservables,
}

impl std::fmt::Debug for Asking {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Asking")
            .field("asked", &self.asked.len())
            .field("runs", &self.runs.len())
            .field("stopped", &self.stopped)
            .finish_non_exhaustive()
    }
}

impl Asking {
    /// A fit of a definition which is still to be resolved: its first ask is the simulations of
    /// its conditions at the start ([`Opening::simulations`]), and it runs from every start of
    /// `starts` (the values of the parameters on the linear scale, a start of a request
    /// `fit/1`), from the start of its parameters when it is empty.
    #[must_use]
    pub fn open(opening: Opening, settings: Settings, starts: Vec<Vec<f64>>) -> Asking {
        let mut asking = Asking::with(Phase::Opening(Box::new(opening)), None, settings);
        asking.starts = starts;
        asking
    }

    /// A fit of a problem resolved on the tables of a host ([`Opening::resolve`]), from a point
    /// of the search space.
    ///
    /// # Errors
    ///
    /// A point which is not one value per parameter of the problem, and a problem whose
    /// conditions derive values of the host ([`crate::ASK_DERIVE`]).
    pub fn new(problem: Problem, settings: Settings, from: &[f64]) -> Result<Asking, FitError> {
        if problem.derives() {
            return Err(FitError::Request(crate::ASK_DERIVE.to_string()));
        }
        if from.len() != problem.parameters().len() {
            return Err(FitError::Optimizer(format!(
                "was started at {} values of the {} parameters of the fit",
                from.len(),
                problem.parameters().len()
            )));
        }
        crate::optimize::check(&settings, &problem)?;
        let mut asking = Asking::with(Phase::Running, Some(Arc::new(problem)), settings);
        asking.points = vec![from.to_vec()];
        Ok(asking)
    }

    fn with(phase: Phase, problem: Option<Arc<Problem>>, settings: Settings) -> Asking {
        Asking {
            settings,
            phase,
            problem,
            starts: Vec::new(),
            points: Vec::new(),
            evaluations: Shared::default(),
            run: None,
            ended: None,
            runs: Vec::new(),
            messages: Vec::new(),
            done: None,
            failed_open: None,
            asked: Vec::new(),
            asked_at: Vec::new(),
            wanted: Vec::new(),
            observing: None,
            stopped: false,
            first_run: 0,
        }
    }

    /// The fit as the runs of a larger fit from its run `run` on: a host which runs every start
    /// of a fit as an asking of its own numbers them, so that the run `k` of a differential
    /// evolution draws from the stream of run `k` of the seed, as it does in one asking of
    /// every start, and not the population of run 0 in every start.
    #[must_use]
    pub fn numbered_from(mut self, run: u64) -> Asking {
        self.first_run = run;
        self
    }

    /// The problem of the fit, once its definition is resolved.
    #[must_use]
    pub fn problem(&self) -> Option<&Problem> {
        self.problem.as_deref()
    }

    /// The fits of the runs which ended, in the order of their starts: every run once the fit is
    /// done.
    #[must_use]
    pub fn runs(&self) -> &[Fit] {
        &self.runs
    }

    /// The cost of the point of the optimizer of the run in progress at its start and after
    /// every step it completed, as far as the host told its evaluations, see [`Fit::trace`]; a
    /// host reads it after a tell and an ask to report the progress of the run. Empty before
    /// the run evaluated its start and between two runs.
    #[must_use]
    pub fn trace(&self) -> &[f64] {
        match (&self.run, &self.ended) {
            (Some(run), _) => run.trace(),
            (None, Some(ended)) => &ended.trace,
            (None, None) => &[],
        }
    }

    /// Why every run of [`Asking::runs`] failed, in their order: the error of a run of the status
    /// [`crate::FAILED_RUN`], `None` for a run which ended. A run fails with an error of its own,
    /// of its optimizer, of a simulation which failed otherwise than its integration, or of the
    /// host ([`Asking::fail`]), as a run of the batch does (`fit_reporting_runs`), and the other
    /// runs go on.
    #[must_use]
    pub fn messages(&self) -> &[Option<String>] {
        &self.messages
    }

    /// Fails the run whose evaluations the host was asked for: the host could not answer them,
    /// e.g. its function of the observables raised, as a function of the host of the batch which
    /// fails fails its run. The run stays at its start with the error, the fit goes on with the
    /// next run, and the next ask answers with the fit once it was the last one. An error of the
    /// host while the fit opens, before any run started, is an error of the fit, which every
    /// ask answers with.
    pub fn fail(&mut self, message: &str) {
        let failure = format!("the host failed: {message}");
        if self.problem.is_none() || matches!(self.phase, Phase::Opening(_)) {
            self.asked.clear();
            self.asked_at.clear();
            self.failed_open = Some(failure);
            return;
        }
        self.fail_run(&FitError::Request(failure));
    }

    /// The values of the parameters a run starts from as a request gives them, the start of
    /// the parameters for a fit of no starts, as the runs of the batch report them.
    fn start_values(&self, problem: &Problem, index: usize) -> Vec<f64> {
        match self.starts.get(index) {
            Some(start) => start.clone(),
            None => problem.parameters().iter().map(|p| p.start).collect(),
        }
    }

    /// The run in progress failed with an error of its own.
    fn fail_run(&mut self, error: &FitError) {
        let Some(problem) = self.problem.clone() else {
            return;
        };
        if matches!(self.phase, Phase::Done | Phase::Opening(_)) {
            return;
        }
        let index = self.runs.len();
        let x = self.points[index].clone();
        self.runs.push(Fit {
            // the start as it was given, as the batch reports a failed run
            values: self.start_values(&problem, index),
            cost: f64::INFINITY,
            residuals: Vec::new(),
            x,
            iterations: 0,
            evaluations: 0,
            jacobians: 0,
            status: crate::FAILED_RUN.to_string(),
            polish_status: None,
            seconds: 0.0,
            trace: Vec::new(),
        });
        self.messages.push(Some(error.to_string()));
        self.run = None;
        self.ended = None;
        self.asked.clear();
        self.asked_at.clear();
        self.wanted.clear();
        self.observing = None;
        let mut told = lock(&self.evaluations);
        told.residuals.clear();
        told.jacobians.clear();
        told.missed.clear();
        drop(told);
        if self.runs.len() < self.points.len() && !self.stopped {
            self.phase = Phase::Running;
        } else {
            self.phase = Phase::Done;
            self.done = Some(self.best());
        }
    }

    /// The best of the runs: the lowest cost of the ones which did not fail, the first run where
    /// every run failed, as the batch answers.
    fn best(&self) -> Fit {
        let mut best: Option<&Fit> = None;
        for (fit, message) in self.runs.iter().zip(&self.messages) {
            if message.is_none() && best.is_none_or(|best| fit.cost < best.cost) {
                best = Some(fit);
            }
        }
        best.or(self.runs.first()).cloned().expect("a run")
    }

    /// The start of every run, the values of the parameters on the linear scale as a request
    /// gives them, the start of the parameters for a fit of no starts; empty before the problem
    /// is resolved.
    #[must_use]
    pub fn starts(&self) -> Vec<Vec<f64>> {
        match &self.problem {
            None => Vec::new(),
            Some(problem) => (0..self.points.len())
                .map(|index| self.start_values(problem, index))
                .collect(),
        }
    }

    /// The steps the optimizers of the fit ran so far, over all of its runs, counting a step
    /// once more for every ask it missed an evaluation in. An optimizer resumes from the step
    /// it completed last, so the steps grow with the iterations of the fit and its asks; the
    /// Levenberg-Marquardt runs again from its start, so its steps grow with their square.
    #[must_use]
    pub fn steps(&self) -> u64 {
        lock(&self.evaluations).steps
    }

    /// The evaluations the fit keeps, the residuals and the jacobians of points the host told:
    /// the ones of the step in progress and of the point of its optimizer, so that the memory
    /// of a fit stays within the evaluations of a step, however many steps it takes; every one
    /// of the run of the Levenberg-Marquardt, which runs again from its start.
    #[must_use]
    pub fn kept(&self) -> usize {
        let told = lock(&self.evaluations);
        told.residuals.len() + told.jacobians.len()
    }

    /// Stops the fit: it takes the steps whose simulations were told and ends before the first
    /// which needs a simulation more, at the point it reached, as a [`crate::Stop`] stops a fit
    /// on the batch; the ask after a stop may still ask for the residuals of that point. A fit
    /// of several starts runs none of the starts after the one it is stopped in.
    pub fn stop(&mut self) {
        self.stopped = true;
    }

    /// What the fit needs next: the simulations of the evaluations its optimizer misses, or the
    /// fit itself.
    ///
    /// A failure of the optimizer of a run fails that run alone ([`crate::FAILED_RUN`]), as on
    /// the batch, and the fit goes on with the next run.
    ///
    /// # Errors
    ///
    /// An ask after the fit is done, a fit whose conditions derive values of the host
    /// ([`crate::ASK_DERIVE`]) and a host which failed while the fit opened ([`Asking::fail`]).
    pub fn ask(&mut self) -> Result<Ask, FitError> {
        if let Some(failure) = &self.failed_open {
            return Err(FitError::Request(failure.clone()));
        }
        if let Some(done) = self.done.take() {
            return Ok(Ask::Done(done));
        }
        if let Some(observing) = &self.observing {
            return Ok(Ask::Observe(observing.question.clone()));
        }
        if !self.asked.is_empty() {
            return Ok(Ask::Simulate(self.asked.clone()));
        }
        if let Phase::Opening(opening) = &self.phase {
            if opening.derives() {
                return Err(FitError::Request(crate::ASK_DERIVE.to_string()));
            }
            self.asked = opening.simulations();
            return Ok(Ask::Simulate(self.asked.clone()));
        }
        let problem = Arc::clone(self.problem.as_ref().expect("a resolved problem"));
        loop {
            match self.phase {
                Phase::Opening(_) => unreachable!("answered above"),
                Phase::Done => {
                    return Err(FitError::Optimizer("is done, and asks nothing".to_string()));
                }
                Phase::Ending => {
                    let ended = self.ended.as_ref().expect("an end");
                    let x = ended.x.clone();
                    let told = lock(&self.evaluations).residuals.get(&key(&x)).cloned();
                    if let Some(residuals) = told {
                        if let Some(done) = self.next_run(&problem, residuals) {
                            return Ok(Ask::Done(done));
                        }
                        continue;
                    }
                    lock(&self.evaluations).miss(Wanted::Residuals(x));
                    return Ok(self.simulations(&problem));
                }
                Phase::Running => {}
            }
            if self.run.is_none() {
                let index = self.runs.len();
                let from = self.points[index].clone();
                self.run = Some(match self.settings.algorithm {
                    Algorithm::LevenbergMarquardt(_) => Box::new(Marquardt {
                        settings: self.settings.clone(),
                        start: from,
                        trace: Vec::new(),
                    }),
                    algorithm if algorithm.of_solvers() => Box::new(Stepped {
                        settings: self.settings.clone(),
                        start: from,
                        run: index as u64,
                        course: Course::default(),
                    }),
                    _ => {
                        let (lower, upper) = problem.bounds();
                        let names: Vec<String> =
                            problem.parameters().iter().map(|p| p.id.clone()).collect();
                        match Driver::new(
                            &self.settings,
                            &from,
                            &lower,
                            &upper,
                            &names,
                            self.first_run + index as u64,
                            crate::trf::Rows::of(&problem),
                        ) {
                            Ok(driver) => Box::new(Driven(driver)),
                            // an error of the run fails it alone
                            Err(error) => {
                                self.fail_run(&error);
                                if let Some(done) = self.done.take() {
                                    return Ok(Ask::Done(done));
                                }
                                continue;
                            }
                        }
                    }
                });
            }
            let run = self.run.as_mut().expect("a run");
            lock(&self.evaluations).missed.clear();
            let progress = match run.advance(&problem, &self.evaluations, self.stopped) {
                Ok(progress) => progress,
                // an error of the run fails it alone
                Err(error) => {
                    self.fail_run(&error);
                    if let Some(done) = self.done.take() {
                        return Ok(Ask::Done(done));
                    }
                    continue;
                }
            };
            match progress {
                Progress::Missing => return Ok(self.simulations(&problem)),
                Progress::Ended(ended) => {
                    self.run = None;
                    match ended.residuals.clone() {
                        Some(residuals) => {
                            self.ended = Some(ended);
                            if let Some(done) = self.next_run(&problem, residuals) {
                                return Ok(Ask::Done(done));
                            }
                        }
                        None => {
                            self.ended = Some(ended);
                            self.phase = Phase::Ending;
                        }
                    }
                }
            }
        }
    }

    /// The end of a run with the residuals of its end: the next run, or the best of the runs
    /// once they all ran or the fit is stopped.
    fn next_run(&mut self, problem: &Problem, residuals: Vec<f64>) -> Option<Fit> {
        let ended = self.ended.take().expect("an end");
        self.messages.push(None);
        let cost = 0.5 * crate::loss::dot(&residuals, &residuals);
        let mut trace = ended.trace;
        record(&mut trace, ended.iterations, cost);
        self.runs.push(Fit {
            values: problem.parameter_values(&ended.x),
            cost,
            trace,
            residuals,
            x: ended.x,
            iterations: ended.iterations,
            evaluations: ended.evaluations,
            jacobians: ended.jacobians,
            status: ended.status,
            polish_status: ended.polish_status,
            seconds: 0.0,
        });
        // a run needs none of the evaluations of the one before it
        let mut told = lock(&self.evaluations);
        told.residuals.clear();
        told.jacobians.clear();
        drop(told);
        if self.runs.len() < self.points.len() && !self.stopped {
            self.phase = Phase::Running;
            return None;
        }
        self.phase = Phase::Done;
        Some(self.best())
    }

    /// The simulations of the evaluations the optimizer missed, each once.
    fn simulations(&mut self, problem: &Problem) -> Ask {
        let wanted = std::mem::take(&mut lock(&self.evaluations).missed);
        let mut seen: HashMap<(usize, Key), ()> = HashMap::new();
        let mut asked = Vec::new();
        let mut asked_at = Vec::new();
        for want in &wanted {
            let points = match want {
                Wanted::Residuals(x) => vec![problem.values(x)],
                Wanted::Jacobian(x) => problem.differences(x).1,
            };
            for values in &points {
                let at = key(values);
                for condition in 0..problem.n_conditions() {
                    if seen.insert((condition, at.clone()), ()).is_none() {
                        asked.push(problem.simulation(condition, values));
                        asked_at.push(at.clone());
                    }
                }
            }
        }
        self.wanted = wanted;
        self.asked = asked;
        self.asked_at = asked_at;
        Ask::Simulate(self.asked.clone())
    }

    /// Takes the results of the simulations of the last ask, in its order: the table of a
    /// simulation, or the error of the engine which failed it.
    ///
    /// A failed integration ([`EngineError::Integration`]) is a point the fit may not take,
    /// whose residuals are [`crate::FAILED_RESIDUAL`], as on the batch; any other failure of the
    /// engine and a table which is not the one of its condition fail the run which asked for
    /// them ([`crate::FAILED_RUN`], [`Asking::messages`]), as on the batch, and the fit goes on
    /// with the next run.
    ///
    /// # Errors
    ///
    /// Results which are not one per simulation of the last ask, a failure at the start which
    /// is no failed integration or does not resolve the definition, and a start which is not
    /// one of the parameters.
    pub fn tell(
        &mut self,
        results: Vec<Result<SimulationResult, EngineError>>,
    ) -> Result<(), FitError> {
        if results.len() != self.asked.len() {
            return Err(FitError::Request(format!(
                "asked for {} simulations and was told {} results",
                self.asked.len(),
                results.len()
            )));
        }
        let asked = std::mem::take(&mut self.asked);
        let asked_at = std::mem::take(&mut self.asked_at);
        if let Phase::Opening(_) = self.phase {
            let Phase::Opening(opening) = std::mem::replace(&mut self.phase, Phase::Running) else {
                unreachable!("matched above")
            };
            let mut tables = Vec::with_capacity(results.len());
            for (simulation, result) in asked.iter().zip(results) {
                tables.push(match result {
                    Ok(table) => Some(table),
                    // a start which does not integrate is a point of the search the fit may
                    // not take, see `Opening::resolve_at`
                    Err(EngineError::Integration { .. }) => None,
                    Err(err) => {
                        return Err(FitError::Condition {
                            at: simulation.condition,
                            message: format!("cannot be simulated at the start of the fit: {err}"),
                        });
                    }
                });
            }
            let problem = opening.resolve_at(&tables)?;
            self.points = problem.start_points(&self.starts)?;
            // the optimizer is refused before its first run asks for a simulation
            crate::optimize::check(&self.settings, &problem)?;
            self.problem = Some(Arc::new(problem));
            return Ok(());
        }
        let problem = Arc::clone(self.problem.as_ref().expect("a resolved problem"));
        // the output of every simulation, by its condition and its values
        let mut outputs: HashMap<(usize, Key), Option<Vec<f64>>> = HashMap::new();
        for ((simulation, at), result) in asked.iter().zip(asked_at).zip(results) {
            let output = match result {
                Ok(table) => match problem.output_of(simulation.condition, &table) {
                    Ok(output) => Some(output),
                    Err(error) => {
                        // a table which is not the one of its condition fails the run
                        self.fail_run(&FitError::Engine(error));
                        return Ok(());
                    }
                },
                Err(EngineError::Integration { .. }) => None,
                // a failure of the engine which is no failed integration fails the run, as
                // on the batch
                Err(err) => {
                    self.fail_run(&FitError::Engine(err));
                    return Ok(());
                }
            };
            outputs.insert((simulation.condition, at), output);
        }
        // the evaluations of the wanted ones, each the values of its varying targets and the
        // outputs of its conditions, in the order of the wanted ones
        let mut evaluations: Vec<ToldEvaluation> = Vec::new();
        for want in &self.wanted {
            let points = match want {
                Wanted::Residuals(x) => vec![problem.values(x)],
                Wanted::Jacobian(x) => problem.differences(x).1,
            };
            for values in points {
                let k = key(&values);
                let mut of = Vec::with_capacity(problem.n_conditions());
                for condition in 0..problem.n_conditions() {
                    of.push(
                        outputs
                            .get(&(condition, k.clone()))
                            .cloned()
                            .ok_or_else(|| {
                                FitError::Request(
                                    "was not told a simulation it asked for".to_string(),
                                )
                            })?,
                    );
                }
                evaluations.push((values, of));
            }
        }
        let wanted = std::mem::take(&mut self.wanted);
        let borrowed: Vec<&[Option<Vec<f64>>]> =
            evaluations.iter().map(|(_, o)| o.as_slice()).collect();
        if let Some(question) = problem.host_question(&borrowed) {
            // the curves of the host wait for its answer, the next ask
            self.observing = Some(Observing {
                wanted,
                evaluations,
                question,
            });
            return Ok(());
        }
        self.complete(&problem, wanted, &evaluations, None);
        Ok(())
    }

    /// Takes the answer of the host to the question of the last ask ([`Ask::Observe`]): the
    /// values of its observables at every point of the question, and the functions which failed
    /// on a point, whose curves there are [`crate::FAILED_RESIDUAL`].
    ///
    /// # Errors
    ///
    /// No question was asked.
    pub fn tell_observed(&mut self, answer: HostObserved) -> Result<(), FitError> {
        let Some(observing) = self.observing.take() else {
            return Err(FitError::Request(
                "asked for no observables of the host: ask() before tell_observed()".to_string(),
            ));
        };
        let problem = Arc::clone(self.problem.as_ref().expect("a resolved problem"));
        let Observing {
            wanted,
            evaluations,
            question,
        } = observing;
        self.complete(&problem, wanted, &evaluations, Some((&question, &answer)));
        Ok(())
    }

    /// Takes the evaluations of the wanted ones, in their order, the curves of the host from
    /// the answer of the host where the fit has them, through the loss of the fit.
    fn complete(
        &mut self,
        problem: &Problem,
        wanted: Vec<Wanted>,
        evaluations: &[ToldEvaluation],
        answered: Option<(&HostObservables, &HostObserved)>,
    ) {
        let mut residuals = evaluations
            .iter()
            .enumerate()
            .map(|(e, (values, outputs))| {
                let mut residuals = problem.residuals_of(values, outputs);
                if let Some((question, answer)) = answered {
                    problem.write_host(&mut residuals, e, outputs, question, answer);
                }
                problem.finish(values, &mut residuals, outputs);
                residuals
            });
        let mut told = lock(&self.evaluations);
        for want in wanted {
            match want {
                Wanted::Residuals(x) => {
                    let of = residuals.next().expect("an evaluation of every wanted one");
                    told.residuals.insert(key(&x), of);
                }
                Wanted::Jacobian(x) => {
                    let (steps, moved) = problem.differences(&x);
                    let of: Vec<Vec<f64>> = (0..moved.len())
                        .map(|_| residuals.next().expect("an evaluation of every wanted one"))
                        .collect();
                    let jacobian = problem.difference_quotient(&steps, &of);
                    told.jacobians.insert(key(&x), jacobian);
                }
            }
        }
    }
}
