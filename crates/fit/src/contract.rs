//! The contract `fit/1`: a fit as a file, which a host writes and the answer it reads back.
//!
//! The request is [`crate::FitRequest`] (`request.rs`, which builds without the feature
//! `native`); this is the answer of a fit and the functions which run one.

use std::sync::Arc;

use rayon::prelude::*;
use sbmlsim_host::LoadedModel;
use serde::{Deserialize, Serialize};

use crate::{
    DEFAULT_MODEL, Derive, FIT_CONTRACT, Fisher, Fit, FitError, FitRequest, Identifiability,
    JacobianChoice, Observe, Problem, Profile, Stop, fisher, profiles,
};

/// A start of a fit: the values of its parameters as a caller gave them and the point of the
/// search space they are.
struct Start {
    values: Vec<f64>,
    point: Vec<f64>,
}
/// What a fit found.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct FitAnswer {
    /// The contract, [`FIT_CONTRACT`].
    pub contract: String,
    /// Why the optimizer of the best run stopped, one name of its statuses, of an evolution the
    /// one of its population ([`crate::CONVERGED`] are the ones which converged).
    pub status: String,
    /// Why the polish of the evolution of the best run stopped, a status of the trust region;
    /// absent without a polish.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub polish_status: Option<String>,
    /// Half the sum of the squares of the residuals of the optimum.
    pub cost: f64,
    /// The parameters of the optimum.
    pub parameters: Vec<FittedParameter>,
    /// The iterations the optimizer of the best run took.
    pub iterations: u64,
    /// The evaluations of the objective it took.
    pub evaluations: u64,
    /// The jacobians it took.
    pub jacobians: u64,
    /// The simulations every run of the fit ran together, and the ones of the profiles of its
    /// identifiability: what the fit cost the engine.
    pub simulations: u64,
    /// The conditions whose forward sensitivities failed to integrate in a jacobian of the
    /// fit where their simulation did not, whose rows took the central differences instead
    /// ([`crate::Problem::sensitivity_fallbacks`]), once per jacobian; absent for none.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub sensitivity_fallbacks: u64,
    /// Where the jacobian of a step came from: `"sensitivities"`, `"difference_quotient"` or
    /// `"central_differences"`, which `"auto"` of the request resolves to.
    pub jacobian: JacobianChoice,
    /// The time every run of the fit took together, without the identifiability of its
    /// optimum, which every profile of [`FitAnswer::profiles`] carries its own share of.
    pub seconds: f64,
    /// The residuals of the optimum: the rows of the curves of the request, in their order,
    /// and then the rows of its priors.
    pub residuals: Vec<f64>,
    /// Every run of the fit, in the order of its starts.
    pub runs: Vec<RunAnswer>,
    /// The profiles of the likelihood of the parameters, when the fit asked for them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profiles: Vec<Profile>,
    /// The Fisher information of the optimum, when the fit asked for it; of the posterior for
    /// a fit which carries priors, see [`Fisher::information`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fisher: Option<Fisher>,
}

/// Whether a count is none, which its field of an answer leaves out.
fn is_zero(count: &u64) -> bool {
    *count == 0
}

/// A parameter of the optimum of a fit.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct FittedParameter {
    /// The id of the parameter.
    pub id: String,
    /// Its value, on the linear scale, which the model sees.
    pub value: f64,
    /// Its value in the space the optimizer searched.
    pub x: f64,
}

