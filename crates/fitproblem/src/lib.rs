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
//! A problem the engine does not fit is refused with the gaps of sbmlsim by their codes
//! ([`ErrorKind::Gap`]); nothing is fitted with other residuals than the ones of sbmlsim.
//!
//! The arrays the planner makes are of the sizes of the document, which is in memory already,
//! or of fixed sizes (the grids of 2001 points of a prior, the padded probe of a PK batch), so
//! no small input asks for a large allocation and the size rule of `sbmlsim-stats`
//! (`size.rs`) has nothing to refuse here.
//!
//! The planner simulates nothing: a formula at a change which reads the state of the model and
//! is no linear form would be folded by a simulation of the segment before the change, which
//! is refused ([`ErrorKind::Unsupported`]); a formula of the time and of the constants of the
//! simulation is folded into its number, as sbmlsim folds it.

mod build;
mod conditions;
mod curves;
pub mod document;
mod entities;
mod error;
mod gaps;
mod kept;
mod linear;
pub mod names;
mod noise;
mod parts;
mod plans;
mod priors;

pub use build::{
    Built, FitModel, GroupPlanDocument, MappingRows, ModelInput, Options, Planned, build,
    build_with, loss, plans,
};
pub use document::{FITPROBLEM_CONTRACT, FitProblem};
pub use entities::Entities;
pub use error::{ErrorKind, FitProblemError, Gap};
