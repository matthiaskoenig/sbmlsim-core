//! The document `fitproblem/1` of a fit of sbmlsim and the requests `fit/1` of sbmlsim-core it
//! plans.
//!
//! A host resolves its problem into the declarative document [`FitProblem`] (sbmlsim's
//! `fit.problem_contract.fit_problem`) and gives the models it names by their ids; [`build`]
//! plans everything else of the fit from them, by the rules of sbmlsim 0.57
//! (`fit_core.fit_request`), so the requests are the ones of sbmlsim bitwise:
//!
//! - the request of the cost, [`Built::cost`], whose curves are the training data, and the
//!   request of the evaluation, [`Built::evaluation`], whose curves are every evaluated
//!   mapping (training, validation and outlier data); validation and outlier data never enter
//!   the cost;
//! - the conditions, the plan of every group (of every point of a scan) through the planner
//!   of the scans (`sbmlsim-scan`): its output times, the values of the parameters at the
//!   start, the values of a point and the parameters it pins, the derived values of a
//!   pre-initialization which follows the parameters and the forms of a change which reads the
//!   state;
//! - the curves, their weights and noise (an infinite noise of a weight of zero), the
//!   likelihood of a noise model and the priors of a posterior;
//! - the layout of the residual vector ([`Planned::rows`]): where every row of a request is in
//!   the residuals of the problem;
//! - the models of the fit ([`FitModel`]): the SBML of every model with the observables, the
//!   logarithmic columns, the scales of a noise and their helper parameters written in, which
//!   [`FitModel::compile`] compiles, so a host never writes SBML.
//!
//! The problems sbmlsim 0.57 fitted in python (its gaps) are planned as well, with the residuals
//! python computed: the priors of every kind of PEtab v2 (of a unit factor too, a zero density
//! inside the bounds the penalty of sbmlsim), a scale of a noise per run of the values of its
//! placeholders, the residuals to a baseline (`baseline` of a curve), a formula at a change
//! which reads the state or a parameter of the fit (a form, or an expression of the model of
//! the fit which a form reads, so the engine evaluates it at the change from its own state), a
//! change of the target of a parameter (a form of a constant of the model of the fit which
//! holds the value of the parameter, a derived value), a linear form or an expression of the
//! parameters before an initialization (a derived value, its `expression` evaluated by the
//! engine), a formula of the columns and of the reductions of columns of a group which keeps its
//! output (a `formula` reduction), a timecourse over another column than the time (a `formula`
//! reduction interpolated over that column), the doses of a `PK` observable which the fit moves
//! (read from the simulation, `dose_column`) and a `Custom` observable (a reduction of the host,
//! whose values the host answers at every evaluation).
//!
//! What still cannot be expressed is refused by the code of its gap in the words of sbmlsim
//! ([`ErrorKind::Gap`]); nothing is fitted with other residuals than the ones of sbmlsim. The
//! loss function of the settings is carried by the request as `loss`, which the fit of the
//! engine applies to the residuals of its curves ([`loss`] applies it to a residual), and a
//! bound which is not finite is a bound of the request, which a trust region searches.
//!
//! A fit of the document is [`build_with`] of [`Options::fit`]: the request carries the
//! optimizer of the arguments of scipy sbmlsim gives it and the start values of a seed of the
//! sampling of sbmlsim ([`fit_run`], [`create_samples`]), so the engine fits the document from
//! the starts sbmlsim draws.
//!
//! The analyses of a fit of a document at a parameter set run in the engine end to end
//! ([`analyses`]): the Fisher information, the Laplace posterior, the tables of the metrics, the
//! profiles of the likelihood and a predictive check of sbmlsim 0.57, every one read through a
//! source of the residuals of the requests of the document, the batch of the engine natively
//! ([`native::Engines`], the feature `native`) and the host of a page ask/tell
//! ([`analyses::AnalysisAsking`]); a fit of a document runs them at its best run
//! ([`native::fit_document`]).
//!
//! The arrays the planner makes are of the sizes of the document, which is in memory already,
//! or of fixed sizes (the grids of 2001 points of a prior, the padded probe of a PK batch), so
//! no small input asks for a large allocation and the size rule of `sbmlsim-stats`
//! (`size.rs`) has nothing to refuse here.
//!
//! The planner simulates nothing: a formula at a change of the time and of the constants of
//! the simulation is folded into its number, as sbmlsim folds it, and every other formula at a
//! change is evaluated by the engine at the change.

pub mod analyses;
mod build;
mod conditions;
mod curves;
pub mod derive;
pub mod document;
#[cfg(feature = "native")]
mod document_problem;
mod entities;
mod error;
mod gaps;
mod kept;
mod linear;
pub mod names;
#[cfg(feature = "native")]
pub mod native;
mod noise;
mod optimizer;
mod parts;
mod plans;
pub(crate) mod priors;
mod starts;

pub use build::{
    Built, ConditionCurve, CurveOutput, FitModel, GroupPlanDocument, MappingRows, ModelInput,
    Options, Planned, build, build_with, loss, plans,
};
pub use document::{FITPROBLEM_CONTRACT, FitProblem, ParameterScale, readable_contract};
#[cfg(feature = "native")]
pub use document_problem::{
    DataJacobian, DocumentProblem, MappingCurve, MappingEvaluation, SubjectPredictions,
};
pub use entities::Entities;
pub use error::{ErrorKind, FitProblemError, Gap};
pub use optimizer::{
    DE_POPSIZE, FitAlgorithm, FitOptions, FitRun, LEAST_SQUARES_TOLERANCE, check_fit_options,
    default_diff_step, default_tolerance, fit_run,
};
pub use priors::prior_whitening;
pub use starts::{MIN_BOUND, Sampling, StartParameter, create_samples, start_parameters};
