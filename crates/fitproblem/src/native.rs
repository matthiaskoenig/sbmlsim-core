//! The analyses of a document on the batch of the engine, natively: the [`Source`] of the
//! problems of its requests ([`Engines`]).
//!
//! The problem of a request is resolved when an analysis first reads it, so an analysis of the
//! cost alone (the Fisher information, the posterior, the profiles) simulates no condition of
//! the evaluation. The points of one call of the source are one batch of the engine, the
//! conditions of every point next to each other on its threads, so an analysis is the same for
//! every number of threads.

use std::sync::Arc;
use std::time::Instant;

use sbmlsim_fit::{
    Derive, FitAnswer, FitRequest, JacobianChoice, Observe, OnRun, Problem, Stop,
    fit_reporting_problem, problem_of_models_hosted,
};
use sbmlsim_host::LoadedModel;

use crate::FitProblemError;
use crate::analyses::{
    Analyses, AnalysisAnswer, AnalysisRequest, CostSource, Miss, Of, ParameterSet, Rows, Source,
    run_analyses,
};
use crate::derive::{ConditionGroups, DocumentDerive, condition_groups, derive_of};
use crate::document::FitProblem;

mod scales;

/// The loaded models of a request, by the ids its conditions name them by.
pub type LoadedModels = Vec<(String, Arc<LoadedModel>)>;

/// A request and the problem of it, resolved on its first use.
struct Lazy {
    request: Result<FitRequest, FitProblemError>,
    models: LoadedModels,
    problem: Option<Result<Problem, FitProblemError>>,
    scales: Option<sbmlsim_fit::StaticNoise>,
}

impl Lazy {
    fn new(request: Result<FitRequest, FitProblemError>, models: LoadedModels) -> Lazy {
        Lazy {
            request,
            models,
            problem: None,
            scales: None,
        }
    }

    fn problem(
        &mut self,
        threads: Option<usize>,
        observe: Option<&Arc<Observe>>,
        derive: &Deriving,
    ) -> Result<&Problem, Miss> {
        if self.problem.is_none() {
            let resolved = match &self.request {
                Ok(request) => problem_of_models_hosted(
                    request,
                    self.models.clone(),
                    threads,
                    observe.cloned(),
                    derive.of(request),
                )
                .map(|p| p.with_static_noise(self.scales.take()))
                .map_err(|e| FitProblemError::analysis(e.to_string())),
                Err(error) => Err(error.clone()),
            };
            self.problem = Some(resolved);
        }
        match self.problem.as_ref().expect("resolved above") {
            Ok(problem) => Ok(problem),
            Err(error) => Err(Miss::Failed(error.clone())),
        }
    }
}

/// The function of the host which derives the values of the groups of a document, with what
/// turns it into the function of the fit of a request ([`derive_of`]).
#[derive(Clone)]
struct Deriving {
    document: FitProblem,
    groups: ConditionGroups,
    derive: Option<Arc<DocumentDerive>>,
}

impl Deriving {
    /// The function of the fit of a request, `None` without a function of the host.
    fn of(&self, request: &FitRequest) -> Option<Arc<Derive>> {
        self.derive
            .as_ref()
            .map(|derive| derive_of(&self.document, request, &self.groups, Arc::clone(derive)))
    }
}

/// The problems of the requests of a document on the batch of the engine, see the module.
pub struct Engines {
    cost: Lazy,
    sensitive: Lazy,
    evaluation: Lazy,
    predictions: Lazy,
    simulated: Lazy,
    subjects: Lazy,
    threads: Option<usize>,
    observe: Option<Arc<Observe>>,
    deriving: Deriving,
    began: Instant,
    /// Whether the source answers the forward sensitivities.
    sensitivities: bool,
    /// The flag of the host which stops an analysis ([`Source::stopped`]).
    stop: Option<sbmlsim_fit::Stop>,
}