/// One run of a fit, from one of its starts.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RunAnswer {
    /// The point the run started from, the values of the parameters.
    pub start: Vec<f64>,
    /// The values of the parameters it ended at.
    pub values: Vec<f64>,
    /// Half the sum of the squares of its residuals there.
    pub cost: f64,
    /// Why its optimizer stopped, one name of its statuses, of an evolution the one of its
    /// population.
    pub status: String,
    /// Why the polish of its evolution stopped; absent without a polish.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub polish_status: Option<String>,
    /// The iterations it took.
    pub iterations: u64,
    /// The evaluations of the objective it took.
    pub evaluations: u64,
    /// The jacobians it took.
    pub jacobians: u64,
    /// Where they came from: `"sensitivities"`, `"difference_quotient"` or
    /// `"central_differences"`, which `"auto"` of the request resolves to, the same for every
    /// run of a fit.
    pub jacobian: JacobianChoice,
    /// The time it took.
    pub seconds: f64,
    /// Why the run failed, for a run of the status [`crate::FAILED_RUN`]: the error of its optimizer
    /// or of its evaluations, e.g. a function of the host which raised; absent for every run
    /// which ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// Runs a fit of the contract `fit/1` against a model and answers what it found.
///
/// The threads of the batch of an evaluation are the ones given, else the ones of the
/// request, else the CPUs of the machine.
///
/// # Errors
///
/// If the request is of another contract or does not resolve (a curve of a condition the fit
/// has not, a start which is not its parameters), if the problem is refused
/// ([`Problem::new`]) or if the engine fails ([`Problem::residuals`]).
pub fn fit(
    request: &FitRequest,
    model: Arc<LoadedModel>,
    threads: Option<usize>,
) -> Result<FitAnswer, FitError> {
    fit_with(request, model, threads, &Stop::new())
}

/// The problem of a fit of the contract `fit/1`, resolved against a model and the pool of
/// its batch, for a caller whose optimizer is its own ([`Problem::residuals`],
/// [`Problem::jacobian`]).
///
/// The starts and the identifiability of the request are none of it: they belong to a run of
/// the fit, which [`fit`] does.
///
/// # Errors
///
/// As [`fit`], without the ones of a run.
pub fn problem_of(
    request: &FitRequest,
    model: Arc<LoadedModel>,
    threads: Option<usize>,
) -> Result<Problem, FitError> {
    problem_of_models(request, vec![(DEFAULT_MODEL.to_string(), model)], threads)
}

/// The problem of a request of `fit/1` of several models, each with the id its conditions
/// name it by, see [`Problem::of_models`].
///
/// # Errors
///
/// As [`problem_of`], and for a condition which names a model the fit has not or names none
/// although the fit has several.
pub fn problem_of_models(
    request: &FitRequest,
    models: Vec<(String, Arc<LoadedModel>)>,
    threads: Option<usize>,
) -> Result<Problem, FitError> {
    problem_of_models_observed(request, models, threads, None)
}

/// The problem of a request of `fit/1` of several models with the function of the host which
/// answers its curves of the host ([`crate::Reduction::Host`], see [`Problem::with_host`]).
///
/// # Errors
///
/// As [`problem_of_models`], and for a request with curves of the host and no function of the
/// host, which is refused here and not at its first evaluation.
pub fn problem_of_models_observed(
    request: &FitRequest,
    models: Vec<(String, Arc<LoadedModel>)>,
    threads: Option<usize>,
    observe: Option<Arc<Observe>>,
) -> Result<Problem, FitError> {
    problem_of_models_hosted(request, models, threads, observe, None)
}

/// The problem of a request of `fit/1` of several models with the functions of the host: the
/// one which answers its curves of the host ([`Problem::with_host`]) and the one which derives
/// the targets of the host of its conditions ([`crate::ConditionRequest::derive`],
/// [`Problem::with_derive`]).
///
/// # Errors
///
/// As [`problem_of_models_observed`], and for a request whose conditions derive values of the
/// host and no function which derives them, refused here and not at its first evaluation.
pub fn problem_of_models_hosted(
    request: &FitRequest,
    models: Vec<(String, Arc<LoadedModel>)>,
    threads: Option<usize>,
    observe: Option<Arc<Observe>>,
    derive: Option<Arc<Derive>>,
) -> Result<Problem, FitError> {
    if request.contract != FIT_CONTRACT {
        return Err(FitError::Request(format!(
            "is of the contract {} and not of {FIT_CONTRACT}",
            request.contract
        )));
    }
    let definition = crate::definition(request)?;
    let threads = threads
        .or(request.threads)
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, Into::into));
    let problem = Problem::of_models_derived(definition, models, threads, derive)?;
    match observe {
        Some(observe) => Ok(problem.with_host(observe)),
        None if problem.observes() => Err(FitError::Request(NO_HOST.to_string())),
        None => Ok(problem),
    }
}

