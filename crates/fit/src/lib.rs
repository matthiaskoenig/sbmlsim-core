//! The parameter fit of sbmlsim-core: the objective of a fit on the batch of the engine.
//!
//! A fit asks the same question of a model many times over: one evaluation of its objective
//! is one simulation per condition at the same parameters, the jacobian of a step of a least
//! squares optimizer is that evaluation once per parameter and once at the parameters
//! themselves, and a generation of differential evolution is one evaluation per member. None
//! of these simulations depends on another, so they are the points of a batch, which the
//! engine runs on threads of its own ([`sbmlsim_batch`]).
//!
//! This crate is that objective and the optimizers over it:
//!
//! - [`Definition`] is the fit as a host hands it over: the parameters with their bounds and
//!   their scale, a request of `simulation/1` per condition, the data of every curve and the
//!   priors of its parameters, which make its cost the negative log posterior.
//! - [`Problem`] resolves it against a loaded model once (the prepared request of every
//!   condition, the column and the row of every data point) and answers the
//!   [`Problem::residuals`], the [`Problem::cost`] and the [`Problem::jacobian`] of a
//!   parameter vector. The whole jacobian is **one** fan out of `(k + 1) * G` points, not a
//!   fan out per column: the residuals of a point are computed on the thread of the point,
//!   so a point costs one integration and nothing of a host crosses a thread.
//! - [`Problem::optimize`] runs the optimizers over it: the trust region reflective of
//!   `scipy.optimize.least_squares` with its robust losses, `x_scale`, `diff_step` and the
//!   tolerances `ftol`, `xtol` and `gtol` as scipy defines them, the differential evolution of
//!   `scipy.optimize.differential_evolution` with the least squares polish of sbmlsim, and the
//!   bounded Levenberg-Marquardt of [basin](https://basin.rs); [`minimize`] runs the same
//!   optimizers over any [`Objective`].
//! - [`Reduction`] is what a curve of a value per simulation reads: the largest, the smallest
//!   or the mean value of a column, its value at a time, or a parameter of the
//!   non-compartmental analysis of pkpdutils, with the reduction of the sensitivities of the
//!   column as its row of the jacobian.
//! - [`fit`] runs a fit of the contract [`FIT_CONTRACT`], which is a definition, its
//!   optimizer and its starts as a file: what a host hands over and reads back.
//! - [`profile`] and [`fisher`] say how well the data determines the optimum a fit found: the
//!   profile of the likelihood of a parameter holds it at a value and fits the others again
//!   ([`Problem::fixing`], which shares the conditions and the pool of the fit), the Fisher
//!   information is the curvature of the cost at the optimum.
//! - [`profiling`] walks the profiles of sbmlsim's adaptive walk over any source of residuals,
//!   one which asks a host for them as well: the analyses of a document `fitproblem/1` and of a
//!   PEtab problem.
//! - [`Inner`] is the inner problem of a hierarchical fit ([`Problem::with_inner`]): offsets,
//!   scaling factors and standard deviations of measurements solved in closed form at every
//!   evaluation, the optimizer searching the other parameters.
//!
//! The parameters live on a scale ([`Scale`]): an optimizer searches the logarithm of a
//! parameter whose bounds span decades, which is what a fit of a PBPK model does, and the
//! model always sees the value itself.

//!
//! The feature `native` (the default) is all of the above. Without it the crate builds for
//! `wasm32-unknown-unknown`, where no engine of its own simulates and no thread runs a point:
//! a host resolves the definition against the tables it simulated at the start
//! ([`Opening`]), and [`Asking`] drives the same optimizers ask/tell, asking for the points of
//! a step (the simulations of an evaluation, the evaluations of the finite differences of a
//! jacobian, the members of a generation) and taking their tables back, which is the fit
//! of a page whose simulations run on the workers of JavaScript.

mod ask;
#[cfg(feature = "native")]
mod contract;
mod definition;
mod derive;
mod evolution;
mod formula;
#[cfg(feature = "native")]
mod identifiability;
mod inner;
mod loss;
mod misfit;
pub mod numbers;
mod objective;
mod optimize;
pub mod profiling;
// the jacobian of the sensitivities is the batch's alone: a table a host hands in carries none
#[cfg_attr(not(feature = "native"), allow(dead_code))]
mod problem;
mod reduction;
mod request;
mod scaling;
pub mod solvers;
mod subspace;
mod svd;
mod told;
mod trf;
mod walk;

pub use ask::{Ask, Asking};
#[cfg(feature = "native")]
pub use contract::{
    FitAnswer, FittedParameter, OnRun, RunAnswer, fit, fit_models, fit_reporting,
    fit_reporting_models, fit_reporting_models_hosted, fit_reporting_models_observed,
    fit_reporting_problem, fit_reporting_runs, fit_with, problem_of, problem_of_models,
    problem_of_models_hosted, problem_of_models_observed,
};
pub use definition::definition;
pub use derive::{ASK_DERIVE, Derive};
pub use formula::{Expression, Op};
#[cfg(feature = "native")]
pub use identifiability::{Fisher, Profile, ProfilePoint, fisher, profile, profiles};
pub use inner::{Inner, InnerKind, InnerMeasurement, InnerNoise, InnerParameter};
pub use loss::{Loss, ResidualLoss};
pub use objective::Objective;
pub use optimize::{Algorithm, Evolution, Fit, Minimum, Settings, Stop, minimize};
pub use problem::{
    Condition, ConditionValues, Correlation, Curve, DEFAULT_MODEL, DIFF_STEP, Definition, Derived,
    Dimension, FAILED_RESIDUAL, FitError, Form, JacobianChoice, LIKELIHOOD_OFFSET, LN_2,
    LN_2PI_HALF, Likelihood, Linearized, NoiseKind, Observe, Opening, Parameter, Pinned, Prior,
    PriorKind, Problem, Scale, Simulation, Stencil, Term, log_density_derivative, with_values,
};
#[cfg(feature = "native")]
pub use problem::{NoiseScale, StaticNoise};
pub use reduction::{
    FormulaArgument, FormulaReduction, HostReduction, Interpolation, MIN_PADDED_LENGTH, PK_STEP,
    PkReduction, Reduction,
};
pub use request::{
    ConditionRequest, CorrelationRequest, CurveRequest, DerivedRequest, DimensionRequest,
    FIT_CONTRACT, FitRequest, Identifiability, LikelihoodRequest, ParameterRequest, PinnedRequest,
    PriorRequest, TermRequest,
};
pub use scaling::XScale;
pub use solvers::{METHODS, Method};
pub use told::Telling;
pub use trf::{CONVERGED, FAILED_RUN, Hessian, Subproblem};
pub use walk::{DELTA_95, Walk};