impl Engines {
    /// The source of the analyses of a document: the loaded models of the fit of its request of
    /// the cost and of its request of the evaluation (`None` where the evaluation is no
    /// request), the threads of the batch and the function of the host of its `Custom`
    /// observables.
    #[must_use]
    pub fn new(
        analyses: &Analyses,
        cost: LoadedModels,
        evaluation: Option<LoadedModels>,
        threads: Option<usize>,
        observe: Option<Arc<Observe>>,
    ) -> Engines {
        let request = |of: Of| analyses.request(of).cloned();
        let mut sensitive = request(Of::Cost);
        if let Ok(request) = &mut sensitive {
            request.jacobian = JacobianChoice::Sensitivities;
        }
        let evaluation = evaluation.unwrap_or_default();
        let mut groups = condition_groups(analyses.cost());
        if let Ok(planned) = analyses.evaluation() {
            for entry in condition_groups(planned) {
                if !groups.iter().any(|(id, _)| *id == entry.0) {
                    groups.push(entry);
                }
            }
        }
        let mut cost_problem = Lazy::new(request(Of::Cost), cost.clone());
        cost_problem.scales = scales::plan(analyses);
        Engines {
            cost: cost_problem,
            sensitive: Lazy::new(sensitive, cost),
            evaluation: Lazy::new(request(Of::Evaluation), evaluation.clone()),
            predictions: Lazy::new(request(Of::Predictions), evaluation.clone()),
            simulated: Lazy::new(request(Of::Simulated), evaluation.clone()),
            subjects: Lazy::new(request(Of::Subjects), evaluation),
            threads,
            observe,
            deriving: Deriving {
                document: analyses.document().clone(),
                groups,
                derive: None,
            },
            began: Instant::now(),
            sensitivities: true,
            stop: None,
        }
    }

    /// Sets the flag whose stop ends a sampling of the posterior with the samples it has
    /// ([`Source::stopped`]), `None` for no flag.
    pub fn stopping(&mut self, stop: Option<sbmlsim_fit::Stop>) {
        self.stop = stop;
    }

    /// The source with the function of the host which derives the values of the groups of the
    /// document (`derived`, sbmlsim's hybridizations), which every problem of a request of it
    /// asks at every evaluation, see [`derive_of`].
    #[must_use]
    pub fn with_derive(mut self, derive: Arc<DocumentDerive>) -> Engines {
        self.deriving.derive = Some(derive);
        self
    }

    /// The function of the fit of a request of the document which derives the values of the
    /// host, `None` for a source without a function of the host.
    #[must_use]
    pub fn derive_for(&self, request: &FitRequest) -> Option<Arc<Derive>> {
        self.deriving.of(request)
    }

    /// The source without the forward sensitivities, as a host which hands in tables: an
    /// analysis takes the central differences where it would take them.
    #[must_use]
    pub fn without_sensitivities(mut self) -> Engines {
        self.sensitivities = false;
        self
    }
}

impl Engines {
    /// Why the problem of the cost has no jacobian of the forward sensitivities, `None` for one
    /// which has it: the refusal of a curve, or of a condition which carries none.
    pub fn refused_sensitivities(&mut self) -> Option<String> {
        let (threads, observe) = (self.threads, self.observe.clone());
        match self
            .sensitive
            .problem(threads, observe.as_ref(), &self.deriving)
        {
            Ok(problem) => problem.refused_jacobian().map(str::to_string),
            Err(Miss::Failed(error)) => Some(error.message),
            Err(Miss::Pending) => None,
        }
    }
}

/// A fit of a document and the analyses of its optimum.
#[derive(Clone, Debug, serde::Serialize)]
pub struct DocumentFit {
    /// The answer of the fit of the engine.
    #[serde(flatten)]
    pub fit: FitAnswer,
    /// The analyses of the best run, when the fit asked for them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identifiability: Option<AnalysisAnswer>,
}

/// What keeps a fit of a document from its answer: the refusal or the failure of its analyses,
/// of the kinds of [`FitProblemError`], or the error of the fit of the engine as the engine gives
/// it.
#[derive(Debug, thiserror::Error)]
pub enum DocumentFitError {
    /// The analyses, refused before the first start or failed after the fit.
    #[error("{0}")]
    Analyses(FitProblemError),
    /// The fit of the engine.
    #[error("the fit failed: {0}")]
    Fit(sbmlsim_fit::FitError),
}