/// The refusal of a request with curves of the host and no function of the host.
const NO_HOST: &str = "has curves of the observables of the host (Custom), and no function \
                       of the host which answers them: give one (`observe=` of python, \
                       `Problem::with_host`), or fit the request ask/tell (`Asking`, `fit` of \
                       `fitproblem.mjs`), whose host answers them in a round of its own";

/// What a fit calls with a run of it which finished, see [`fit_reporting`].
///
/// It is called on the thread of the pool which ran that start, so a caller of several
/// threads is called from several of them, and the index is the start of the run in the
/// request. A fit which is stopped reports the runs which finished before it was.
pub type OnRun<'a> = &'a (dyn Fn(usize, &RunAnswer) + Send + Sync);

/// Runs a fit of the contract `fit/1` until a caller stops it, see [`fit`] and [`Stop`].
///
/// # Errors
///
/// As [`fit`].
pub fn fit_with(
    request: &FitRequest,
    model: Arc<LoadedModel>,
    threads: Option<usize>,
    stop: &Stop,
) -> Result<FitAnswer, FitError> {
    fit_reporting(request, model, threads, stop, None)
}

/// Runs a fit of the contract `fit/1` of several models, each with the id its conditions name
/// it by, see [`Problem::of_models`].
///
/// # Errors
///
/// As [`fit_reporting_models`].
pub fn fit_models(
    request: &FitRequest,
    models: Vec<(String, Arc<LoadedModel>)>,
    threads: Option<usize>,
    stop: &Stop,
) -> Result<FitAnswer, FitError> {
    fit_reporting_models(request, models, threads, stop, None)
}

/// Runs a fit of the contract `fit/1` which reports every run of it as it finishes.
///
/// The answer is the one of [`fit_with`] and carries every run as well: `on_run` is what a
/// caller which cannot wait for the answer needs, e.g. to report the progress of a long fit,
/// to store its runs while it runs or to keep the runs of a fit which is stopped.
///
/// # Errors
///
/// As [`fit`].
pub fn fit_reporting(
    request: &FitRequest,
    model: Arc<LoadedModel>,
    threads: Option<usize>,
    stop: &Stop,
    on_run: Option<OnRun<'_>>,
) -> Result<FitAnswer, FitError> {
    fit_reporting_models(
        request,
        vec![(DEFAULT_MODEL.to_string(), model)],
        threads,
        stop,
        on_run,
    )
}

/// Runs a fit of the contract `fit/1` of several models which reports every run of it as it
/// finishes, see [`fit_reporting`] and [`Problem::of_models`].
///
/// # Errors
///
/// As [`fit_reporting`], and for a condition which names a model the fit has not or names
/// none although the fit has several.
pub fn fit_reporting_models(
    request: &FitRequest,
    models: Vec<(String, Arc<LoadedModel>)>,
    threads: Option<usize>,
    stop: &Stop,
    on_run: Option<OnRun<'_>>,
) -> Result<FitAnswer, FitError> {
    fit_reporting_models_observed(request, models, threads, stop, on_run, None)
}

/// Runs a fit of the contract `fit/1` of several models with the function of the host which
/// answers its curves of the host, see [`fit_reporting_models`] and
/// [`problem_of_models_observed`].
///
/// # Errors
///
/// As [`fit_reporting_models`], and for a request with curves of the host and no function of
/// the host, refused before a start runs.
pub fn fit_reporting_models_observed(
    request: &FitRequest,
    models: Vec<(String, Arc<LoadedModel>)>,
    threads: Option<usize>,
    stop: &Stop,
    on_run: Option<OnRun<'_>>,
    observe: Option<Arc<Observe>>,
) -> Result<FitAnswer, FitError> {
    fit_reporting_models_hosted(request, models, threads, stop, on_run, observe, None)
}

