//! The contract `fit/1`: a fit as a file, which a host writes and the answer it reads back.
//!
//! The request is [`crate::FitRequest`] (`request.rs`, which builds without the feature
//! `native`); this is the answer of a fit and the functions which run one.

use std::sync::Arc;

use rayon::prelude::*;
use sbmlsim_host::LoadedModel;
use serde::{Deserialize, Serialize};

use crate::formula::ExpressionForm;
use crate::{
    Condition, Correlation, CorrelationRequest, Curve, DEFAULT_MODEL, Definition, Derived,
    Dimension, FIT_CONTRACT, Fisher, Fit, FitError, FitRequest, Identifiability, JacobianChoice,
    Likelihood, Parameter, Pinned, Prior, Problem, Profile, Stop, Term, fisher, profiles,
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
    /// Why the optimizer of the best run stopped.
    pub status: String,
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
    /// Where the jacobian of a step came from: `"sensitivities"` or `"difference_quotient"`,
    /// which `"auto"` of the request resolves to.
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
    /// Why its optimizer stopped.
    pub status: String,
    /// The iterations it took.
    pub iterations: u64,
    /// The evaluations of the objective it took.
    pub evaluations: u64,
    /// The jacobians it took.
    pub jacobians: u64,
    /// Where they came from: `"sensitivities"` or `"difference_quotient"`, which `"auto"` of
    /// the request resolves to, the same for every run of a fit.
    pub jacobian: JacobianChoice,
    /// The time it took.
    pub seconds: f64,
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
    if request.contract != FIT_CONTRACT {
        return Err(FitError::Request(format!(
            "is of the contract {} and not of {FIT_CONTRACT}",
            request.contract
        )));
    }
    let definition = definition_of(request)?;
    let threads = threads
        .or(request.threads)
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, Into::into));
    Problem::of_models(definition, models, threads)
}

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
    if let Some(loss) = request.loss.as_deref().filter(|loss| *loss != "linear") {
        return Err(FitError::Request(format!(
            "carries the loss function '{loss}', which the optimizers of the engine do not \
             apply: its residuals are the ones before the loss, which a host transforms itself"
        )));
    }
    let problem = problem_of_models(request, models, threads)?;
    let starts = starts_of(request, &problem)?;
    let began = std::time::Instant::now();
    // the starts do not depend on each other, so they run next to each other on the pool of
    // the batch: a start whose evaluation fans fewer conditions out than the pool has threads
    // leaves them to the starts beside it. A fit which was stopped before a start began runs
    // none of it, as a sequence of them would have left it out.
    let fits: Vec<Option<Result<(Fit, RunAnswer), FitError>>> = problem.install(|| {
        starts
            .par_iter()
            .enumerate()
            .map(|(index, start)| {
                (!stop.stopped()).then(|| {
                    let fit = problem.optimize_with(&request.optimizer, &start.point, stop)?;
                    let run = answer_of(start, &fit, problem.jacobian_of());
                    // the run is reported where it finished, before the starts beside it
                    // finished, which is what a caller of a long fit follows it by
                    if let Some(on_run) = on_run {
                        on_run(index, &run);
                    }
                    Ok((fit, run))
                })
            })
            .collect()
    });
    let mut runs: Vec<RunAnswer> = Vec::with_capacity(starts.len());
    let mut best: Option<Fit> = None;
    for fit in fits {
        let Some(fit) = fit else { continue };
        let (fit, run) = fit?;
        runs.push(run);
        if best.as_ref().is_none_or(|best| fit.cost < best.cost) {
            best = Some(fit);
        }
    }
    let best = best.ok_or_else(|| FitError::Request("has no start to run".to_string()))?;
    let ran = began.elapsed().as_secs_f64();
    // how well the data determines the optimum of the best run, when the fit asks for it
    let (walked, information) = match &request.identifiability {
        None => (Vec::new(), None),
        Some(analysis) => {
            let which = which_of(analysis, &problem)?;
            // the points of a profile fit the other parameters, which the optimizer of the
            // analysis runs where it has one of its own
            let optimizer = analysis.optimizer.as_ref().unwrap_or(&request.optimizer);
            let walked = if analysis.profiles {
                profiles(
                    &problem,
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
                Some(fisher(&problem, &best.x)?)
            } else {
                None
            };
            (walked, information)
        }
    };
    Ok(FitAnswer {
        contract: FIT_CONTRACT.to_string(),
        status: best.status,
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
        simulations: problem.simulations(),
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

/// Resolves a request into the definition of a fit: the ids of its conditions into their
/// index, and the defaults of its curves.
fn definition_of(request: &FitRequest) -> Result<Definition, FitError> {
    let mut at_of: std::collections::HashMap<&str, usize> =
        std::collections::HashMap::with_capacity(request.conditions.len());
    for (at, condition) in request.conditions.iter().enumerate() {
        if at_of.insert(condition.id.as_str(), at).is_some() {
            return Err(FitError::Request(format!(
                "has two conditions of the id '{}'",
                condition.id
            )));
        }
    }
    let mut curves = Vec::with_capacity(request.curves.len());
    for (at, curve) in request.curves.iter().enumerate() {
        let name = curve
            .id
            .as_ref()
            .map_or(String::new(), |id| format!(" ('{id}')"));
        let condition_of = |id: &str| {
            at_of.get(id).copied().ok_or_else(|| {
                FitError::Request(format!(
                    "has the curve {at}{name}, which reads the condition '{id}' it has not"
                ))
            })
        };
        if curve.baseline && curve.dimension.is_some() {
            return Err(FitError::Request(format!(
                "has the curve {at} over a dimension with a baseline: the baseline of a curve \
                 is its first measurement, which a curve over the points of a scan has in no \
                 one condition"
            )));
        }
        let dimension = match &curve.dimension {
            None => None,
            Some(_) if !curve.condition.is_empty() => {
                return Err(FitError::Request(format!(
                    "has the curve {at}{name}, which reads the condition '{}' and a \
                     dimension: a curve over a dimension reads the conditions of its points",
                    curve.condition
                )));
            }
            Some(dimension) => Some(Dimension {
                conditions: dimension
                    .conditions
                    .iter()
                    .map(|id| condition_of(id))
                    .collect::<Result<_, _>>()?,
                values: dimension.values.clone(),
                x: dimension.x.clone(),
                reductions: dimension.reductions.clone(),
            }),
        };
        let condition = match &dimension {
            // a dimension of no point is refused with the problem, see `Problem::new`
            Some(dimension) => dimension.conditions.first().copied().unwrap_or(usize::MAX),
            None => condition_of(&curve.condition)?,
        };
        curves.push(Curve {
            condition,
            column: curve.column.clone(),
            times: curve.times.clone(),
            values: curve.values.clone(),
            noise: curve.noise.clone(),
            weight: curve.weight,
            after_change: curve.after_change.clone(),
            likelihood: curve.likelihood.as_ref().map(|likelihood| Likelihood {
                distribution: likelihood.distribution,
                noise_column: likelihood.noise_column.clone(),
            }),
            reduction: curve.reduction.clone(),
            baseline: curve.baseline,
            dimension,
        });
    }
    Ok(Definition {
        jacobian: request.jacobian,
        parameters: request
            .parameters
            .iter()
            .map(|parameter| Parameter {
                id: parameter.id.clone(),
                start: parameter.start,
                lower: parameter.lower,
                upper: parameter.upper,
                scale: parameter.scale,
            })
            .collect(),
        conditions: request
            .conditions
            .iter()
            .map(|condition| {
                Ok(Condition {
                    request: condition.request.clone(),
                    model: condition.model.clone(),
                    derived: condition
                        .derived
                        .iter()
                        .flatten()
                        .map(|value| derived_of(value, request.parameters.len()))
                        .collect::<Result<_, FitError>>()?,
                    pinned: condition
                        .pinned
                        .iter()
                        .flatten()
                        .map(|pin| Pinned {
                            parameter: pin.parameter,
                            value: pin.value,
                        })
                        .collect(),
                })
            })
            .collect::<Result<_, FitError>>()?,
        curves,
        priors: request
            .priors
            .iter()
            .map(|prior| Prior {
                parameter: prior.parameter,
                kind: prior.kind,
                parameters: prior.parameters.clone(),
                offset: prior.offset,
                normalizer: prior.normalizer,
                lower: prior.lower,
                upper: prior.upper,
            })
            .collect(),
        prior_correlation: correlation_of(request.prior_correlation.as_ref())?,
    })
}

/// A derived value of a request over the `n` parameters of a fit: its linear form and its
/// expression.
fn derived_of(value: &crate::DerivedRequest, n: usize) -> Result<Derived, FitError> {
    let form = match &value.expression {
        None => None,
        Some(expression) => {
            let form = ExpressionForm::new(expression.clone(), n).map_err(|message| {
                FitError::Request(format!(
                    "has the derived value '{}' of an expression which {message}",
                    value.target
                ))
            })?;
            Some(Arc::new(form) as Arc<dyn crate::Form>)
        }
    };
    Ok(Derived {
        target: value.target.clone(),
        constant: value.constant,
        terms: value
            .terms
            .iter()
            .map(|term| Term {
                parameter: term.parameter,
                factor: term.factor,
            })
            .collect(),
        form,
    })
}

/// Resolves the correlated priors of a request: the rows of the inverse of the factor, which
/// the problem holds as one row major matrix, flattened.
fn correlation_of(
    correlation: Option<&CorrelationRequest>,
) -> Result<Option<Correlation>, FitError> {
    let Some(correlation) = correlation else {
        return Ok(None);
    };
    let k = correlation.parameters.len();
    if correlation.inverse.len() != k {
        return Err(FitError::Correlation(format!(
            "has {k} parameters and the {} rows of its inverse",
            correlation.inverse.len()
        )));
    }
    for (at, row) in correlation.inverse.iter().enumerate() {
        if row.len() != k {
            return Err(FitError::Correlation(format!(
                "has the row {at} of {} values of its inverse and {k} parameters",
                row.len()
            )));
        }
    }
    Ok(Some(Correlation {
        parameters: correlation.parameters.clone(),
        log: correlation.log.clone(),
        location: correlation.location.clone(),
        scale: correlation.scale.clone(),
        inverse: correlation.inverse.concat(),
        offsets: correlation.offsets.clone(),
        lower: correlation.lower.clone(),
        upper: correlation.upper.clone(),
    }))
}

/// The starts of a fit, the values of its parameters as given and the point of the search
/// space of every one of them; the start of the parameters themselves when the request gives
/// none.
/// The answer of a run of a fit: where it started, where it ended and what it took.
fn answer_of(start: &Start, fit: &Fit, jacobian: JacobianChoice) -> RunAnswer {
    RunAnswer {
        start: start.values.clone(),
        values: fit.values.clone(),
        cost: fit.cost,
        status: fit.status.clone(),
        iterations: fit.iterations,
        evaluations: fit.evaluations,
        jacobians: fit.jacobians,
        jacobian,
        seconds: fit.seconds,
    }
}

fn starts_of(request: &FitRequest, problem: &Problem) -> Result<Vec<Start>, FitError> {
    if request.starts.is_empty() {
        return Ok(vec![Start {
            values: problem
                .parameters()
                .iter()
                .map(|parameter| parameter.start)
                .collect(),
            point: problem.start(),
        }]);
    }
    let parameters = problem.parameters();
    let mut starts = Vec::with_capacity(request.starts.len());
    for (at, start) in request.starts.iter().enumerate() {
        if start.len() != parameters.len() {
            return Err(FitError::Request(format!(
                "has the start {at} of {} values and {} parameters",
                start.len(),
                parameters.len()
            )));
        }
        let mut point = Vec::with_capacity(start.len());
        for (parameter, value) in parameters.iter().zip(start.iter()) {
            if !value.is_finite() || *value < parameter.lower || *value > parameter.upper {
                return Err(FitError::Request(format!(
                    "has the start {at}, which sets '{}' to {value}, outside its bounds \
                     [{}, {}]",
                    parameter.id, parameter.lower, parameter.upper
                )));
            }
            point.push(parameter.scale.to_search(*value));
        }
        starts.push(Start {
            values: start.clone(),
            point,
        });
    }
    Ok(starts)
}