/// Fits a document in the engine: the request of the cost of the analyses (built with the fit
/// of its options, `build_with`) from its starts, and the analyses of `identifiability` at the
/// best run, whose parameter set is `fit`.
///
/// What the analyses refuse is refused before a start runs: their settings, a profile of an
/// unknown parameter, the metrics of an evaluation which is no request, and a Fisher information
/// which requires the sensitivities of a problem which has none.
///
/// # Errors
///
/// Those refusals and the errors of the analyses ([`DocumentFitError::Analyses`], of their
/// kinds), and the error of the fit of the engine ([`DocumentFitError::Fit`]).
#[allow(clippy::too_many_arguments)]
pub fn fit_document(
    analyses: &Analyses,
    engines: &mut Engines,
    cost: LoadedModels,
    threads: Option<usize>,
    stop: &Stop,
    on_run: Option<OnRun<'_>>,
    observe: Option<Arc<Observe>>,
    identifiability: Option<&AnalysisRequest>,
) -> Result<DocumentFit, DocumentFitError> {
    if let Some(request) = identifiability {
        request
            .check_with(analyses, || engines.refused_sensitivities())
            .map_err(DocumentFitError::Analyses)?;
    }
    let request = &analyses.cost().request;
    let problem =
        problem_of_models_hosted(request, cost, threads, observe, engines.derive_for(request))
            .map_err(DocumentFitError::Fit)?
            .with_static_noise(scales::plan(analyses));
    let fit =
        fit_reporting_problem(&problem, request, stop, on_run).map_err(DocumentFitError::Fit)?;
    let identifiability = match identifiability {
        None => None,
        Some(request) => {
            let values: Vec<f64> = fit.parameters.iter().map(|p| p.value).collect();
            let set = ParameterSet::of_fitted(analyses.document(), &values);
            Some(
                run_analyses(analyses, engines, request, Some(&set)).map_err(|miss| {
                    DocumentFitError::Analyses(match miss {
                        Miss::Failed(error) => error,
                        Miss::Pending => FitProblemError::analysis(
                            "the engine of the batch left an evaluation of the analyses untold",
                        ),
                    })
                })?,
            )
        }
    };
    Ok(DocumentFit {
        fit,
        identifiability,
    })
}

impl Engines {
    /// The problem of the request `of`, resolved on its first use.
    pub(crate) fn problem(&mut self, of: Of) -> Result<&Problem, Miss> {
        let (threads, observe) = (self.threads, self.observe.clone());
        let lazy = match of {
            Of::Cost => &mut self.cost,
            Of::Evaluation => &mut self.evaluation,
            Of::Predictions => &mut self.predictions,
            Of::Simulated => &mut self.simulated,
            Of::Subjects => &mut self.subjects,
        };
        lazy.problem(threads, observe.as_ref(), &self.deriving)
    }
}

impl CostSource for &Problem {
    fn cost_rows(&mut self, points: &[Vec<f64>]) -> Result<Vec<Rows>, Miss> {
        Ok(self
            .residuals_failed(points)?
            .into_iter()
            .map(|(values, failed)| Rows { values, failed })
            .collect())
    }
}

impl Source for Engines {
    fn residuals(&mut self, of: Of, points: &[Vec<f64>]) -> Result<Vec<Rows>, Miss> {
        self.problem(of)?.cost_rows(points)
    }

    fn profile_cost(&self) -> Option<&Problem> {
        // The optimum has already resolved the cost. Host callbacks may carry state
        // or depend on the order of their calls, so never bypass them.
        if self.observe.is_some() || self.deriving.derive.is_some() {
            return None;
        }
        self.cost.problem.as_ref()?.as_ref().ok()
    }

    fn parallel_cost(&self) -> Option<&Problem> {
        self.profile_cost().filter(|problem| problem.threads() > 1)
    }

    fn sensitivities(&mut self, point: &[f64]) -> Result<Vec<f64>, Miss> {
        if !self.sensitivities {
            return Err(Miss::Failed(FitProblemError::unsupported(
                "the source answers no forward sensitivities",
            )));
        }
        let (threads, observe) = (self.threads, self.observe.clone());
        let problem = self
            .sensitive
            .problem(threads, observe.as_ref(), &self.deriving)?;
        if let Some(refused) = problem.refused_jacobian() {
            return Err(Miss::Failed(FitProblemError::unsupported(
                refused.to_string(),
            )));
        }
        problem
            .jacobian(point)
            .map_err(|e| Miss::Failed(FitProblemError::analysis(e.to_string())))
    }

    fn sensitivities_many(&mut self, points: &[Vec<f64>]) -> Result<Vec<Option<Vec<f64>>>, Miss> {
        if !self.sensitivities {
            return Ok(vec![None; points.len()]);
        }
        let (threads, observe) = (self.threads, self.observe.clone());
        let problem = self
            .sensitive
            .problem(threads, observe.as_ref(), &self.deriving)?;
        if problem.refused_jacobian().is_some() {
            return Ok(vec![None; points.len()]);
        }
        // the conditions of all points one batch; a batch which an error of the engine ends
        // is taken a point at a time, so only the point of the error has no jacobian
        Ok(match problem.jacobians(points) {
            Ok(jacobians) => jacobians.into_iter().map(Some).collect(),
            Err(_) => points
                .iter()
                .map(|point| problem.jacobian(point).ok())
                .collect(),
        })
    }

    fn seconds(&self) -> Option<f64> {
        Some(self.began.elapsed().as_secs_f64())
    }

    fn stopped(&self) -> bool {
        self.stop.as_ref().is_some_and(sbmlsim_fit::Stop::stopped)
    }
}