/// Runs a fit of the contract `fit/1` of several models with the functions of the host, see
/// [`fit_reporting_models_observed`] and [`problem_of_models_hosted`].
///
/// # Errors
///
/// As [`fit_reporting_models_observed`], and for a request whose conditions derive values of
/// the host and no function which derives them, refused before a start runs.
pub fn fit_reporting_models_hosted(
    request: &FitRequest,
    models: Vec<(String, Arc<LoadedModel>)>,
    threads: Option<usize>,
    stop: &Stop,
    on_run: Option<OnRun<'_>>,
    observe: Option<Arc<Observe>>,
    derive: Option<Arc<Derive>>,
) -> Result<FitAnswer, FitError> {
    let problem = problem_of_models_hosted(request, models, threads, observe, derive)?;
    fit_reporting_problem(&problem, request, stop, on_run)
}

/// Runs a fit of the contract `fit/1` on a problem resolved already, e.g. the problem of the
/// cost of a document which a host keeps ([`problem_of_models_hosted`] of the request without
/// its optimizer and its starts, which are no part of the problem): the optimizer, the starts
/// and the identifiability of `request` on it, which reports every run as it finishes, see
/// [`fit_reporting`]. Nothing is prepared again.
///
/// # Errors
///
/// As [`fit_reporting_models_hosted`] after its problem is resolved.
pub fn fit_reporting_problem(
    problem: &Problem,
    request: &FitRequest,
    stop: &Stop,
    on_run: Option<OnRun<'_>>,
) -> Result<FitAnswer, FitError> {
    fit_reporting_runs(problem, request, &[], stop, on_run)
}

/// Runs a fit of the contract `fit/1` on a problem resolved already whose starts are some of
/// the runs of a larger fit, see [`fit_reporting_problem`]: `runs` is the index of the run of
/// every start in that fit, which the stream of an evolution and `on_run` take instead of the
/// position of the start, so a run is the one it is in the whole fit; the positions of the
/// starts when it is empty.
///
/// An error of one run, of its optimizer or of the evaluations it asked for (e.g. a function
/// of the host which raised), fails that run alone, as a run of a fit of sbmlsim does: the run
/// is answered and reported with the status [`crate::FAILED_RUN`], its start as its values, an
/// infinite cost and the error as its `message`, and the other runs go on. The best run is the
/// lowest cost of the runs which did not fail; a fit whose every run failed answers with the
/// first of them, and refuses an identifiability of its optimum, which it has none of.
///
/// # Errors
///
/// As [`fit_reporting_problem`] for what is no error of a run (the request, the optimizer, the
/// starts), for `runs` which are not one per start, and for an identifiability of a fit whose
/// every run failed.
pub fn fit_reporting_runs(
    problem: &Problem,
    request: &FitRequest,
    runs: &[u64],
    stop: &Stop,
    on_run: Option<OnRun<'_>>,
) -> Result<FitAnswer, FitError> {
    let starts = starts_of(request, problem)?;
    if !runs.is_empty() && runs.len() != starts.len() {
        return Err(FitError::Request(format!(
            "has {} starts and the indices of {} runs",
            starts.len(),
            runs.len()
        )));
    }
    let run_of =
        |position: usize| -> u64 { runs.get(position).copied().unwrap_or(position as u64) };
    // the simulations of this fit, of a problem which may have run some before
    let before = problem.simulations();
    let fallbacks = problem.sensitivity_fallbacks();
    // the optimizer of the request is refused before a run starts, and so is a Fisher
    // information of a problem which has no jacobian of the engine, which every run would
    // otherwise compute before the analysis refuses it
    crate::optimize::check(&request.optimizer, problem)?;
    if request.identifiability.as_ref().is_some_and(|a| a.fisher)
        && let Some(refused) = problem.refused_jacobian()
    {
        return Err(FitError::Request(format!(
            "asks for the Fisher information of its optimum, and its problem has no jacobian of \
             the engine: {refused}"
        )));
    }
    let began = std::time::Instant::now();
    // the starts do not depend on each other, so they run next to each other on the pool of
    // the batch: a start whose evaluation fans fewer conditions out than the pool has threads
    // leaves them to the starts beside it. A fit which was stopped before a start began runs
    // none of it, as a sequence of them would have left it out.
    let fits: Vec<Option<(Option<Fit>, RunAnswer)>> = problem.install(|| {
        starts
            .par_iter()
            .enumerate()
            .map(|(index, start)| {
                (!stop.stopped()).then(|| {
                    let began = std::time::Instant::now();
                    // the run of every start is its own: an evolution draws from the stream of
                    // its run
                    let (fit, run) = match crate::optimize::run(
                        problem,
                        &request.optimizer,
                        &start.point,
                        stop,
                        run_of(index),
                    ) {
                        Ok(fit) => {
                            let run = answer_of(start, &fit, problem.jacobian_of());
                            (Some(fit), run)
                        }
                        // an error of the run fails it alone
                        Err(error) => (
                            None,
                            failed_run(
                                start,
                                &error,
                                problem.jacobian_of(),
                                began.elapsed().as_secs_f64(),
                            ),
                        ),
                    };
                    // the run is reported where it finished, before the starts beside it
                    // finished, which is what a caller of a long fit follows it by
                    if let Some(on_run) = on_run {
                        on_run(run_of(index) as usize, &run);
                    }
                    (fit, run)
                })
            })
            .collect()
    });
    let mut runs: Vec<RunAnswer> = Vec::with_capacity(starts.len());
    let mut best: Option<Fit> = None;
    for (fit, run) in fits.into_iter().flatten() {
        runs.push(run);
        if let Some(fit) = fit
            && best.as_ref().is_none_or(|best| fit.cost < best.cost)
        {
            best = Some(fit);
        }
    }
    let Some(best) = best else {
        let ran = began.elapsed().as_secs_f64();
        return every_run_failed(request, problem, (before, fallbacks), ran, runs);
    };
    let ran = began.elapsed().as_secs_f64();
    // how well the data determines the optimum of the best run, when the fit asks for it
    let (walked, information) = match &request.identifiability {
        None => (Vec::new(), None),
        Some(analysis) => {
            let which = which_of(analysis, problem)?;
            // the points of a profile fit the other parameters, which the optimizer of the
            // analysis runs where it has one of its own
            let optimizer = analysis.optimizer.as_ref().unwrap_or(&request.optimizer);
            let walked = if analysis.profiles {
                profiles(
                    problem,
                    optimizer,
                    &best.x,
                    &which,
                    &analysis.walk,
                    &analysis.steps,
                    stop,
                )?
            } else {
                Vec::new()
            };
            let information = if analysis.fisher {
                Some(fisher(problem, &best.x)?)
            } else {
                None
            };
            (walked, information)
        }
    };
    Ok(FitAnswer {
        contract: FIT_CONTRACT.to_string(),
        status: best.status,
        polish_status: best.polish_status,
        cost: best.cost,
        parameters: request
            .parameters
            .iter()
            .zip(best.values.iter())
            .zip(best.x.iter())
            .map(|((parameter, value), x)| FittedParameter {
                id: parameter.id.clone(),
                value: *value,
                x: *x,
            })
            .collect(),
        iterations: best.iterations,
        evaluations: best.evaluations,
        jacobians: best.jacobians,
        simulations: problem.simulations() - before,
        sensitivity_fallbacks: problem.sensitivity_fallbacks() - fallbacks,
        jacobian: problem.jacobian_of(),
        seconds: ran,
        residuals: best.residuals,
        runs,
        profiles: walked,
        fisher: information,
    })
}

/// The parameters of an identifiability analysis as their indices in the fit.
fn which_of(analysis: &Identifiability, problem: &Problem) -> Result<Vec<usize>, FitError> {
    let mut which = Vec::with_capacity(analysis.parameters.len());
    for id in &analysis.parameters {
        let at = problem
            .parameters()
            .iter()
            .position(|parameter| parameter.id == *id)
            .ok_or_else(|| {
                FitError::Request(format!(
                    "asks for the profile of '{id}', which is none of its parameters"
                ))
            })?;
        which.push(at);
    }
    Ok(which)
}

/// The answer of a run which failed with an error of its own: it stays at its start, with an
/// infinite cost and the error as its message.
fn failed_run(
    start: &Start,
    error: &FitError,
    jacobian: JacobianChoice,
    seconds: f64,
) -> RunAnswer {
    RunAnswer {
        start: start.values.clone(),
        values: start.values.clone(),
        cost: f64::INFINITY,
        status: crate::FAILED_RUN.to_string(),
        polish_status: None,
        iterations: 0,
        evaluations: 0,
        jacobians: 0,
        jacobian,
        seconds,
        message: Some(error.to_string()),
    }
}

/// The answer of a fit whose every run failed, see [`fit_reporting_runs`]: the first run is
/// its optimum, without residuals, and an identifiability of that optimum is refused.
/// `(before, fallbacks)` are the simulations and the fallbacks of the sensitivities of the
/// problem before the fit.
fn every_run_failed(
    request: &FitRequest,
    problem: &Problem,
    (before, fallbacks): (u64, u64),
    seconds: f64,
    runs: Vec<RunAnswer>,
) -> Result<FitAnswer, FitError> {
    let Some(first) = runs.first() else {
        return Err(FitError::Request("has no start to run".to_string()));
    };
    if request.identifiability.is_some() {
        return Err(FitError::Request(format!(
            "asks for the identifiability of its optimum, and every run of it failed: {}",
            first.message.as_deref().unwrap_or(crate::FAILED_RUN)
        )));
    }
    let points = problem.start_points(std::slice::from_ref(&first.start))?;
    let x = points.into_iter().next().unwrap_or_default();
    Ok(FitAnswer {
        contract: FIT_CONTRACT.to_string(),
        status: crate::FAILED_RUN.to_string(),
        polish_status: None,
        cost: f64::INFINITY,
        parameters: request
            .parameters
            .iter()
            .zip(first.values.iter())
            .zip(x.iter())
            .map(|((parameter, value), x)| FittedParameter {
                id: parameter.id.clone(),
                value: *value,
                x: *x,
            })
            .collect(),
        iterations: 0,
        evaluations: 0,
        jacobians: 0,
        simulations: problem.simulations() - before,
        sensitivity_fallbacks: problem.sensitivity_fallbacks() - fallbacks,
        jacobian: problem.jacobian_of(),
        seconds,
        residuals: Vec::new(),
        runs,
        profiles: Vec::new(),
        fisher: None,
    })
}

/// The answer of a run of a fit: where it started, where it ended and what it took.
fn answer_of(start: &Start, fit: &Fit, jacobian: JacobianChoice) -> RunAnswer {
    RunAnswer {
        start: start.values.clone(),
        values: fit.values.clone(),
        cost: fit.cost,
        status: fit.status.clone(),
        polish_status: fit.polish_status.clone(),
        iterations: fit.iterations,
        evaluations: fit.evaluations,
        jacobians: fit.jacobians,
        jacobian,
        seconds: fit.seconds,
        message: None,
    }
}

/// The starts of a fit, the values of its parameters as given and the point of the search
/// space of every one of them; the start of the parameters themselves when the request gives
/// none.
fn starts_of(request: &FitRequest, problem: &Problem) -> Result<Vec<Start>, FitError> {
    let points = problem.start_points(&request.starts)?;
    if request.starts.is_empty() {
        return Ok(vec![Start {
            values: problem
                .parameters()
                .iter()
                .map(|parameter| parameter.start)
                .collect(),
            point: points
                .into_iter()
                .next()
                .expect("the start of the parameters"),
        }]);
    }
    Ok(request
        .starts
        .iter()
        .zip(points)
        .map(|(values, point)| Start {
            values: values.clone(),
            point,
        })
        .collect())
}
