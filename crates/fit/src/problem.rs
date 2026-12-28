//! The problem of a fit: its definition, its residuals and its jacobian on the batch.

use sbmlsim_abi::draws::{DRAW_U_PREFIX, DRAW_X_PREFIX};
use std::borrow::Cow;
use std::collections::HashMap;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use sbmlsim_abi::{
    EngineError, HostObservables, HostObserved, HostPoint, Output, SimulationRequest,
    SimulationResult,
};
#[cfg(feature = "native")]
use sbmlsim_batch::{BatchError, PointFailure, Workers};
#[cfg(feature = "native")]
use sbmlsim_host::{LoadedModel, NativeInstance, PreparedSimulation};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::derive::Derive;
#[cfg(feature = "native")]
use crate::derive::NO_DERIVE;
use crate::loss::ResidualLoss;
use crate::reduction::{Column, Reduction};

#[cfg(feature = "native")]
pub(crate) mod trial;

/// A time-independent selection evaluated at the full, linear parameter vector.
#[cfg(feature = "native")]
pub type NoiseScale = Box<dyn Fn(&[f64]) -> f64 + Send + Sync>;

/// A document's proof that some fitted parameters affect only static noise columns.
/// The parameters are fresh constants in the compiled model. The selection indices
/// and functions are given in condition order, on the full vector including fixed slots.
#[cfg(feature = "native")]
pub struct StaticNoise {
    /// Positions of the fitted noise scales.
    pub parameters: Vec<usize>,
    /// For each condition, the columns to recompute after a noise-only perturbation.
    pub columns: Vec<Vec<(usize, NoiseScale)>>,
}

/// The residual of a point whose simulation failed, the one sbmlsim scores a failed
/// evaluation with (`LIKELIHOOD_FAILURE_RESIDUAL`): a large finite number, so that the step
/// of an optimizer which reaches it is rejected and the fit goes on, where an infinite
/// residual would end the run.
pub const FAILED_RESIDUAL: f64 = 1e3;

/// The residuals of a point of the search space and whether the integration of a condition
/// of it failed.
#[cfg(feature = "native")]
type PointResiduals = (Vec<f64>, bool);

/// The residuals and the jacobian of a point of the search space out of one batch of the
/// engine, [`Problem::linearize`].
#[derive(Clone, Debug, PartialEq)]
pub struct Linearized {
    /// The residuals of the point, as [`Problem::residuals`].
    pub residuals: Vec<f64>,
    /// The jacobian of the residuals, row major (`n_residuals * parameters`), as
    /// [`Problem::jacobian`].
    pub jacobian: Vec<f64>,
    /// Whether the integration of a condition of the point failed, whose rows are then
    /// [`FAILED_RESIDUAL`] and whose block of the jacobian says nothing.
    pub failed: bool,
    /// The conditions whose forward sensitivities failed to integrate (or were not finite)
    /// where their simulation did not, whose blocks of the jacobian are central differences
    /// instead, see [`Problem::sensitivity_fallbacks`]; 0 for a jacobian of the differences.
    pub fallbacks: usize,
}

/// The relative step of the finite differences of a jacobian, the `diff_step` of sbmlsim.
///
/// A simulation is exact only to the tolerance of its integrator, so a step below the square
/// root of that tolerance measures the noise of the integrator instead of the slope of the
/// residuals and an optimizer stops next to its start.
pub const DIFF_STEP: f64 = 1e-3;

/// The finite difference of the column of one parameter of a jacobian: the points it moves the
/// parameter to and the quotient of their residuals, over a step `h` of the search space.
///
/// The error of a forward difference is of the order of its step, the one of a central
/// difference of the order of the square of its step: over [`DIFF_STEP`] the derivative of a
/// central difference is exact to about `1e-6` of itself where the one of a forward
/// difference is exact to about `1e-3`, so an optimizer close to its optimum, where the
/// derivatives are small, steps along them instead of along the error of the difference.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stencil {
    /// `(r(x + h) - r(x)) / h`: one point, of [`JacobianChoice::DifferenceQuotient`].
    Forward(f64),
    /// `(r(x + h) - r(x - h)) / 2h`: two points, of [`JacobianChoice::CentralDifferences`].
    Central(f64),
    /// `(-3 r(x) + 4 r(x + h) - r(x + 2h)) / 2h`: two points on one side of the point, of
    /// [`JacobianChoice::CentralDifferences`] where a point of the central difference would
    /// cross a bound of the parameter, as exact as the central difference (the `3-point`
    /// of scipy's `approx_derivative` at a bound).
    OneSided(f64),
}

impl Stencil {
    /// The shifts of the parameter of the points of the difference, in their order.
    #[must_use]
    pub fn shifts(self) -> Vec<f64> {
        match self {
            Stencil::Forward(h) => vec![h],
            Stencil::Central(h) => vec![h, -h],
            Stencil::OneSided(h) => vec![h, 2.0 * h],
        }
    }

    /// The derivative of a residual from its value at the point and at the points of
    /// [`Stencil::shifts`], in their order.
    #[must_use]
    pub fn quotient(self, at: f64, moved: &[f64]) -> f64 {
        match self {
            Stencil::Forward(h) => (moved[0] - at) / h,
            Stencil::Central(h) => (moved[0] - moved[1]) / (2.0 * h),
            Stencil::OneSided(h) => (-3.0 * at + 4.0 * moved[0] - moved[1]) / (2.0 * h),
        }
    }
}

/// What the residual of the scale of the noise of a measurement carries on top of its term,
/// the `LIKELIHOOD_OFFSET` of sbmlsim.
///
/// A least squares optimizer minimizes a sum of squares, so the negative log-likelihood of a
/// measurement is written as two residuals whose squares add up to twice it: the one of its
/// data and the one of the scale of its noise, `sqrt(2 term + offset)`. The term of a scale
/// is `ln(sigma) + c` and is negative for a small standard deviation, which has no root, so
/// every such row carries this offset. The cost of a fit is therefore the negative
/// log-likelihood plus `0.5 * offset` per measurement, a constant of the data which the host
/// subtracts: the engine never does, since the offset of a measurement of a log kind depends
/// on its own value.
pub const LIKELIHOOD_OFFSET: f64 = 100.0;

/// Half the logarithm of `2 pi`, the normalization of the density of a normal distribution,
/// the double python computes for `0.5 * np.log(2.0 * np.pi)`.
pub const LN_2PI_HALF: f64 = 0.918_938_533_204_672_7;

/// The logarithm of 2, the normalization of the density of a Laplace distribution, the
/// double python computes for `np.log(2.0)`.
pub const LN_2: f64 = std::f64::consts::LN_2;

/// What is wrong with a fit, or with the engine under it.
#[derive(Debug, Error)]
pub enum FitError {
    /// The definition has no parameter, no condition or no curve.
    #[error("the fit has no {0}")]
    Empty(&'static str),
    /// A parameter of the fit cannot be fitted.
    #[error("the parameter '{id}' {message}")]
    Parameter {
        /// The id of the parameter.
        id: String,
        /// What is wrong with it.
        message: String,
    },
    /// A condition of the fit cannot be simulated.
    #[error("the condition {at} {message}")]
    Condition {
        /// The index of the condition in the definition.
        at: usize,
        /// What is wrong with it.
        message: String,
    },
    /// A curve of the fit cannot be read off the simulation of its condition.
    #[error("the curve {at} {message}")]
    Curve {
        /// The index of the curve in the definition.
        at: usize,
        /// What is wrong with it.
        message: String,
    },
    /// A prior of a parameter of the fit cannot be evaluated.
    #[error("the prior {at} {message}")]
    Prior {
        /// The index of the prior in the definition.
        at: usize,
        /// What is wrong with it.
        message: String,
    },
    /// The correlated priors of the fit cannot be evaluated.
    #[error("the correlation of the priors {0}")]
    Correlation(String),
    /// The pool of the batch was refused, e.g. for its number of threads.
    #[cfg(feature = "native")]
    #[error("the pool of the batch: {0}")]
    Pool(#[from] BatchError),
    /// The engine refused a request or failed in itself; a failed integration is no error of
    /// the fit, it is [`FAILED_RESIDUAL`] for the points of its curve.
    #[error("the engine: {0}")]
    Engine(#[from] EngineError),
    /// A point of the batch failed outside the engine, e.g. its thread panicked.
    #[error("a point of the batch: {0}")]
    Point(String),
    /// The optimizer refused the problem.
    #[error("the optimizer of the fit {0}")]
    Optimizer(String),
    /// The request of a fit of the contract `fit/1` does not resolve.
    #[error("the request of the fit {0}")]
    Request(String),
    /// The inner problem of a hierarchical fit does not fit the fit, see [`crate::Inner`].
    #[error("the inner problem of the fit {0}")]
    Inner(String),
}

/// Where the jacobian of the residuals of a fit comes from.
///
/// The forward sensitivities of a condition are one simulation per condition and step of an
/// optimizer instead of one per parameter and condition, and the derivative of a residual
/// instead of a difference of two of them (1e-8 of itself against [`DIFF_STEP`]). What a run
/// of sensitivities does not carry (an algebraic rule, a delay) is the finite differences
/// instead.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JacobianChoice {
    /// What is fastest for the model, which is the differences today: the difference
    /// quotient of `df/dp` inside a run of sensitivities costs about as much as the
    /// integrations the run saves (`bench/OPTIMIZATION.md`), so the sensitivities are worth
    /// their accuracy and not their time until a model carries an analytic `df/dp`.
    #[default]
    Auto,
    /// The sensitivities, and a condition which does not carry them is refused.
    ///
    /// A derived value of a condition ([`Derived`]) is carried as well: its target is a
    /// varying target of the condition, whose sensitivity enters the column of every parameter
    /// of its terms times the factor of the term, and of every parameter of its [`Form`] times
    /// the partial derivative the form gives, the chain rule, which is exact for the linear
    /// form and as exact as the derivative of the form. A target whose sensitivity the engine
    /// refuses refuses the condition, as the target of a parameter does.
    Sensitivities,
    /// The finite differences of the residuals, whatever the conditions carry.
    DifferenceQuotient,
    /// The central differences of the residuals, whatever the conditions carry: two
    /// simulations per parameter and condition instead of the one of
    /// [`JacobianChoice::DifferenceQuotient`], for an error of the square of the step instead
    /// of the step itself ([`Stencil`]). The jacobian of a model whose conditions refuse the
    /// sensitivities (its events, a discontinuity of its math) for an optimizer which needs
    /// accurate derivatives close to its optimum, where the forward differences are mostly
    /// their own error.
    CentralDifferences,
}

/// The scale an optimizer searches a parameter on.
///
/// The model always sees the value of the parameter ([`Scale::to_model`]); a parameter whose
/// bounds span decades is searched as its logarithm, so that a relative step of the optimizer
/// is a relative step of the parameter, which is what a fit of a PBPK model needs.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Scale {
    /// The value itself.
    #[default]
    Lin,
    /// The natural logarithm of the value, which has to be positive.
    Log,
    /// The decadic logarithm of the value, which has to be positive.
    Log10,
}

impl JacobianChoice {
    /// The choice a problem resolves this one to, any but [`JacobianChoice::Auto`], which is
    /// the differences today, see [`JacobianChoice::Auto`]. Every refusal of a choice reads the
    /// resolved one.
    #[must_use]
    pub fn resolved(self) -> JacobianChoice {
        match self {
            JacobianChoice::Auto => JacobianChoice::DifferenceQuotient,
            choice => choice,
        }
    }
}

impl Scale {
    /// The value of the parameter of a point of the search space.
    #[must_use]
    pub fn to_model(self, value: f64) -> f64 {
        match self {
            Scale::Lin => value,
            Scale::Log => value.exp(),
            Scale::Log10 => 10f64.powf(value),
        }
    }

    /// The point of the search space of the value of a parameter.
    #[must_use]
    pub fn to_search(self, value: f64) -> f64 {
        match self {
            Scale::Lin => value,
            Scale::Log => value.ln(),
            Scale::Log10 => value.log10(),
        }
    }

    /// The derivative of the value of the parameter in the point `value` of the search space,
    /// which the jacobian of the sensitivities of a run multiplies by: the chain rule of the
    /// scale, since a sensitivity is the derivative in the value the model sees.
    #[must_use]
    pub fn derivative(self, value: f64) -> f64 {
        match self {
            Scale::Lin => 1.0,
            Scale::Log => value.exp(),
            Scale::Log10 => 10f64.powf(value) * std::f64::consts::LN_10,
        }
    }

    /// Whether the scale needs a positive value.
    #[must_use]
    fn positive(self) -> bool {
        !matches!(self, Scale::Lin)
    }
}

/// The distribution of the noise of the measurements of a curve.
///
/// A curve which names one is a curve of a likelihood: the residual of a measurement is the
/// one of its data and one more of the scale of its noise, so that half the sum of their
/// squares is the negative log-likelihood of the measurement up to [`LIKELIHOOD_OFFSET`].
/// The log kinds are the ones of a measurement which is a logarithm (the log-normal noise of
/// data of a geometric standard deviation), whose density carries the measurement itself.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum NoiseKind {
    /// A normal noise of the standard deviation of the measurement.
    Normal,
    /// A normal noise of the logarithm of the measurement, whose column and values are
    /// logarithms.
    LogNormal,
    /// A Laplace noise of the scale of the measurement, which is its standard deviation over
    /// `sqrt(2)`, and whose residual is the root of twice its absolute deviation.
    Laplace,
    /// A Laplace noise of the logarithm of the measurement, whose column and values are
    /// logarithms.
    LogLaplace,
}

impl NoiseKind {
    /// Whether the measurements and the column of the kind are logarithms, whose density
    /// carries the measurement itself.
    fn logarithmic(self) -> bool {
        matches!(self, NoiseKind::LogNormal | NoiseKind::LogLaplace)
    }

    /// Whether the kind is a Laplace distribution, whose negative log-likelihood carries the
    /// absolute deviation of a measurement and not half its square.
    fn laplace(self) -> bool {
        matches!(self, NoiseKind::Laplace | NoiseKind::LogLaplace)
    }

    /// The normalization of the density of the kind, the constant of the term of the scale of
    /// its noise.
    fn constant(self) -> f64 {
        if self.laplace() { LN_2 } else { LN_2PI_HALF }
    }
}

/// The noise model of a curve, which makes its residuals the ones of a likelihood.
#[derive(Clone, Debug)]
pub struct Likelihood {
    /// The distribution of the noise of every measurement of the curve.
    pub distribution: NoiseKind,
    /// The column of the simulation of the condition which is the noise of a measurement,
    /// read in the row of that measurement, its standard deviation for a normal kind and the
    /// scale of its distribution for a Laplace one, as [`Curve::noise`] is; the `noise` of
    /// the curve when it is absent, and the two together are refused.
    pub noise_column: Option<String>,
}

/// The distribution of the prior of a parameter of a fit, the eleven priors of PEtab v2.
///
/// Every kind takes the parameters of PEtab, whose meaning is the one of its own kind:
///
/// ```text
/// normal(mu, s)       the mean and the standard deviation of the value
/// log-normal(mu, s)   the mean and the standard deviation of its logarithm
/// laplace(mu, b)      the location and the scale of the value
/// log-laplace(mu, b)  the location and the scale of its logarithm
/// uniform(a, b)       the bounds of the value, which increase
/// log-uniform(a, b)   the bounds of the value as well, both positive, not of its logarithm
/// cauchy(x0, g)       the location and the scale of the value
/// gamma(k, t)         the shape and the scale of the value, both positive
/// chisquare(k)        the degrees of freedom, positive
/// exponential(b)      the scale of the value, the inverse of its rate, positive
/// rayleigh(s)         the scale of the value, positive
/// ```
///
/// A kind whose name begins with `log` is the distribution of the logarithm of the value,
/// whose density carries the value itself - but the parameters of `log-uniform` are the
/// bounds of the value, as PEtab writes them, and not of its logarithm, which is the one kind
/// whose parameters are no numbers of the logarithm. A kind says nothing about the [`Scale`]
/// an optimizer searches the parameter on, which is the one of the parameter whatever its
/// prior is.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum PriorKind {
    /// A normal distribution of the mean and the standard deviation of the value.
    Normal,
    /// A normal distribution of the mean and the standard deviation of its logarithm.
    LogNormal,
    /// A uniform distribution of the value between two bounds of it, whose density is zero
    /// outside of them.
    Uniform,
    /// A uniform distribution of its logarithm between two bounds of the value, not of its
    /// logarithm: the density `1 / (x (ln(b) - ln(a)))` between `a` and `b`, which is zero
    /// outside of them as well, and both bounds are positive.
    LogUniform,
    /// A Laplace distribution of the location and the scale of the value.
    Laplace,
    /// A Laplace distribution of the location and the scale of its logarithm.
    LogLaplace,
    /// A Cauchy distribution of the location and the scale of the value.
    Cauchy,
    /// A gamma distribution of the shape and the scale of the value, which is positive.
    Gamma,
    /// A chi-squared distribution of the degrees of freedom of the value, which is positive.
    #[serde(rename = "chisquare")]
    ChiSquare,
    /// An exponential distribution of the scale of the value, which is positive.
    Exponential,
    /// A Rayleigh distribution of the scale of the value, which is positive.
    Rayleigh,
}

impl PriorKind {
    /// The name of the kind of the contract, which a refusal of a prior names it by.
    fn name(self) -> &'static str {
        match self {
            PriorKind::Normal => "normal",
            PriorKind::LogNormal => "log-normal",
            PriorKind::Uniform => "uniform",
            PriorKind::LogUniform => "log-uniform",
            PriorKind::Laplace => "laplace",
            PriorKind::LogLaplace => "log-laplace",
            PriorKind::Cauchy => "cauchy",
            PriorKind::Gamma => "gamma",
            PriorKind::ChiSquare => "chisquare",
            PriorKind::Exponential => "exponential",
            PriorKind::Rayleigh => "rayleigh",
        }
    }

    /// The number of parameters of the kind, the ones of PEtab.
    #[must_use]
    pub fn arity(self) -> usize {
        match self {
            PriorKind::ChiSquare | PriorKind::Exponential | PriorKind::Rayleigh => 1,
            _ => 2,
        }
    }
}

/// `a * ln(x)`, which is zero for `a = 0` at every `x`: the power of the value in the density
/// of a gamma and a chi-squared kind, whose exponent is zero for a shape of one (two degrees
/// of freedom), where the density is the one of an exponential kind and finite at `x = 0`.
fn power_term(a: f64, x: f64) -> f64 {
    if a == 0.0 { 0.0 } else { a * x.ln() }
}

/// The log density of a prior at a value, the one of the kind without the truncation at the
/// bounds of its parameter, which [`Prior::normalizer`] carries.
///
/// The terms are the ones of `petab.v2`:
///
/// ```text
/// normal(mu, s)       -0.5 z^2 - ln(s) - ln(2 pi)/2            z = (x - mu)/s
/// log-normal(mu, s)   -0.5 z^2 - ln(s) - ln(2 pi)/2 - ln(x)    z = (ln(x) - mu)/s
/// laplace(mu, b)      -|x - mu|/b - ln(2 b)
/// log-laplace(mu, b)  -|ln(x) - mu|/b - ln(2 b) - ln(x)
/// uniform(a, b)       -ln(b - a) between a and b, -inf outside
/// log-uniform(a, b)   -ln(ln(b) - ln(a)) - ln(x) between a and b, -inf outside
/// cauchy(x0, g)       -ln(pi g) - ln(1 + z^2)                  z = (x - x0)/g
/// gamma(k, t)         (k - 1) ln(x) - x/t - lgamma(k) - k ln(t)
/// chisquare(k)        (k/2 - 1) ln(x) - x/2 - (k/2) ln(2) - lgamma(k/2)
/// exponential(b)      -ln(b) - x/b
/// rayleigh(s)         ln(x) - 2 ln(s) - x^2/(2 s^2)
/// ```
///
/// The last four are distributions of a value which is not negative, whose density is zero
/// below zero, `-inf` here. A value which is not positive has no logarithm, so the density of
/// a log kind there is `NaN` or an infinity and never a number, and so is the density of a
/// gamma kind of a shape below one (of a chi-squared kind of fewer than two degrees of
/// freedom) at zero, where it is not bounded: the row of such a value is `NaN`, see
/// [`Prior::row_of`].
fn log_density(kind: PriorKind, parameters: &[f64], x: f64) -> f64 {
    let first = parameters[0];
    let second = parameters.get(1).copied().unwrap_or(f64::NAN);
    if matches!(
        kind,
        PriorKind::Gamma | PriorKind::ChiSquare | PriorKind::Exponential | PriorKind::Rayleigh
    ) && x < 0.0
    {
        return f64::NEG_INFINITY;
    }
    match kind {
        PriorKind::Normal => {
            let z = (x - first) / second;
            -0.5 * z * z - second.ln() - LN_2PI_HALF
        }
        PriorKind::LogNormal => {
            let z = (x.ln() - first) / second;
            -0.5 * z * z - second.ln() - LN_2PI_HALF - x.ln()
        }
        PriorKind::Laplace => -(x - first).abs() / second - (2.0 * second).ln(),
        PriorKind::LogLaplace => -(x.ln() - first).abs() / second - (2.0 * second).ln() - x.ln(),
        PriorKind::Uniform => {
            if (first..=second).contains(&x) {
                -(second - first).ln()
            } else {
                f64::NEG_INFINITY
            }
        }
        PriorKind::LogUniform => {
            if (first..=second).contains(&x) {
                -(second.ln() - first.ln()).ln() - x.ln()
            } else {
                f64::NEG_INFINITY
            }
        }
        PriorKind::Cauchy => {
            let z = (x - first) / second;
            -(std::f64::consts::PI * second).ln() - libm::log1p(z * z)
        }
        PriorKind::Gamma => {
            power_term(first - 1.0, x) - x / second - libm::lgamma(first) - first * second.ln()
        }
        PriorKind::ChiSquare => {
            let k = first / 2.0;
            power_term(k - 1.0, x) - x / 2.0 - k * LN_2 - libm::lgamma(k)
        }
        PriorKind::Exponential => -first.ln() - x / first,
        PriorKind::Rayleigh => x.ln() - 2.0 * first.ln() - x * x / (2.0 * first * first),
    }
}

/// The derivative of the prior log density with respect to the physical parameter value.
/// The caller supplies the validated distribution parameters in PEtab order and a
/// value inside the support. Truncation to fixed bounds leaves this derivative unchanged.
///
/// ```text
/// normal(mu, s)       -z/s                                     z = (x - mu)/s
/// log-normal(mu, s)   -z/(s x) - 1/x                           z = (ln(x) - mu)/s
/// laplace(mu, b)      -sign(x - mu)/b
/// log-laplace(mu, b)  -sign(ln(x) - mu)/(b x) - 1/x
/// uniform(a, b)       0
/// log-uniform(a, b)   -1/x
/// cauchy(x0, g)       -2 z/(g (1 + z^2))                       z = (x - x0)/g
/// gamma(k, t)         (k - 1)/x - 1/t
/// chisquare(k)        (k/2 - 1)/x - 1/2
/// exponential(b)      -1/b
/// rayleigh(s)         1/x - x/s^2
/// ```
///
/// The density of a Laplace kind has no derivative at its location, where it is largest and
/// the row of the prior smallest: the engine takes the derivative as zero there, as it takes
/// the one of the residual of the data of a Laplace likelihood at its own minimum.
///
/// # Panics
///
/// Panics if the distribution parameters are empty.
#[must_use]
pub fn log_density_derivative(kind: PriorKind, parameters: &[f64], x: f64) -> f64 {
    let first = parameters[0];
    let second = parameters.get(1).copied().unwrap_or(f64::NAN);
    let power = |a: f64| if a == 0.0 { 0.0 } else { a / x };
    match kind {
        PriorKind::Normal => {
            let z = (x - first) / second;
            -z / second
        }
        PriorKind::LogNormal => {
            let z = (x.ln() - first) / second;
            -z / (second * x) - 1.0 / x
        }
        PriorKind::Laplace => deviation_slope(x - first, second),
        PriorKind::LogLaplace => deviation_slope(x.ln() - first, second) / x - 1.0 / x,
        PriorKind::Uniform => 0.0,
        PriorKind::LogUniform => -1.0 / x,
        PriorKind::Cauchy => {
            let z = (x - first) / second;
            -2.0 * z / (second * (1.0 + z * z))
        }
        PriorKind::Gamma => power(first - 1.0) - 1.0 / second,
        PriorKind::ChiSquare => power(first / 2.0 - 1.0) - 0.5,
        PriorKind::Exponential => -1.0 / first,
        PriorKind::Rayleigh => 1.0 / x - x / (first * first),
    }
}

/// The derivative of `-|deviation| / scale` in the deviation, zero at the kink of it.
fn deviation_slope(deviation: f64, scale: f64) -> f64 {
    if deviation == 0.0 {
        0.0
    } else {
        -deviation.signum() / scale
    }
}

/// The prior of one parameter of a fit, which is one row of the residuals of its objective.
///
/// The row is `sqrt(c - 2 log p)` of the log density `log p` of the prior truncated at
/// [`Prior::lower`] and [`Prior::upper`] and of the offset `c` the host sends, so that half
/// its square is the negative log density of the prior up to `c / 2`: the density of a narrow
/// distribution is larger than one, whose negative logarithm has no root, which is what the
/// offset of a row keeps positive, as [`LIKELIHOOD_OFFSET`] does for the scale of a noise.
/// The cost of a fit therefore carries `c / 2` per prior, a constant of the problem which the
/// host subtracts; the engine never does.
///
/// The row of a value outside the bounds is `NaN`. That is no claim about the cost of such a
/// point, as an infinite noise of a measurement is: the prior is not defined there, and a
/// point of the search space an optimizer may take is inside the bounds of every parameter of
/// the fit, which the bounds of its prior cover: a prior which does not cover them is refused
/// when the fit is read. The row of a value inside the bounds whose density is zero, e.g.
/// outside the support of a uniform prior narrower than the bounds, is [`FAILED_RESIDUAL`],
/// the penalty sbmlsim scores it with (`LIKELIHOOD_FAILURE_RESIDUAL`), which an optimizer
/// walks out of, and its derivative is zero.
#[derive(Clone, Debug)]
pub struct Prior {
    /// The position of the parameter in [`Definition::parameters`].
    pub parameter: usize,
    /// The distribution of the prior.
    pub kind: PriorKind,
    /// The parameters of that distribution, the ones of its kind ([`PriorKind::arity`]) and in
    /// its units: the bounds of a `log-uniform` kind are the ones of the value and not of its
    /// logarithm, see [`PriorKind`].
    pub parameters: Vec<f64>,
    /// The offset `c` of the row, which keeps `c - 2 log p` positive between the bounds.
    pub offset: f64,
    /// The logarithm of the mass of the prior between the bounds, which the engine subtracts
    /// from the density of the kind: the host computes it, since the normalization of a
    /// truncation is a distribution function and no term of a density.
    pub normalizer: f64,
    /// The smallest value the prior is defined at, the lower bound of the parameter: a prior
    /// which does not cover the bounds of its parameter is refused.
    pub lower: f64,
    /// The largest value it is defined at, the upper bound of the parameter.
    pub upper: f64,
}

/// The residual row of a prior and its derivative, see [`Prior::row_of`].
#[derive(Clone, Copy, Debug)]
struct PriorRow {
    /// The row itself.
    residual: f64,
    /// Its derivative in the value of the parameter, zero where it has none.
    slope: f64,
}

impl Prior {
    /// The row of the prior at the value of its parameter and the derivative of that row in
    /// the value, which the residuals and the jacobian of the fit share, so that a row and
    /// its derivative cannot drift apart.
    fn row_of(&self, value: f64) -> PriorRow {
        // a value outside the bounds of the prior, `NaN` among them, is none of it
        if value.is_nan() || value < self.lower || value > self.upper {
            return PriorRow {
                residual: f64::NAN,
                slope: 0.0,
            };
        }
        // a value inside them whose density is zero, e.g. outside the support of a uniform
        // prior narrower than the bounds, is a point of the search the prior rules out: the
        // penalty sbmlsim scores it with, which an optimizer walks out of
        let density = log_density(self.kind, &self.parameters, value);
        if !density.is_finite() {
            return PriorRow {
                residual: FAILED_RESIDUAL,
                slope: 0.0,
            };
        }
        let residual = (self.offset - 2.0 * (density - self.normalizer))
            .max(0.0)
            .sqrt();
        PriorRow {
            residual,
            // a density the offset of the row does not reach is a row of zero, the smallest
            // one, which has no derivative, as the row of the scale of a tiny noise of a
            // likelihood has none
            slope: if residual > 0.0 {
                -log_density_derivative(self.kind, &self.parameters, value) / residual
            } else {
                0.0
            },
        }
    }
}

/// The correlated priors of a fit, one multivariate normal of the scores of their values.
///
/// The priors of several parameters are correlated when the host gives the normal scores
/// `z_i = (v_i - location_i) / scale_i` of their values a correlation, `v` being the value of
/// the parameter or its logarithm where [`Correlation::log`] says so, i.e. a normal and a
/// log-normal prior. Their rows are the whitened scores `w = L^-1 z` of the Cholesky factor
/// `L` of that correlation, whose inverse the host sends, so that half the sum of their
/// squares is the quadratic form `z' R^-1 z / 2` of the multivariate normal, and one row more
/// per logarithmic prior for the density of its logarithm in the value, `1 / x`.
///
/// The engine normalizes no truncation of a correlated prior: the multivariate normal is
/// normalized without the bounds, and its constant, `sum(ln(scale)) + ln(det(L)) +
/// k ln(2 pi) / 2`, is a term of the offset of the cost which the host keeps and subtracts,
/// as it keeps the [`Correlation::offsets`] of the logarithmic rows. The bounds are the ones
/// of the parameters, which an optimizer searches between: they are checked when the fit is
/// read and are no term of the rows, unlike the ones of an independent [`Prior`], whose row
/// outside them is `NaN`, since a whitened score is an ordinary number of the multivariate
/// normal wherever the scores are finite.
#[derive(Clone, Debug)]
pub struct Correlation {
    /// The positions of the parameters in [`Definition::parameters`], `k` of them.
    pub parameters: Vec<usize>,
    /// Whether the score of a prior is the one of the logarithm of the value, i.e. whether
    /// it is log-normal; one flag per parameter.
    pub log: Vec<bool>,
    /// The mean of the value of every prior, or of its logarithm.
    pub location: Vec<f64>,
    /// Its standard deviation, which is positive.
    pub scale: Vec<f64>,
    /// The inverse of the lower Cholesky factor of the correlation, `k * k` row major.
    pub inverse: Vec<f64>,
    /// The offset `c` of the row `sqrt(c + 2 ln(x))` of every logarithmic prior, in the
    /// order of the logarithmic priors.
    pub offsets: Vec<f64>,
    /// The smallest value of every parameter, its lower bound.
    pub lower: Vec<f64>,
    /// Its largest value, its upper bound.
    pub upper: Vec<f64>,
}

/// The residual rows of the correlated priors of a fit and their derivatives, see
/// [`Correlation::rows_of`].
#[derive(Clone, Debug)]
struct CorrelatedRows {
    /// The rows: the `k` whitened scores and then one per logarithmic prior.
    rows: Vec<f64>,
    /// The derivative of every row in the value of every correlated parameter,
    /// `rows.len() * k` row major.
    slopes: Vec<f64>,
}

impl Correlation {
    /// The number of rows of the correlated priors: the whitened scores and one per
    /// logarithmic prior.
    fn n_rows(&self) -> usize {
        self.parameters.len() + self.offsets.len()
    }

    /// The rows of the correlated priors at the values of the parameters of the fit and the
    /// derivative of every one of them, which the residuals and the jacobian share.
    ///
    /// A whitened score is the product of a row of the inverse of the factor with the
    /// scores, accumulated from zero with one addition per column in ascending order, which
    /// is the loop the host evaluates and no dot product of a library: the two sides of the
    /// contract are compared on these numbers, so the order of the additions is part of it.
    /// The whitened scores are all `NaN` when a score is not finite, e.g. the logarithm of a
    /// value which is not positive, as they are one product of all of them, while the row of
    /// a logarithm is `NaN` only where its own term is.
    fn rows_of(&self, values: &[f64]) -> CorrelatedRows {
        let k = self.parameters.len();
        let mut scores = Vec::with_capacity(k);
        for at in 0..k {
            let value = values[self.parameters[at]];
            let value = if self.log[at] { value.ln() } else { value };
            scores.push((value - self.location[at]) / self.scale[at]);
        }
        let mut rows = vec![f64::NAN; self.n_rows()];
        let mut slopes = vec![0.0; self.n_rows() * k];
        if scores.iter().all(|score| score.is_finite()) {
            for row in 0..k {
                let mut total = 0.0;
                for column in 0..k {
                    total += self.inverse[row * k + column] * scores[column];
                }
                rows[row] = total;
                for column in 0..k {
                    let mut slope = self.inverse[row * k + column] / self.scale[column];
                    if self.log[column] {
                        slope /= values[self.parameters[column]];
                    }
                    slopes[row * k + column] = slope;
                }
            }
        }
        // the density of the logarithm of a log-normal prior in the value, `1 / x`, whose
        // row the offset of the host keeps positive as the offset of a prior does
        let mut which = 0;
        for column in 0..k {
            if !self.log[column] {
                continue;
            }
            let (at, value) = (k + which, values[self.parameters[column]]);
            let term = self.offsets[which] + 2.0 * value.ln();
            if term.is_finite() {
                rows[at] = term.max(0.0).sqrt();
                if rows[at] > 0.0 {
                    slopes[at * k + column] = 1.0 / (rows[at] * value);
                }
            }
            which += 1;
        }
        CorrelatedRows { rows, slopes }
    }
}

/// The priors of the parameters of a fit, whose rows come after every row of its curves.
#[derive(Clone, Debug, Default)]
struct Priors {
    /// The priors of the parameters which are not correlated, in the order of the fit.
    independent: Vec<Prior>,
    /// The correlated priors of the fit, if it has any.
    correlation: Option<Correlation>,
}

impl Priors {
    /// The number of rows of the priors in the residuals of the fit: one per prior of a
    /// parameter of its own and the rows of the correlated ones.
    fn n_rows(&self) -> usize {
        self.independent.len() + self.correlation.as_ref().map_or(0, Correlation::n_rows)
    }

    /// Writes the rows of the priors into the residuals of the fit, which begin at `into`.
    ///
    /// `values` is [`Problem::values`], the values of the parameters of the fit on the linear
    /// scale, which carries the ones a profile holds at a value as well: the prior of such a
    /// parameter is read where it is held.
    fn write(&self, into: &mut [f64], values: &[f64]) {
        for (at, prior) in self.independent.iter().enumerate() {
            into[at] = prior.row_of(values[prior.parameter]).residual;
        }
        if let Some(correlation) = &self.correlation {
            let rows = correlation.rows_of(values);
            into[self.independent.len()..].copy_from_slice(&rows.rows);
        }
    }

    /// Writes the rows of the priors into the jacobian of the fit, whose rows of the priors
    /// begin at `into` and which has `k` columns.
    ///
    /// The row of a prior follows the value of its parameter alone and a whitened score the
    /// values of the correlated parameters, each by the chain rule of its derivative and of
    /// the [`Scale`] of the parameter, which `factors` carries per parameter of the fit as
    /// [`Problem::jacobian_of_sensitivities`] computes it. The row of a parameter a profile
    /// holds at a value is zero: it is no column of the jacobian.
    fn write_block(
        &self,
        into: &mut [f64],
        values: &[f64],
        factors: &[Option<(usize, f64)>],
        k: usize,
    ) {
        for (at, prior) in self.independent.iter().enumerate() {
            let Some((column, derivative)) = factors[prior.parameter] else {
                continue;
            };
            into[at * k + column] = prior.row_of(values[prior.parameter]).slope * derivative;
        }
        let Some(correlation) = &self.correlation else {
            return;
        };
        let rows = correlation.rows_of(values);
        let correlated = correlation.parameters.len();
        for row in 0..correlation.n_rows() {
            for (at, parameter) in correlation.parameters.iter().enumerate() {
                let Some((column, derivative)) = factors[*parameter] else {
                    continue;
                };
                let slope = rows.slopes[row * correlated + at];
                into[(self.independent.len() + row) * k + column] = slope * derivative;
            }
        }
    }
}

/// A parameter of a fit: what it sets in the model, where it starts and where it may go.
#[derive(Clone, Debug)]
pub struct Parameter {
    /// The id of the entity the parameter sets, a selection of the model: the varying target
    /// of the prepared request of every condition.
    pub id: String,
    /// The value the fit starts from, on the linear scale.
    pub start: f64,
    /// The smallest value, on the linear scale; `-inf` for a parameter which is not bounded
    /// below, and zero for one on a logarithmic scale is a search space which is not bounded
    /// below either.
    pub lower: f64,
    /// The largest value, on the linear scale; `inf` for a parameter which is not bounded
    /// above.
    ///
    /// The least squares optimizers search a space which is not bounded as they search a box,
    /// trust region reflective reflects a step at a finite bound alone; a differential
    /// evolution draws its population in the box and refuses a bound which is not finite in
    /// the space it searches.
    pub upper: f64,
    /// The scale an optimizer searches the parameter on.
    pub scale: Scale,
}

impl Parameter {
    /// The value of the parameter at the point `x` of the search space, on the linear scale.
    ///
    /// A point inside the bounds of the search space is a value inside the bounds of the
    /// parameter: the way back from a logarithm is not the number it came from (the upper
    /// bound 5 on `log10` returns as 5.000000000000001), and a prior is not defined outside
    /// the bounds, so a start or an optimum at a bound would be a row of `NaN`.
    fn value_at(&self, x: f64) -> f64 {
        let value = self.scale.to_model(x);
        if self.scale.positive()
            && x >= self.scale.to_search(self.lower)
            && x <= self.scale.to_search(self.upper)
        {
            value.clamp(self.lower, self.upper)
        } else {
            value
        }
    }
}

/// A curve of data of a fit: the measurements of one observable of one condition.
#[derive(Clone, Debug)]
pub struct Curve {
    /// The index of the condition in [`Definition::conditions`] whose simulation the curve
    /// is read from.
    pub condition: usize,
    /// The column of the simulation the curve is read from, a selection of its request.
    pub column: String,
    /// The times of the measurements, which have to be output times of the condition.
    pub times: Vec<f64>,
    /// The measurements, one per time.
    pub values: Vec<f64>,
    /// The standard deviation of every measurement, the residuals are divided by it; one
    /// for every point when it is absent. It is the scale of the noise of a curve whose
    /// [`Likelihood::distribution`] is a Laplace kind, whose standard deviation is `sqrt(2)`
    /// times it. A positive infinity is a measurement which carries no information: its
    /// residuals are zero and its rows of the jacobian are zeros, the one row of a curve
    /// without a likelihood and both rows of a curve with one. The residual of least squares
    /// is `0.0`; the data row of a likelihood is a zero of the sign of the difference, `-0.0`
    /// where the prediction is below the measurement.
    pub noise: Option<Vec<f64>>,
    /// The weight of the curve, which multiplies its residuals.
    pub weight: f64,
    /// Whether the residuals of the curve are negated, see
    /// [`crate::CurveRequest::negated`]; a curve of a likelihood carries none.
    pub negated: bool,
    /// Whether a measurement reads the state after a change rather than the one before it,
    /// one flag per time; every measurement reads the state before a change when it is
    /// absent. See [`crate::CurveRequest::after_change`].
    pub after_change: Option<Vec<bool>>,
    /// The noise model of the curve, which makes its residuals the ones of a likelihood:
    /// two per measurement, the one of its data and the one of the scale of its noise. The
    /// weighted least squares of [`Curve::noise`] when it is absent.
    pub likelihood: Option<Likelihood>,
    /// The reduction of the column the measurements are compared with, a value of the whole
    /// column over the time of the simulation, see [`Reduction`]; the column at the row of
    /// every measurement when it is absent.
    ///
    /// The `times` of a curve of a reduction are the times of an interpolation
    /// ([`Reduction::At`]) and none for every other kind, whose measurements are all
    /// compared with the one reduced value. Its rows are not resolved, so its condition may
    /// output the steps of the integrator; it reads no state after a change
    /// ([`Curve::after_change`]) and no noise of a column ([`Likelihood::noise_column`]),
    /// which are values at a row.
    pub reduction: Option<Reduction>,
    /// The points of a dimension of a scan the curve interpolates over, whose x every
    /// measurement has, see [`Dimension`]; `None` for a curve of one condition.
    ///
    /// The [`Curve::condition`] of a curve over a dimension is the first condition of its
    /// dimension.
    pub dimension: Option<Dimension>,
    /// Whether the residuals are the ones to the baseline of the curve, the prediction of its
    /// first measurement subtracted from every prediction, see
    /// [`crate::CurveRequest::baseline`]; a curve of a likelihood and one over a dimension
    /// carry none.
    pub baseline: bool,
    /// The times of the simulation whose rows the reduction of the curve skips, see
    /// [`crate::CurveRequest::skip`]; every row when it is empty.
    pub skip: Vec<f64>,
}

/// The points of a dimension of a scan, every one of them a condition, which a curve
/// interpolates over.
///
/// A scan is a condition per point, and the data of a study is not always measured at a
/// point: a measurement between two points is compared with the line between what the curve
/// reads in the conditions of the two, at the x of the measurement, which is the linear
/// interpolation of sbmlsim (`numpy.interp`) operation for operation. A measurement at a
/// point is compared with what the curve reads in its condition alone. What a curve reads in
/// a condition is what a curve of that condition alone would read: the column at the row of
/// a measurement, or its [`Curve::reduction`].
///
/// The row of the jacobian of a measurement is the same interpolation of the derivatives of
/// what the curve reads in the two conditions.
#[derive(Clone, Debug)]
pub struct Dimension {
    /// The conditions of the points, by their index in [`Definition::conditions`], in the
    /// order of their values; at least two, every one of them once.
    pub conditions: Vec<usize>,
    /// The value of the dimension at every point, finite and strictly increasing.
    pub values: Vec<f64>,
    /// The value of the dimension of every measurement, between the first and the last of
    /// [`Dimension::values`].
    pub x: Vec<f64>,
    /// The reduction of the curve in the condition of every point, one per point, for a curve
    /// whose reduction is not the same at every point, e.g. the analysis of a parameter of
    /// the non-compartmental analysis whose doses are the ones of the point; empty for a
    /// curve which reads its [`Curve::reduction`], or its column at its rows, at every point.
    pub reductions: Vec<Reduction>,
}

impl Curve {
    /// Whether the curve reads its column at the rows of its measurements, a curve which
    /// reduces it neither in its condition nor in the conditions of the points of its
    /// dimension.
    fn rowed(&self) -> bool {
        self.reduction.is_none()
            && self
                .dimension
                .as_ref()
                .is_none_or(|dimension| dimension.reductions.is_empty())
    }

    /// Whether the curve reads the condition at this index: its condition, or a condition of
    /// a point of its dimension.
    fn reads(&self, condition: usize) -> bool {
        match &self.dimension {
            None => self.condition == condition,
            Some(dimension) => dimension.conditions.contains(&condition),
        }
    }
}

/// A fit as a host hands it over: the parameters, the conditions, the data and the priors.
#[derive(Clone, Debug)]
pub struct Definition {
    /// The parameters of the fit, in the order of the vector of an optimizer.
    pub parameters: Vec<Parameter>,
    /// Every condition of the fit. Its output has to be the given times or a uniform grid, so
    /// that the row of a measurement does not depend on the parameters.
    pub conditions: Vec<Condition>,
    /// The curves of data of the fit.
    pub curves: Vec<Curve>,
    /// Where the jacobian of a step of the optimizer comes from.
    pub jacobian: JacobianChoice,
    /// The priors of the parameters of the fit, one row of its residuals each, see
    /// [`Prior`]; a parameter which is correlated carries none of its own, and a fit of the
    /// least squares of its curves has none at all.
    pub priors: Vec<Prior>,
    /// The correlated priors of the fit, which are one multivariate normal of the scores of
    /// their values, see [`Correlation`].
    pub prior_correlation: Option<Correlation>,
    /// The loss of the residuals of the curves of a least squares fit, sbmlsim's
    /// `loss_function`: every residual of a curve is `sign(r) * sqrt(rho(r^2))` of the residual
    /// `r` before it, see [`ResidualLoss`]; `None` for the residuals as they are.
    pub loss: Option<ResidualLoss>,
}

/// One condition of a fit: its simulation and the values which follow the parameters.
#[derive(Clone, Debug)]
pub struct Condition {
    /// The request of the simulation, whose values are numbers.
    pub request: SimulationRequest,
    /// The id of the model the condition simulates, one of the models of the problem; `None`
    /// for a condition of a problem of one model, which simulates that one.
    pub model: Option<String>,
    /// The values which follow the parameters of the fit, set on their targets before every
    /// simulation, see [`Derived`]; empty for a condition of numbers alone.
    pub derived: Vec<Derived>,
    /// The parameters of the fit whose targets the condition holds at a value of its own, see
    /// [`Pinned`]; empty for a condition every parameter reaches.
    pub pinned: Vec<Pinned>,
    /// The targets whose values a function of the host derives from the parameters before
    /// every simulation, see [`Problem::with_derive`]; empty for a condition the engine
    /// simulates on its own.
    pub host: Vec<String>,
}

/// A parameter of a fit whose target a condition holds at a value of its own.
///
/// The target of a parameter is set to the value the optimizer is at in every condition,
/// over the values of the request of the condition. A condition whose own value wins, e.g.
/// the point of a scan whose dimension sets the target of a parameter of the fit, pins it:
/// the target takes the value of the pin there, so the parameter has no effect on that
/// condition and its column of the jacobian of the curves of the condition is zero. A
/// [`Derived`] value of the condition reads the value of the parameter and not the pin.
#[derive(Clone, Copy, Debug)]
pub struct Pinned {
    /// The position of the parameter in the parameters of the fit.
    pub parameter: usize,
    /// The value its target holds in the condition, on the linear scale.
    pub value: f64,
}

/// A value of a condition which follows the parameters of a fit, `constant + Σ factor * p`,
/// plus a [`Form`] of them which is not linear.
///
/// A value of a request of `simulation/1` is a number, so a value which an optimizer moves,
/// e.g. the initial amount of a species which a PEtab condition assigns an estimated
/// parameter, cannot be one: a number would hold it where the fit started. The fit evaluates
/// the form at the values the optimizer is at and sets it on its target as a
/// pre-initialization of the condition, which is what a varying target of a prepared request
/// is ([`sbmlsim_core_engine::Engine::prepare`]).
///
/// The linear part of the value is a constant and a factor per term, so its derivative in a
/// parameter is the factor of the term. A value which is no linear form of the parameters,
/// e.g. the product of two of them, carries a [`Form`], which gives its value and its partial
/// derivatives: a fit of [`JacobianChoice::Sensitivities`] takes the sensitivity of the target
/// and the chain rule over the terms and the derivatives of the form, and a fit of the
/// differences moves it with the parameters it reads. A form of the contract `fit/1` is an
/// [`crate::Expression`] of the parameters ([`crate::DerivedRequest::expression`]); any other
/// form is code of the host, a value of a [`Definition`] in Rust.
#[derive(Clone, Debug)]
pub struct Derived {
    /// The entity of the model the value is set on, a settable selection.
    pub target: String,
    /// The constant term of the linear form.
    pub constant: f64,
    /// The terms over the parameters of the fit, by their position.
    pub terms: Vec<Term>,
    /// The part of the value which is not linear in the parameters, added to the linear form;
    /// `None` for a value which is a linear form.
    pub form: Option<Arc<dyn Form>>,
}

/// The part of a [`Derived`] value which is no linear form of the parameters of a fit, e.g.
/// the product of two of them: a function of the host, which the fit evaluates at the values
/// the optimizer is at, and whose partial derivatives are the chain rule of the sensitivities
/// of its target.
///
/// The values a form reads are the values of the parameters of the fit on the linear scale,
/// in the order of [`Definition::parameters`], whatever scale an optimizer searches them in:
/// the fit applies the derivative of the scale itself. A parameter a profile holds at a value
/// is read at that value, and a parameter a condition pins at the value of the parameter, as
/// the linear terms read it.
pub trait Form: std::fmt::Debug + Send + Sync {
    /// The positions of the parameters the value reads, in [`Definition::parameters`].
    fn parameters(&self) -> &[usize];

    /// The value at the values of the parameters of the fit.
    fn value(&self, parameters: &[f64]) -> f64;

    /// The partial derivatives of the value in the parameters it reads, in the order of
    /// [`Form::parameters`], at the values of the parameters of the fit.
    fn gradient(&self, parameters: &[f64]) -> Vec<f64>;
}

impl From<SimulationRequest> for Condition {
    /// A condition of a simulation of numbers alone, which has no derived value.
    fn from(request: SimulationRequest) -> Self {
        Self {
            request,
            model: None,
            derived: Vec::new(),
            pinned: Vec::new(),
            host: Vec::new(),
        }
    }
}

impl Derived {
    /// The value of the form at the values of the parameters, on the linear scale.
    fn value(&self, parameters: &[f64]) -> f64 {
        let linear = self.terms.iter().fold(self.constant, |sum, term| {
            sum + term.factor * parameters[term.parameter]
        });
        match &self.form {
            // a value which is the form alone is its value, not `0 + value`, which is the
            // value of a host bitwise also where it is `-0.0`
            Some(form) if self.terms.is_empty() && self.constant == 0.0 => form.value(parameters),
            Some(form) => linear + form.value(parameters),
            None => linear,
        }
    }
}

/// One term of a linear form of a [`Derived`] value.
#[derive(Clone, Copy, Debug)]
pub struct Term {
    /// The position of the parameter in the parameters of the fit.
    pub parameter: usize,
    /// What the value of that parameter is multiplied by.
    pub factor: f64,
}

/// A curve resolved against the simulation of its condition.
#[derive(Debug)]
struct Resolved {
    /// Where the residuals of the curve start in the vector of the residuals.
    offset: usize,
    /// The column of the observable in the table of the condition.
    column: usize,
    /// The row of every measurement in that table.
    rows: Vec<usize>,
    /// The measurements.
    values: Vec<f64>,
    /// The standard deviation of every measurement, which its residual is divided by; the
    /// ones of a curve whose standard deviation is a column of its condition are never read.
    noise: Vec<f64>,
    /// The weight of the curve, which every residual of it is multiplied by.
    weight: f64,
    /// The noise model of the curve, resolved against the table of its condition; `None` for
    /// the weighted least squares of a curve without one.
    likelihood: Option<ResolvedLikelihood>,
    /// The reduction of the column the measurements are compared with, `None` for a curve
    /// which reads the column at its [`Resolved::rows`], which a curve of a reduction has none
    /// of.
    reduction: Option<Reduction>,
    /// The times of the measurements of a reduction which interpolates, in the time of the
    /// reduction ([`Reduction::At`]); empty for every other curve.
    grid: Vec<f64>,
    /// Whether the residuals subtract the prediction of the first measurement, see
    /// [`Curve::baseline`].
    baseline: bool,
    /// The times of the rows the reduction skips, see [`Curve::skip`].
    skip: Vec<f64>,
    /// The column of every argument of a [`Reduction::Formula`] in the table of the condition;
    /// empty for every other curve.
    arguments: Vec<usize>,
}

/// The noise model of a curve, with the column of its standard deviation resolved.
#[derive(Clone, Copy, Debug)]
struct ResolvedLikelihood {
    /// The distribution of the noise of every measurement of the curve.
    distribution: NoiseKind,
    /// The column of the standard deviation of a measurement in the table of the condition,
    /// `None` for a curve whose standard deviations are the numbers of its request.
    noise_column: Option<usize>,
}

/// The two residual rows of one measurement of a curve of a likelihood and what their
/// derivatives are built from, see [`Resolved::rows_of`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct Rows {
    /// The standard deviation of the measurement, which is positive and may be infinite.
    pub(crate) sigma: f64,
    /// The deviation of the measurement over it, `(column - value) / sigma`.
    pub(crate) r: f64,
    /// The residual of the data, without the weight of the curve.
    pub(crate) data: f64,
    /// The root of `2 |r|`, which the residual of the data of a Laplace kind is with the
    /// sign of `r`, and which the derivative of that residual divides by.
    deviation_root: f64,
    /// The root of `2 term + offset`, the residual of the scale of the noise, without the
    /// weight of the curve as well; its derivative divides by it.
    pub(crate) scale_root: f64,
}

/// Whether a number is a standard deviation of a measurement at runtime: positive, where an
/// infinity is the one of a measurement which carries no information and zero, a negative
/// value and `NaN` are none of it.
///
/// The standard deviations a request gives are checked when the curve is resolved; a column
/// of the simulation is whatever the model computes, so a fit reads it every time.
fn usable_sigma(sigma: f64) -> bool {
    sigma > 0.0
}

impl Resolved {
    /// The number of rows of the curve in the residuals of the fit: one per measurement, and
    /// one more per measurement for the scale of the noise of a likelihood.
    fn n_rows(&self) -> usize {
        self.values.len() * if self.likelihood.is_some() { 2 } else { 1 }
    }

    /// One likelihood evaluation per observation, writing its data and scale
    /// into their two contiguous blocks in the original residual order.
    fn write_likelihood(&self, out: &mut [f64], mut rows_of: impl FnMut(usize) -> Option<Rows>) {
        let (data, scale) = out.split_at_mut(self.values.len());
        for (i, (d, s)) in data.iter_mut().zip(scale).enumerate() {
            if let Some(rows) = rows_of(i) {
                *d = rows.data * self.weight;
                *s = rows.scale_root * self.weight;
            } else {
                *d = FAILED_RESIDUAL;
                *s = FAILED_RESIDUAL;
            }
        }
    }

    /// The rows of the column of the curve in a table, with their times in the time of a
    /// reduction.
    fn column_of<'a>(&self, table: &'a SimulationResult, columns: usize, shift: f64) -> Column<'a> {
        self.column_at(table, columns, shift, self.column)
    }

    /// The rows of a column of a table, with their times shifted.
    fn column_at<'a>(
        &self,
        table: &'a SimulationResult,
        columns: usize,
        shift: f64,
        column: usize,
    ) -> Column<'a> {
        Column {
            times: (0..table.n_rows)
                .map(|row| table.values[row * columns] + shift)
                .collect(),
            shift,
            values: &table.values,
            columns,
            column,
        }
    }

    /// The column of the argument `k` of a formula of the curve, with the times of the
    /// reduction of the argument.
    fn argument<'a>(
        &self,
        formula: &crate::FormulaReduction,
        table: &'a SimulationResult,
        columns: usize,
        k: usize,
    ) -> Column<'a> {
        let shift = formula.arguments[k]
            .reduction
            .as_ref()
            .map_or(0.0, Reduction::time_shift);
        self.column_at(table, columns, shift, self.arguments[k])
    }

    /// What every measurement of the curve is compared with: the column at its row, or the
    /// reduction of the column.
    ///
    /// # Errors
    ///
    /// If the analysis of a [`Reduction::Pk`] fails, which the start of the fit has shown it
    /// does not for the table of the condition.
    fn predictions(
        &self,
        table: &SimulationResult,
        columns: usize,
    ) -> Result<Vec<f64>, EngineError> {
        let mut predictions = match &self.reduction {
            Some(Reduction::Formula(formula)) => formula
                .values(
                    &|k| self.argument(formula, table, columns, k),
                    &self.grid,
                    self.values.len(),
                )
                .map_err(EngineError::Internal)?,
            None => self
                .rows
                .iter()
                .map(|row| table.values[row * columns + self.column])
                .collect(),
            Some(Reduction::Pk(pk)) if pk.dose_column.is_some() => {
                let shift = pk.time_shift;
                let value = pk
                    .dosed_value(
                        &self.column_of(table, columns, shift),
                        &self.column_at(table, columns, shift, self.arguments[0]),
                    )
                    .map_err(EngineError::Internal)?;
                vec![value; self.values.len()]
            }
            Some(reduction) => {
                let full = self.column_of(table, columns, reduction.time_shift());
                match crate::reduction::Skipped::of(&full, &self.skip)
                    .map_err(EngineError::Internal)?
                {
                    None => reduction.values(&full, &self.grid, self.values.len()),
                    Some(kept) => reduction.values(&kept.column(), &self.grid, self.values.len()),
                }
                .map_err(EngineError::Internal)?
            }
        };
        if self.baseline {
            // the residuals to the baseline compare the change since the first measurement,
            // `f - f[0]`, the first one subtracted from every one
            let first = predictions[0];
            for prediction in &mut predictions {
                *prediction -= first;
            }
        }
        Ok(predictions)
    }

    /// The derivatives of the reduction of the curve in every varying target, `targets` per
    /// measurement, out of the sensitivities of its column (`derivatives` of a row and a
    /// column); `None` for a curve which reads its column at its rows, whose derivatives are
    /// the sensitivities of those rows themselves.
    fn reduced_derivatives<'a>(
        &self,
        table: &SimulationResult,
        columns: usize,
        targets: usize,
        derivatives: &impl Fn(usize, usize) -> &'a [f64],
    ) -> Result<Option<Vec<f64>>, EngineError> {
        let Some(reduction) = &self.reduction else {
            return Ok(None);
        };
        if let Reduction::Pk(pk) = reduction
            && pk.dose_column.is_some()
        {
            let shift = pk.time_shift;
            let one = pk
                .dosed_derivatives(
                    &self.column_of(table, columns, shift),
                    &self.column_at(table, columns, shift, self.arguments[0]),
                    targets,
                    |row| derivatives(row, self.column),
                    |row| derivatives(row, self.arguments[0]),
                )
                .map_err(EngineError::Internal)?;
            let mut out = Vec::with_capacity(self.values.len() * targets);
            for _ in 0..self.values.len() {
                out.extend_from_slice(&one);
            }
            return Ok(Some(out));
        }
        if let Reduction::Formula(formula) = reduction {
            return formula
                .derivatives(
                    &|k| self.argument(formula, table, columns, k),
                    &self.grid,
                    self.values.len(),
                    targets,
                    &|k, row| derivatives(row, self.arguments[k]),
                )
                .map(Some)
                .map_err(EngineError::Internal);
        }
        let full = self.column_of(table, columns, reduction.time_shift());
        match crate::reduction::Skipped::of(&full, &self.skip).map_err(EngineError::Internal)? {
            None => reduction.derivatives(&full, &self.grid, self.values.len(), targets, |row| {
                derivatives(row, self.column)
            }),
            Some(kept) => reduction.derivatives(
                &kept.column(),
                &self.grid,
                self.values.len(),
                targets,
                |row| derivatives(kept.rows[row], self.column),
            ),
        }
        .map(Some)
        .map_err(EngineError::Internal)
    }

    /// The residual rows of a curve of the host from its predictions, as [`Point::residuals`]
    /// writes the rows of every other reduction: the baseline subtracted, then the weighted
    /// least squares or the two rows per measurement of a likelihood.
    fn rows_from(&self, mut predictions: Vec<f64>) -> Vec<f64> {
        if self.baseline {
            let first = predictions[0];
            for prediction in &mut predictions {
                *prediction -= first;
            }
        }
        let Some(likelihood) = self.likelihood else {
            return predictions
                .iter()
                .zip(self.values.iter())
                .zip(self.noise.iter())
                .map(|((prediction, value), noise)| {
                    least_squares(prediction - value, *noise, self.weight)
                })
                .collect();
        };
        let rows: Vec<Option<Rows>> = predictions
            .iter()
            .enumerate()
            .map(|(at, prediction)| {
                measurement_rows(
                    likelihood.distribution,
                    self.noise[at],
                    self.values[at],
                    *prediction,
                )
            })
            .collect();
        let data = rows
            .iter()
            .map(|rows| rows.map_or(FAILED_RESIDUAL, |rows| rows.data * self.weight));
        let scale = rows
            .iter()
            .map(|rows| rows.map_or(FAILED_RESIDUAL, |rows| rows.scale_root * self.weight));
        data.chain(scale).collect()
    }

    /// The two residual rows of the measurement `at` of a curve of the likelihood, without
    /// the weight of the curve, `None` for a measurement whose standard deviation is none
    /// ([`FAILED_RESIDUAL`] for both of them).
    ///
    /// The row of the data is the deviation of the measurement over its standard deviation,
    /// and for a Laplace kind the root of twice its absolute value with its sign, so that
    /// half its square is the deviation the negative log-likelihood of that kind carries.
    /// The row of the scale is `sqrt(2 term + offset)` of the term `ln(sigma) + c`, which a
    /// log kind adds the measurement to, since its density carries it; the offset of the row
    /// keeps the term of a small standard deviation above zero, see [`LIKELIHOOD_OFFSET`].
    ///
    /// Both rows of a measurement of an infinite standard deviation are zero. An infinity is
    /// no claim that a measurement has infinite noise, whose density would carry the
    /// logarithm of it; it is what [`Curve::noise`] says a measurement which carries no
    /// information is, and such a measurement contributes nothing to the cost of a
    /// likelihood as it contributes nothing to the one of a weighted least squares: its two
    /// rows hold their places in the residual vector and say nothing in either of them. Its
    /// deviation is `+-0.0` by the arithmetic itself and the term of its scale is the one
    /// case of its own.
    fn rows_of(
        &self,
        table: &SimulationResult,
        columns: usize,
        likelihood: ResolvedLikelihood,
        weights: Option<&[sbmlsim_timecourse::Weight]>,
        at: usize,
        prediction: f64,
    ) -> Option<Rows> {
        // a curve of an interpolation reads its noise column interpolated at the time of the
        // measurement as its column (`weights`, see `noise_weights`), every other reduction
        // has no noise column, see `resolve`
        let sigma = match (likelihood.noise_column, weights) {
            (Some(column), Some(weights)) => {
                let weight = weights[at];
                weight.apply(
                    table.values[weight.lower * columns + column],
                    table.values[weight.upper * columns + column],
                )
            }
            (Some(column), None) => table.values[self.rows[at] * columns + column],
            (None, _) => self.noise[at],
        };
        measurement_rows(likelihood.distribution, sigma, self.values[at], prediction)
    }

    /// The weights of the rows of the table at the times of the measurements of a curve of an
    /// interpolation ([`Reduction::At`]) with a noise column, which the noise column and its
    /// derivative are read with, once per evaluation of the curve, the rows of the table (of the
    /// rows a `skip` keeps); `None` for every other curve.
    fn noise_weights(
        &self,
        table: &SimulationResult,
        columns: usize,
    ) -> Result<Option<Vec<sbmlsim_timecourse::Weight>>, EngineError> {
        let (Some(likelihood), Some(reduction)) = (&self.likelihood, &self.reduction) else {
            return Ok(None);
        };
        if likelihood.noise_column.is_none() {
            return Ok(None);
        }
        let column = self.column_of(table, columns, reduction.time_shift());
        let kept =
            crate::reduction::Skipped::of(&column, &self.skip).map_err(EngineError::Internal)?;
        Ok(Some(match kept {
            None => reduction.weights(&column, &self.grid),
            Some(kept) => reduction
                .weights(&kept.column(), &self.grid)
                .into_iter()
                .map(|weight| sbmlsim_timecourse::Weight {
                    lower: kept.rows[weight.lower],
                    upper: kept.rows[weight.upper],
                    ..weight
                })
                .collect(),
        }))
    }
}

/// The two residual rows of a measurement of a curve of a likelihood of the noise `kind`
/// and the standard deviation `sigma`, see [`Resolved::rows_of`]; `None` for a standard
/// deviation which is none.
pub(crate) fn measurement_rows(
    kind: NoiseKind,
    sigma: f64,
    value: f64,
    prediction: f64,
) -> Option<Rows> {
    if !usable_sigma(sigma) {
        return None;
    }
    // the difference is divided by the standard deviation and not multiplied by its
    // reciprocal, which rounds once more, as the residual of a least squares is
    let r = (prediction - value) / sigma;
    let deviation_root = (2.0 * r.abs()).sqrt();
    let data = if kind.laplace() {
        r.signum() * deviation_root
    } else {
        r
    };
    let term = sigma.ln() + if kind.logarithmic() { value } else { 0.0 } + kind.constant();
    let offset = LIKELIHOOD_OFFSET
        + if kind.logarithmic() {
            (-2.0 * value).max(0.0)
        } else {
            0.0
        };
    Some(Rows {
        sigma,
        r,
        data,
        deviation_root,
        // the scale of a measurement which carries no information says nothing, where
        // the term of an infinite standard deviation would be an infinity
        scale_root: if sigma.is_finite() {
            (2.0 * term + offset).max(0.0).sqrt()
        } else {
            0.0
        },
    })
}

/// What the curves of the host of a condition read of its table, see [`PointHost`]; `None`
/// for a condition without a curve of the host.
fn point_host(curves: &[Resolved]) -> Option<PointHost> {
    let mut host: Option<PointHost> = None;
    for curve in curves {
        let Some(Reduction::Host(reduction)) = &curve.reduction else {
            continue;
        };
        let into = host.get_or_insert_with(|| PointHost {
            symbols: Vec::new(),
            columns: Vec::new(),
            time_shift: reduction.time_shift,
        });
        for (symbol, column) in reduction.symbols.iter().zip(&curve.arguments) {
            if !into.symbols.contains(symbol) {
                into.symbols.push(symbol.clone());
                into.columns.push(*column);
            }
        }
    }
    host
}

/// One condition of the fit: what to simulate and which residuals its table carries.
#[derive(Debug)]
struct Point {
    /// The request of the condition, whose varying targets are [`Point::varying`].
    request: SimulationRequest,
    /// The parameters of the fit and then the targets of its derived values, the varying
    /// targets of the request, see [`Point::values`].
    varying: Vec<String>,
    /// Sensitivity scales in the original parameter order, including fixed profile parameters.
    linear_targets: Vec<String>,
    /// Expected layout for a host sensitivity table, known when the start integrated.
    sensitivity_layout: Option<(usize, Vec<String>)>,
    /// The request prepared with those varying targets on the batch; `None` for a problem whose
    /// tables a host hands in ([`Opening::resolve`]).
    #[cfg(feature = "native")]
    prepared: Option<PreparedSimulation>,
    /// The model of the condition, its index in the models of the problem.
    model: usize,
    /// The same condition with the forward sensitivities of all of those targets, which give
    /// the block of the jacobian of the condition in one simulation ([`Point::links`]); `None`
    /// for a fit of the differences.
    #[cfg(feature = "native")]
    sensitive: Option<PreparedSimulation>,
    /// The number of columns of its table, for the index of a value.
    columns: usize,
    /// The curves which are read off its table.
    curves: Vec<Resolved>,
    /// The number of residuals of those curves.
    n_residuals: usize,
    /// The values of the condition which follow the parameters, in the order they were
    /// appended to its varying targets, see [`Derived`]; empty for a condition of numbers.
    derived: Vec<Derived>,
    /// The parameters whose targets the condition holds at a value of its own, see
    /// [`Pinned`].
    pinned: Vec<Pinned>,
    /// What the curves over a dimension read off its table, one entry per curve and point of
    /// its dimension which is this condition, see [`Interpolated`]: the predictions of such a
    /// curve follow the residuals of the condition in its output.
    nodes: Vec<Resolved>,
    /// Where the predictions of every node begin after the residuals of the condition, in
    /// measurements.
    node_starts: Vec<usize>,
    /// What the question of the host reads of the table of the condition, `None` for a
    /// condition without a curve of the host, see [`PointHost`].
    host: Option<PointHost>,
    /// The targets whose values the host derives, the last varying targets of the request,
    /// see [`Condition::host`].
    derive: Vec<String>,
    /// The curves and the nodes of a condition whose integration failed at the start of the
    /// fit, which every evaluation resolves against its table; `None` for a condition whose
    /// curves were resolved against its table at the start.
    deferred: Option<Deferred>,
}

/// The curves and the nodes of a condition whose integration failed at the start of the fit.
///
/// sbmlsim did not simulate the start values of the parameters before a fit, its runs start
/// at their own starts: a condition which does not integrate at the start of the fit is a
/// point of the search where the evaluation fails ([`FAILED_RESIDUAL`]), not a fit which
/// cannot be built. Its curves have no table to be resolved against, so [`Point::curves`] and
/// [`Point::nodes`] are stand-ins of the layout of its residuals and outputs (their offsets,
/// measurements, noise and reductions), and every evaluation of the condition resolves them
/// against the table it simulated, with the same rules and checks as at the start.
#[derive(Debug, Default)]
struct Deferred {
    /// Every curve of the condition with its index in the definition and the offset of its
    /// residuals, in the order of [`Point::curves`].
    curves: Vec<(usize, Curve, usize)>,
    /// Every node of the condition with the index of its curve in the definition, the curve
    /// with the reduction of its point, in the order of [`Point::nodes`].
    nodes: Vec<(usize, Curve)>,
}

/// The curves and the nodes of a condition resolved against a table, see [`Deferred`].
struct Read {
    /// The number of columns of the table.
    columns: usize,
    /// The curves, in the order of [`Point::curves`].
    curves: Vec<Resolved>,
    /// The nodes, in the order of [`Point::nodes`].
    nodes: Vec<Resolved>,
    /// What the question of the host reads of the table, see [`point_host`].
    host: Option<PointHost>,
}

/// The curves and the nodes of a condition which an evaluation reads off its table, see
/// [`Point::reading`].
struct Reading<'a> {
    /// The number of columns of the table, for the index of a value.
    columns: usize,
    /// The curves of the condition.
    curves: &'a [Resolved],
    /// The nodes of the condition.
    nodes: &'a [Resolved],
    /// What the question of the host reads of the table.
    host: Option<&'a PointHost>,
}

impl Deferred {
    /// The curves and the nodes resolved against the table of an evaluation; a curve which does
    /// not fit it is an error of the request, as it is a refusal of the fit at the start.
    fn read(&self, table: &SimulationResult) -> Result<Read, EngineError> {
        let failure = |err: FitError| EngineError::Request(err.to_string());
        let curves = self
            .curves
            .iter()
            .map(|(at, curve, offset)| resolve(*at, curve, Some(table), *offset))
            .collect::<Result<Vec<Resolved>, FitError>>()
            .map_err(failure)?;
        let nodes = self
            .nodes
            .iter()
            .map(|(at, curve)| resolve(*at, curve, Some(table), 0))
            .collect::<Result<Vec<Resolved>, FitError>>()
            .map_err(failure)?;
        Ok(Read {
            columns: table.columns.len(),
            host: point_host(&curves),
            curves,
            nodes,
        })
    }
}

/// What the curves of the host of a condition read of its table: the finite time points of the
/// table, shifted, and the columns of the symbols of their observables, which follow the
/// residuals and the predictions of the nodes in the output of the condition (the number of the
/// rows, the times and then every column), see [`Point::residuals`].
#[derive(Clone, Debug)]
struct PointHost {
    /// The symbols, in the order of the first curve which reads each of them.
    symbols: Vec<String>,
    /// The column of every symbol in the table of the condition.
    columns: Vec<usize>,
    /// What is added to the time of every row.
    time_shift: f64,
}

/// The values of the varying targets of a condition at the values of the parameters: the
/// parameters themselves, the pins of the condition in their place, and then the linear forms
/// of its derived values, which read the parameters and not the pins.
///
/// A condition without derived values and pins hands the values of the parameters through,
/// so the common fit allocates nothing per simulation.
fn varying_values<'a>(
    derived: &[Derived],
    pinned: &[Pinned],
    parameters: &'a [f64],
) -> Cow<'a, [f64]> {
    if derived.is_empty() && pinned.is_empty() {
        return Cow::Borrowed(parameters);
    }
    let mut values = Vec::with_capacity(parameters.len() + derived.len());
    values.extend_from_slice(parameters);
    for pin in pinned {
        values[pin.parameter] = pin.value;
    }
    values.extend(derived.iter().map(|value| value.value(parameters)));
    Cow::Owned(values)
}

/// How the sensitivity of a varying target of a condition enters a column of the jacobian of
/// the search space, see [`Point::links`].
///
/// The target of a parameter has one link, to the column of its parameter, and the target of
/// a derived value one per term and per parameter of its form which is searched, so a column
/// is the sum of the sensitivities of every target which follows its parameter: the chain
/// rule.
#[derive(Clone, Copy, Debug)]
struct Link {
    /// The varying target, its index in the sensitivities of the condition.
    target: usize,
    /// The column of the search space.
    column: usize,
    /// The derivative of the value of the target in the point of that column: the derivative
    /// of the scale of the parameter, times the factor of the term of a derived value or the
    /// partial derivative of its form.
    factor: f64,
}

impl Point {
    /// The values of the varying targets of the condition at the values of the parameters,
    /// in the order [`Problem::new`] prepared them in, see [`varying_values`], and then the
    /// values the host derived for its targets (`host`, empty for a condition without them).
    fn values<'a>(&self, parameters: &'a [f64], host: &[f64]) -> Cow<'a, [f64]> {
        let values = varying_values(&self.derived, &self.pinned, parameters);
        if host.is_empty() {
            return values;
        }
        let mut values = values.into_owned();
        values.extend_from_slice(host);
        Cow::Owned(values)
    }

    /// The links of the jacobian of the condition, the chain rule from the sensitivities of its
    /// varying targets to the columns of the search space, see [`Link`].
    ///
    /// `factors` is, per parameter of the fit, the column of the search space it takes its
    /// value from and the derivative of that value in it ([`Scale::derivative`]), `None` for a
    /// parameter which is held at a value. The target of a parameter is the parameter itself,
    /// unless the condition pins it, whose value does not follow the parameter here; the
    /// target of a derived value `constant + Σ factor * p` follows every parameter of its
    /// terms with the factor of the term, which reads the parameter and not a pin, and every
    /// parameter of its form with the partial derivative of the form at `parameters`, the
    /// values of the parameters of the fit.
    fn links(&self, factors: &[Option<(usize, f64)>], parameters: &[f64]) -> Vec<Link> {
        let mut links = Vec::with_capacity(factors.len() + self.derived.len());
        for (target, factor) in factors.iter().enumerate() {
            if let Some((column, factor)) = factor
                && !self.pinned.iter().any(|pin| pin.parameter == target)
            {
                links.push(Link {
                    target,
                    column: *column,
                    factor: *factor,
                });
            }
        }
        for (at, value) in self.derived.iter().enumerate() {
            for term in &value.terms {
                if let Some((column, factor)) = factors[term.parameter] {
                    links.push(Link {
                        target: factors.len() + at,
                        column,
                        factor: term.factor * factor,
                    });
                }
            }
            if let Some(form) = &value.form {
                let gradient = form.gradient(parameters);
                for (parameter, derivative) in form.parameters().iter().zip(gradient) {
                    if let Some((column, factor)) = factors[*parameter] {
                        links.push(Link {
                            target: factors.len() + at,
                            column,
                            factor: derivative * factor,
                        });
                    }
                }
            }
        }
        links
    }

    /// The length of the output of the condition: its residuals and the predictions of its
    /// nodes.
    fn n_outputs(&self) -> usize {
        self.n_residuals
            + self
                .nodes
                .iter()
                .map(|node| node.values.len())
                .sum::<usize>()
    }

    /// The predictions of a node of the condition in its output, see [`Point::residuals`].
    fn node_output<'a>(&self, output: &'a [f64], node: usize) -> &'a [f64] {
        &output[self.n_residuals + self.node_starts[node]..][..self.nodes[node].values.len()]
    }

    /// The prediction and its derivatives of every measurement of a node of the condition in
    /// its block of the jacobian, `k + 1` values per measurement, see [`Point::block`].
    fn node_block<'a>(&self, block: &'a [f64], node: usize, k: usize) -> &'a [f64] {
        &block[self.n_residuals * k + self.node_starts[node] * (k + 1)..]
            [..self.nodes[node].values.len() * (k + 1)]
    }

    /// Calls `f` with the curves and the nodes of the condition resolved against a table: the
    /// ones resolved at the start, or, for a condition whose integration failed there, the ones
    /// [`Deferred`] resolves against this table.
    fn reading<T>(
        &self,
        table: &SimulationResult,
        f: impl FnOnce(Reading<'_>) -> Result<T, EngineError>,
    ) -> Result<T, EngineError> {
        match &self.deferred {
            None => f(Reading {
                columns: self.columns,
                curves: &self.curves,
                nodes: &self.nodes,
                host: self.host.as_ref(),
            }),
            Some(deferred) => {
                let read = deferred.read(table)?;
                f(Reading {
                    columns: read.columns,
                    curves: &read.curves,
                    nodes: &read.nodes,
                    host: read.host.as_ref(),
                })
            }
        }
    }

    /// The output of the condition: the residuals of its curves, in the order of the curves,
    /// and then what every node reads, its predictions, which the curves over a dimension
    /// interpolate ([`Interpolated`]).
    ///
    /// The rows of a curve of a likelihood are the residuals of its data and then the ones of
    /// the scale of their noise, which is the layout of its block of the jacobian as well.
    fn residuals(&self, table: &SimulationResult) -> Result<Vec<f64>, EngineError> {
        self.reading(table, |read| self.residuals_of(table, &read))
    }

    /// The output of the condition, see [`Point::residuals`], of its curves and nodes as
    /// `read` resolved them against the table.
    fn residuals_of(
        &self,
        table: &SimulationResult,
        read: &Reading<'_>,
    ) -> Result<Vec<f64>, EngineError> {
        let mut out = Vec::with_capacity(self.n_outputs());
        for curve in read.curves {
            if matches!(curve.reduction, Some(Reduction::Host(_))) {
                // the rows of a curve of the host are written once the host answered, see
                // `Problem::write_host`
                out.extend(std::iter::repeat_n(0.0, curve.n_rows()));
                continue;
            }
            if let Some(Reduction::Formula(formula)) = &curve.reduction
                && formula.outside(
                    &|k| curve.argument(formula, table, read.columns, k),
                    &curve.grid,
                )
            {
                // an interpolation over a column outside of its values fails the curve
                out.extend(std::iter::repeat_n(FAILED_RESIDUAL, curve.n_rows()));
                continue;
            }
            if curve.likelihood.is_none() && curve.reduction.is_none() && !curve.baseline {
                for ((row, value), noise) in curve
                    .rows
                    .iter()
                    .zip(curve.values.iter())
                    .zip(curve.noise.iter())
                {
                    out.push(least_squares(
                        table.values[row * read.columns + curve.column] - value,
                        *noise,
                        curve.weight,
                    ));
                }
                continue;
            }
            let predictions = curve.predictions(table, read.columns)?;
            let Some(likelihood) = curve.likelihood else {
                for ((prediction, value), noise) in predictions
                    .iter()
                    .zip(curve.values.iter())
                    .zip(curve.noise.iter())
                {
                    out.push(least_squares(prediction - value, *noise, curve.weight));
                }
                continue;
            };
            let weights = curve.noise_weights(table, read.columns)?;
            let start = out.len();
            out.resize(start + curve.n_rows(), 0.0);
            curve.write_likelihood(&mut out[start..], |at| {
                curve.rows_of(
                    table,
                    read.columns,
                    likelihood,
                    weights.as_deref(),
                    at,
                    predictions[at],
                )
            });
        }
        for node in read.nodes {
            out.extend(node.predictions(table, read.columns)?);
        }
        if let Some(host) = read.host {
            let rows: Vec<usize> = (0..table.n_rows)
                .filter(|&row| table.values[row * read.columns].is_finite())
                .collect();
            out.push(rows.len() as f64);
            out.extend(
                rows.iter()
                    .map(|&row| table.values[row * read.columns] + host.time_shift),
            );
            for &column in &host.columns {
                out.extend(
                    rows.iter()
                        .map(|&row| table.values[row * read.columns + column]),
                );
            }
        }
        Ok(out)
    }

    /// The time and the columns of the question of the host in an output of the condition, see
    /// [`PointHost`].
    fn host_point(&self, output: &[f64], index: usize) -> Option<HostPoint> {
        let host = self.host.as_ref()?;
        let data = &output[self.n_outputs()..];
        let n = data[0] as usize;
        let time = data[1..=n].to_vec();
        let columns = host
            .symbols
            .iter()
            .enumerate()
            .map(|(k, symbol)| (symbol.clone(), data[1 + n * (k + 1)..][..n].to_vec()))
            .collect();
        Some(HostPoint {
            index,
            time,
            columns,
        })
    }

    /// The block of the jacobian of the condition out of the sensitivities of its table: the
    /// derivative of every residual of its curves in every parameter of the search space,
    /// `n_residuals * k` row major in the order of its curves.
    ///
    /// `links` carries the sensitivity of every varying target of the condition into the
    /// columns of the search space it follows ([`Point::links`]): the derivative of a residual
    /// in a column is the sum of its sensitivities times the factor of every link to it.
    ///
    /// The two rows of a measurement of a likelihood are the chain rule of its residuals: the
    /// one of its data follows the column of the curve and, where its standard deviation is a
    /// column of the condition, that column as well, the one of the scale of its noise only
    /// the latter. The rows of a measurement whose standard deviation is none are zero, as
    /// the derivative of its constant [`FAILED_RESIDUAL`] is, and so are the rows of one
    /// whose standard deviation is infinite, whose residuals are zero.
    fn block(
        &self,
        table: &SimulationResult,
        links: &[Link],
        k: usize,
    ) -> Result<Vec<f64>, EngineError> {
        self.reading(table, |read| self.block_of(table, &read, links, k))
    }

    /// The block of the jacobian of the condition, see [`Point::block`], of its curves and
    /// nodes as `read` resolved them against the table.
    fn block_of(
        &self,
        table: &SimulationResult,
        read: &Reading<'_>,
        links: &[Link],
        k: usize,
    ) -> Result<Vec<f64>, EngineError> {
        let Some(sensitivities) = &table.sensitivities else {
            return Err(EngineError::Internal(
                "the simulation of a condition of a fit answered no sensitivities".to_string(),
            ));
        };
        let targets = sensitivities.parameters.len();
        let mut out =
            vec![0.0; self.n_residuals * k + (self.n_outputs() - self.n_residuals) * (k + 1)];
        let derivatives = |row: usize, column: usize| {
            &sensitivities.values[(row * read.columns + column) * targets..][..targets]
        };
        let mut at = 0;
        for curve in read.curves {
            // the derivative of what every measurement is compared with in every target: the
            // sensitivities of the column at its row, or their reduction
            let reduced = curve.reduced_derivatives(table, read.columns, targets, &derivatives)?;
            let dprediction = |point: usize| -> &[f64] {
                match &reduced {
                    Some(values) => &values[point * targets..][..targets],
                    None => derivatives(curve.rows[point], curve.column),
                }
            };
            let n = curve.values.len();
            let Some(likelihood) = curve.likelihood else {
                for (point, noise) in curve.noise.iter().enumerate() {
                    let scale = curve.weight / noise;
                    let values = dprediction(point);
                    // the derivative of the residual to the baseline is the one of the
                    // difference to the first prediction
                    let first = curve.baseline.then(|| dprediction(0));
                    for link in links {
                        let value = match first {
                            Some(first) => values[link.target] - first[link.target],
                            None => values[link.target],
                        };
                        out[(at + point) * k + link.column] += value * scale * link.factor;
                    }
                }
                at += n;
                continue;
            };
            let predictions = match &curve.reduction {
                None => Vec::new(),
                Some(_) => curve.predictions(table, read.columns)?,
            };
            let weights = curve.noise_weights(table, read.columns)?;
            for point in 0..n {
                let prediction = match &curve.reduction {
                    None => table.values[curve.rows[point] * read.columns + curve.column],
                    Some(_) => predictions[point],
                };
                let Some(rows) = curve.rows_of(
                    table,
                    read.columns,
                    likelihood,
                    weights.as_deref(),
                    point,
                    prediction,
                ) else {
                    continue;
                };
                let dcolumn = dprediction(point);
                let dnoise: Option<Vec<f64>> = likelihood.noise_column.map(|column| {
                    match &weights {
                        // the noise column of an interpolation is interpolated with the weights
                        // of its value, and so is its derivative
                        Some(weights) => {
                            let weight = weights[point];
                            let (lower, upper) = (
                                derivatives(weight.lower, column),
                                derivatives(weight.upper, column),
                            );
                            (0..targets)
                                .map(|t| weight.apply(lower[t], upper[t]))
                                .collect()
                        }
                        None => derivatives(curve.rows[point], column).to_vec(),
                    }
                });
                for link in links {
                    let dsigma = dnoise.as_ref().map_or(0.0, |values| values[link.target]);
                    let dr = (dcolumn[link.target] - rows.r * dsigma) / rows.sigma;
                    let ddata = if likelihood.distribution.laplace() {
                        // the residual of the data of a Laplace kind is the root it carries,
                        // which has no derivative where the deviation is zero, the minimum
                        // of that residual
                        if rows.r == 0.0 {
                            0.0
                        } else {
                            dr / rows.deviation_root
                        }
                    } else {
                        dr
                    };
                    let dscale = if rows.scale_root > 0.0 {
                        (dsigma / rows.sigma) / rows.scale_root
                    } else {
                        0.0
                    };
                    let weight = curve.weight * link.factor;
                    out[(at + point) * k + link.column] += ddata * weight;
                    out[(at + n + point) * k + link.column] += dscale * weight;
                }
            }
            at += 2 * n;
        }
        // what every node reads and its derivatives in the parameters of the search space,
        // which a curve over a dimension interpolates, see `Interpolated::write_block`
        let mut at = self.n_residuals * k;
        for node in read.nodes {
            let predictions = node.predictions(table, read.columns)?;
            let reduced = node.reduced_derivatives(table, read.columns, targets, &derivatives)?;
            for (point, prediction) in predictions.iter().enumerate() {
                let values = match &reduced {
                    Some(values) => &values[point * targets..][..targets],
                    None => derivatives(node.rows[point], node.column),
                };
                out[at] = *prediction;
                for link in links {
                    out[at + 1 + link.column] += values[link.target] * link.factor;
                }
                at += k + 1;
            }
        }
        Ok(out)
    }

    /// Writes the block of the jacobian of the condition into the one of the fit.
    fn write_block(&self, into: &mut [f64], block: &[f64], k: usize) {
        let mut at = 0;
        for curve in &self.curves {
            for row in 0..curve.n_rows() {
                let (from, to) = ((at + row) * k, (curve.offset + row) * k);
                into[to..to + k].copy_from_slice(&block[from..from + k]);
            }
            at += curve.n_rows();
        }
    }

    /// The block of the jacobian of the condition, in the layout of [`Point::block`], out of
    /// the differences of its outputs ([`Point::residuals`]): its output `at` at a point and
    /// the outputs `moved` of the points of the difference of every column of `stencils`, in
    /// their order ([`Problem::differences`]).
    ///
    /// A central difference one of whose points failed is the forward difference to the
    /// other one; `None` where another difference lost a point.
    fn difference_block(
        &self,
        stencils: &[Stencil],
        at: &[f64],
        moved: &[Option<Vec<f64>>],
    ) -> Option<Vec<f64>> {
        let k = stencils.len();
        let (n_residuals, n_outputs) = (self.n_residuals, self.n_outputs());
        let mut out = vec![0.0; n_residuals * k + (n_outputs - n_residuals) * (k + 1)];
        // the slot of the derivative of an output in a column, and of the value of a node
        let slot = |row: usize, column: Option<usize>| match (row < n_residuals, column) {
            (true, Some(column)) => row * k + column,
            (false, column) => {
                n_residuals * k + (row - n_residuals) * (k + 1) + column.map_or(0, |c| c + 1)
            }
            (true, None) => unreachable!("a residual carries no value in the block"),
        };
        for row in n_residuals..n_outputs {
            out[slot(row, None)] = at[row];
        }
        let mut first = 0;
        let mut values = Vec::with_capacity(2);
        for (column, stencil) in stencils.iter().enumerate() {
            let points = &moved[first..first + stencil.shifts().len()];
            first += points.len();
            let (stencil, points): (Stencil, Vec<&Vec<f64>>) = match (*stencil, points) {
                (Stencil::Central(h), [Some(above), None]) => (Stencil::Forward(h), vec![above]),
                (Stencil::Central(h), [None, Some(below)]) => (Stencil::Forward(-h), vec![below]),
                (stencil, points) => (
                    stencil,
                    points.iter().map(Option::as_ref).collect::<Option<_>>()?,
                ),
            };
            for row in 0..n_outputs {
                values.clear();
                values.extend(points.iter().map(|point| point[row]));
                out[slot(row, Some(column))] = stencil.quotient(at[row], &values);
            }
        }
        Some(out)
    }

    /// Writes [`FAILED_RESIDUAL`] for every residual of the condition into the vector of the
    /// fit, the residuals of a condition whose integration failed.
    fn write_failed(&self, into: &mut [f64]) {
        for curve in &self.curves {
            into[curve.offset..curve.offset + curve.n_rows()].fill(FAILED_RESIDUAL);
        }
    }

    /// Writes the residuals of the condition into the vector of the fit.
    fn write(&self, into: &mut [f64], residuals: &[f64]) {
        let mut at = 0;
        for curve in &self.curves {
            let n = curve.n_rows();
            into[curve.offset..curve.offset + n].copy_from_slice(&residuals[at..at + n]);
            at += n;
        }
    }
}

/// A curve over the points of a dimension, resolved: every measurement is compared with the
/// interpolation of what the curve reads in the conditions of the points around its x, see
/// [`Dimension`].
///
/// What the curve reads in the condition of a point is a node of that condition
/// ([`Point::nodes`]), which is computed on the thread of the condition as its residuals are,
/// so a table never leaves its thread; the residuals of the curve are made from the nodes
/// once every condition of the evaluation is done.
#[derive(Debug)]
struct Interpolated {
    /// Where the residuals of the curve start in the vector of the residuals.
    offset: usize,
    /// The measurements.
    values: Vec<f64>,
    /// The standard deviation of every measurement, which its residual is divided by.
    noise: Vec<f64>,
    /// The weight of the curve, which every residual of it is multiplied by.
    weight: f64,
    /// The distribution of the noise of a curve of a likelihood, whose standard deviations
    /// are the numbers of its request; `None` for the weighted least squares.
    likelihood: Option<NoiseKind>,
    /// The value of the dimension at every point.
    at: Vec<f64>,
    /// The x of every measurement and the points around it.
    brackets: Vec<Bracket>,
    /// The node of every point: the index of its condition and of the node there.
    nodes: Vec<(usize, usize)>,
}

/// The points a measurement of a curve over a dimension is interpolated between.
#[derive(Clone, Copy, Debug)]
struct Bracket {
    /// The x of the measurement.
    x: f64,
    /// The last point whose value is at most `x`.
    lower: usize,
    /// The point after it, `None` for a measurement at the value of `lower` or at the last
    /// point, which is compared with what the curve reads at `lower` alone.
    upper: Option<usize>,
}

impl Bracket {
    /// The points around `x` in strictly increasing values which cover it, as `numpy.interp`
    /// finds them: the last point at or below `x`, and the one after it unless `x` is its
    /// value or it is the last.
    fn of(x: f64, at: &[f64]) -> Bracket {
        let lower = at.partition_point(|value| *value <= x).saturating_sub(1);
        let upper = (lower + 1 < at.len() && at[lower] != x).then_some(lower + 1);
        Bracket { x, lower, upper }
    }
}

/// The value at `x` of the line through `(x0, y0)` and `(x1, y1)`, `y0` without the second
/// point: the arithmetic of `numpy.interp` operation for operation, its slope first and then
/// the step from the lower point, and from the upper one where that is `NaN` (an infinite
/// value of a point), so a curve over a dimension is the interpolation of sbmlsim bitwise.
fn interpolate(x: f64, (x0, y0): (f64, f64), upper: Option<(f64, f64)>) -> f64 {
    let Some((x1, y1)) = upper else {
        return y0;
    };
    let slope = (y1 - y0) / (x1 - x0);
    let value = slope * (x - x0) + y0;
    if !value.is_nan() {
        return value;
    }
    let value = slope * (x - x1) + y1;
    if value.is_nan() && y0 == y1 {
        y0
    } else {
        value
    }
}

impl Interpolated {
    /// The number of rows of the curve in the residuals of the fit: one per measurement, and
    /// one more per measurement for the scale of the noise of a likelihood.
    fn n_rows(&self) -> usize {
        self.values.len() * if self.likelihood.is_some() { 2 } else { 1 }
    }

    /// What every measurement is compared with, the interpolation of the predictions of the
    /// nodes in the outputs of the conditions of an evaluation; `None` when the integration of
    /// a condition of a point failed.
    fn predictions(&self, points: &[Point], outputs: &[Option<Vec<f64>>]) -> Option<Vec<f64>> {
        let reads = self
            .nodes
            .iter()
            .map(|(point, node)| {
                outputs[*point]
                    .as_deref()
                    .map(|output| points[*point].node_output(output, *node))
            })
            .collect::<Option<Vec<&[f64]>>>()?;
        Some(
            self.brackets
                .iter()
                .enumerate()
                .map(|(at, bracket)| {
                    interpolate(
                        bracket.x,
                        (self.at[bracket.lower], reads[bracket.lower][at]),
                        bracket
                            .upper
                            .map(|upper| (self.at[upper], reads[upper][at])),
                    )
                })
                .collect(),
        )
    }

    /// Writes the residuals of the curve into the vector of the fit, [`FAILED_RESIDUAL`] for
    /// every one of them when a condition of a point failed.
    fn write(&self, into: &mut [f64], predictions: Option<&[f64]>) {
        let n = self.values.len();
        let rows = &mut into[self.offset..self.offset + self.n_rows()];
        let Some(predictions) = predictions else {
            rows.fill(FAILED_RESIDUAL);
            return;
        };
        for (at, ((prediction, value), noise)) in predictions
            .iter()
            .zip(self.values.iter())
            .zip(self.noise.iter())
            .enumerate()
        {
            let Some(kind) = self.likelihood else {
                rows[at] = least_squares(prediction - value, *noise, self.weight);
                continue;
            };
            match measurement_rows(kind, *noise, *value, *prediction) {
                Some(measured) => {
                    rows[at] = measured.data * self.weight;
                    rows[n + at] = measured.scale_root * self.weight;
                }
                None => {
                    rows[at] = FAILED_RESIDUAL;
                    rows[n + at] = FAILED_RESIDUAL;
                }
            }
        }
    }

    /// Writes the rows of the curve into the jacobian of the fit: the interpolation of the
    /// derivatives of the nodes, through the chain rule of its residuals. A row of the scale
    /// of a noise is zero, since the standard deviation of a measurement is a number here,
    /// and so is every row of the curve when a condition of a point failed.
    fn write_block(
        &self,
        into: &mut [f64],
        points: &[Point],
        blocks: &[Option<Vec<f64>>],
        k: usize,
    ) {
        let Some(reads) = self
            .nodes
            .iter()
            .map(|(point, node)| {
                blocks[*point]
                    .as_deref()
                    .map(|block| points[*point].node_block(block, *node, k))
            })
            .collect::<Option<Vec<&[f64]>>>()
        else {
            return;
        };
        for (at, bracket) in self.brackets.iter().enumerate() {
            let lower = &reads[bracket.lower][at * (k + 1)..][..k + 1];
            let upper = bracket
                .upper
                .map(|upper| (self.at[upper], &reads[upper][at * (k + 1)..][..k + 1]));
            let x0 = self.at[bracket.lower];
            let value = |column: usize| {
                interpolate(
                    bracket.x,
                    (x0, lower[column]),
                    upper.map(|(x1, row)| (x1, row[column])),
                )
            };
            let noise = self.noise[at];
            // the derivative of the residual of the data in the interpolated prediction
            let scale = match self.likelihood {
                None => self.weight / noise,
                Some(kind) => {
                    let Some(rows) = measurement_rows(kind, noise, self.values[at], value(0))
                    else {
                        continue;
                    };
                    if !kind.laplace() {
                        self.weight / rows.sigma
                    } else if rows.r == 0.0 {
                        // the root of a Laplace kind has no derivative at its minimum
                        0.0
                    } else {
                        self.weight / rows.sigma / rows.deviation_root
                    }
                }
            };
            let row = &mut into[(self.offset + at) * k..][..k];
            for (parameter, derivative) in row.iter_mut().enumerate() {
                *derivative = value(1 + parameter) * scale;
            }
        }
    }
}

/// One point of a batch: a condition and the values of the parameters to simulate it at.
#[cfg(feature = "native")]
struct Shot<'a> {
    point: &'a Point,
    /// The position of the condition of the point in the conditions of the fit.
    condition: usize,
    values: &'a [f64],
}

/// The jacobian of a point out of the forward sensitivities, its residuals where they were asked
/// for, and the conditions whose blocks are the differences of their simulations, see
/// [`Problem::jacobian_of_sensitivities`].
#[cfg(feature = "native")]
type SensitivityJacobian = (Vec<f64>, Option<PointResiduals>, usize);

/// The outcome of the sensitivities of a condition: the block of its jacobian, its residuals
/// where they are read, and whether the block is finite.
#[cfg(feature = "native")]
type SensitivityOutcome = sbmlsim_batch::Outcome<(Vec<f64>, Option<Vec<f64>>, bool)>;

/// The block of the jacobian of a condition whose sensitivities failed, out of the differences
/// of its simulations, and its output at the point, see [`Problem::fallback_blocks`].
#[cfg(feature = "native")]
type Fallback = (Vec<f64>, Vec<f64>);

/// The varying targets of a condition and their values at a point, see
/// [`Problem::condition_values`].
pub type ConditionValues = (Vec<String>, Vec<f64>);

/// An evaluation of a fit: the values of the varying targets and the outputs of the conditions,
/// see [`Problem::residuals_of`].
pub(crate) type Evaluation<'a> = (&'a [f64], &'a [Option<Vec<f64>>]);

/// The function of a host which answers the question of its observables at an evaluation of a
/// fit ([`Reduction::Host`]), in the shapes of the round of the observables of a scan; an error
/// fails the evaluation.
pub type Observe = dyn Fn(&HostObservables) -> Result<HostObserved, String> + Send + Sync;

/// The problem of a fit, resolved against a loaded model and the pool of its batch.
///
/// The conditions are prepared once (`prepare` of the host), so an evaluation transfers the
/// values of the parameters and nothing else, and the column and the row of every measurement
/// are resolved once as well: an evaluation is one fan out of the conditions and the
/// arithmetic of the residuals, see [`Problem::residuals`].
pub struct Problem {
    #[cfg(feature = "native")]
    noise: Option<Arc<StaticNoise>>,
    /// The parameters an optimizer searches, which are the ones of the fit without the ones
    /// a profile holds at a value ([`Problem::fixing`]).
    free: Vec<Parameter>,
    /// One slot per varying target of the prepared requests, in their order: the parameter of
    /// the search space whose value it takes, or the value it is held at.
    slots: Vec<Slot>,
    /// The conditions of the fit and the curves they carry, shared with the problems which
    /// fix a parameter of it.
    points: Arc<Vec<Point>>,
    /// The curves over a dimension, which interpolate between the nodes of the conditions of
    /// their points, shared with those problems as well.
    interpolated: Arc<Vec<Interpolated>>,
    /// The priors of the parameters, whose rows come after every row of the curves, shared
    /// with those problems as well: the prior of a parameter a profile holds at a value is
    /// read where it is held.
    priors: Arc<Priors>,
    /// The rows of the curves and of the priors together.
    n_residuals: usize,
    /// Where the jacobian of a step comes from: [`JacobianChoice::Sensitivities`],
    /// [`JacobianChoice::DifferenceQuotient`] or [`JacobianChoice::CentralDifferences`],
    /// resolved once for the whole problem.
    jacobian: JacobianChoice,
    /// The simulations the problem ran, shared with the problems which fix a parameter of it
    /// so that a profile counts the simulations of its fits as well.
    simulations: Arc<AtomicU64>,
    /// The conditions whose sensitivities fell back to the central differences, shared as
    /// `simulations` is, see [`Problem::sensitivity_fallbacks`].
    fallbacks: Arc<AtomicU64>,
    /// The function which answers the questions of the host of a native evaluation, see
    /// [`Problem::with_host`]; `None` for a problem without one.
    host: Option<Arc<Observe>>,
    /// The function which derives the values of the targets of the host of the conditions
    /// before their simulations, see [`Problem::with_derive`]; `None` for a problem without
    /// one.
    derive: Option<Arc<Derive>>,
    /// Why the problem has no jacobian of the engine, see [`refused_jacobian`]; `None` for a
    /// problem which has one.
    refused_jacobian: Option<String>,
    /// The loss of the residuals of its curves.
    loss: Option<ResidualLoss>,
    /// The inner problem of a hierarchical fit, which its residuals are profiled over, see
    /// [`Problem::with_inner`]; `None` for a fit of every parameter.
    inner: Option<crate::inner::Shared>,
    /// The condition and the first row in the residuals of every curve of the definition,
    /// `None` for a curve over a dimension, which the rows of an inner problem name.
    curve_rows: Arc<Vec<Option<(usize, usize)>>>,
    /// The inner parameters of the evaluations of a hierarchical fit at their optimum, which
    /// the fit takes for the point it ends at, see [`Problem::inner_remembered`]; of this
    /// problem alone, not of the problems which fix a parameter of it.
    remembered: Mutex<Remembered>,
    /// The pool of the batch, shared with those problems as well: the instance of a thread is
    /// made once, whatever is fitted on it; `None` for a problem whose tables a host hands in
    /// ([`Opening::resolve`]), which evaluates nothing itself.
    #[cfg(feature = "native")]
    workers: Option<Arc<Workers>>,
}

/// The error of a point of a hierarchical fit where its inner parameters have no optimum.
fn no_inner_optimum() -> FitError {
    FitError::Inner(
        "has no optimum at the point: a condition of an inner measurement fails to integrate \
         there"
            .to_string(),
    )
}

/// The inner parameters of the evaluations of a hierarchical fit, by the bits of the values of
/// the varying targets of their point: of the evaluation of the lowest cost, which is the point
/// a population or a search of the best point ends at, and of the latest ones, which hold the
/// point a least squares ends at after the jacobian and the trial steps there. `None` for an
/// evaluation where a condition of an inner measurement failed.
#[derive(Debug, Default)]
struct Remembered {
    best: Option<(f64, Vec<u64>, Option<Vec<f64>>)>,
    latest: VecDeque<(Vec<u64>, Option<Vec<f64>>)>,
}

/// The bits of the values of the varying targets of a point, the key of [`Remembered`].
fn bits_of(values: &[f64]) -> Vec<u64> {
    values.iter().map(|value| value.to_bits()).collect()
}

impl Remembered {
    /// Keeps the inner parameters of an evaluation of the cost `cost`, of a fit of `k`
    /// parameters.
    fn keep(&mut self, values: &[f64], cost: f64, inner: Option<Vec<f64>>, k: usize) {
        let key = bits_of(values);
        // a cost which is no number is the lowest of none
        if cost < self.best.as_ref().map_or(f64::INFINITY, |best| best.0) {
            self.best = Some((cost, key.clone(), inner.clone()));
        }
        // the jacobian of central differences and some trial steps after it
        let capacity = 4 * (k + 1) + 32;
        while self.latest.len() >= capacity {
            self.latest.pop_front();
        }
        self.latest.push_back((key, inner));
    }

    /// The inner parameters of an evaluation at the values of the varying targets of a point.
    fn at(&self, values: &[f64]) -> Option<Option<Vec<f64>>> {
        let key = bits_of(values);
        if let Some((_, best, inner)) = &self.best
            && *best == key
        {
            return Some(inner.clone());
        }
        self.latest
            .iter()
            .rev()
            .find(|(at, _)| *at == key)
            .map(|(_, inner)| inner.clone())
    }
}

/// Where a varying target of the prepared requests takes its value from.
#[derive(Clone, Copy, Debug)]
enum Slot {
    /// The parameter at this index of the search space, on its scale.
    Free { at: usize, scale: Scale },
    /// A value the parameter is held at, on the linear scale.
    Fixed(f64),
}

impl std::fmt::Debug for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Problem")
            .field("parameters", &self.free.len())
            .field("fixed", &(self.slots.len() - self.free.len()))
            .field("conditions", &self.points.len())
            .field(
                "curves",
                &self.points.iter().map(|p| p.curves.len()).sum::<usize>(),
            )
            .field("residuals", &self.n_residuals)
            .finish_non_exhaustive()
    }
}

/// A definition checked against the ids of its models, before the tables of its conditions at
/// the start resolve its curves.
///
/// [`Problem::of_models`] opens a definition, prepares and simulates its conditions on the
/// batch and resolves the definition against their tables. A host which simulates elsewhere,
/// the workers of a page, opens it, simulates [`Opening::simulations`] itself and resolves it
/// with the tables it got ([`Opening::resolve`]): a problem without the batch, whose
/// evaluations are computed from the tables the host hands in, see [`crate::Asking`].
#[derive(Debug)]
pub struct Opening {
    parameters: Vec<Parameter>,
    conditions: Vec<Condition>,
    curves: Vec<Curve>,
    priors: Priors,
    jacobian: JacobianChoice,
    /// The varying targets of every condition: the parameters and then the targets of its
    /// derived values.
    varyings: Vec<Vec<String>>,
    /// The model of every condition, its index in the models of the fit.
    models: Vec<usize>,
    /// Why the problem has no jacobian of the engine, see [`refused_jacobian`].
    refused_jacobian: Option<String>,
    /// The loss of the residuals of its curves.
    loss: Option<ResidualLoss>,
    /// The inner problem of a hierarchical fit, see [`Opening::with_inner`].
    inner: Option<crate::Inner>,
}

/// Why a fit has no jacobian of the engine: a curve which interpolates over another column than
/// the time ([`crate::Interpolation::over`]) on a condition which outputs the steps of the
/// integrator. Its rows move along that column with the parameters, so the sensitivities of the
/// rows held are no derivative of its residuals (3 to 4 % off on the urine of the fixtures of
/// sbmlsim), and neither is a difference quotient of one step: such a jacobian is no
/// information of the data. The optimizer takes its own difference quotients of the residuals,
/// as sbmlsim's scipy does, and the jacobian of an analysis ([`Problem::jacobian`]) is refused.
fn refused_jacobian(curves: &[Curve], conditions: &[Condition]) -> Option<String> {
    let over = |reduction: &Reduction| {
        matches!(reduction, Reduction::Formula(formula)
            if formula.at.as_ref().is_some_and(|at| at.over.is_some()))
    };
    curves.iter().enumerate().find_map(|(at, curve)| {
        let read: Vec<usize> = match &curve.dimension {
            Some(dimension) => dimension.conditions.clone(),
            None => vec![curve.condition],
        };
        let reduced = curve.reduction.as_ref().is_some_and(over)
            || curve
                .dimension
                .as_ref()
                .is_some_and(|dimension| dimension.reductions.iter().any(over));
        let steps = read.iter().any(|&condition| {
            conditions.get(condition).is_some_and(|condition| {
                matches!(condition.request.output, Output::IntegratorSteps)
            })
        });
        (reduced && steps).then(|| {
            format!(
                "has the curve {at}, an interpolation over another column than the time on the \
                 steps of the integrator, whose rows move along that column with the \
                 parameters: its jacobian is neither the sensitivities nor a difference \
                 quotient of the engine, so the fit has no jacobian of the engine (its \
                 optimizer takes the difference quotients of the residuals)"
            )
        })
    })
}

impl Opening {
    /// Checks a definition against the ids of its models, in the order of the models of the
    /// problem.
    ///
    /// # Errors
    ///
    /// If the definition is empty, if a parameter cannot be fitted (its bounds, its scale or
    /// its start), if a prior or a derived value does not fit the parameters, or if a
    /// condition names a model the fit has not or outputs the steps of the integrator.
    pub fn new(definition: Definition, models: &[String]) -> Result<Opening, FitError> {
        let Definition {
            parameters,
            conditions,
            curves,
            jacobian,
            priors,
            prior_correlation,
            loss,
        } = definition;
        check_parameters(&parameters)?;
        if loss.is_some()
            && let Some(at) = curves.iter().position(|curve| curve.likelihood.is_some())
        {
            return Err(FitError::Request(format!(
                "has a loss function of least squares and the curve {at} of a likelihood, \
                 whose residuals have no loss"
            )));
        }
        let priors = check_priors(priors, prior_correlation, &parameters)?;
        if conditions.is_empty() {
            return Err(FitError::Empty("condition"));
        }
        if curves.is_empty() {
            return Err(FitError::Empty("curve"));
        }
        let varying: Vec<String> = parameters.iter().map(|p| p.id.clone()).collect();
        let mut varyings = Vec::with_capacity(conditions.len());
        for (at, condition) in conditions.iter().enumerate() {
            let mut targets = check_derived(at, condition, &varying)?;
            check_host(at, condition, &targets)?;
            targets.extend(condition.host.iter().cloned());
            varyings.push(targets);
            check_pinned(at, condition, parameters.len())?;
        }
        if jacobian.resolved() == JacobianChoice::Sensitivities
            && let Some(at) = conditions.iter().position(|c| !c.host.is_empty())
        {
            return Err(FitError::Condition {
                at,
                message: "has targets whose values the host derives from the parameters, \
                          whose derivative is the host's and no sensitivity of the engine: its \
                          jacobian is the finite differences, and a request of the \
                          sensitivities is refused"
                    .to_string(),
            });
        }
        for (at, curve) in curves.iter().enumerate() {
            let host =
                |reduction: &Option<Reduction>| matches!(reduction, Some(Reduction::Host(_)));
            let over = curve.dimension.as_ref().is_some_and(|dimension| {
                dimension
                    .reductions
                    .iter()
                    .any(|r| matches!(r, Reduction::Host(_)))
            });
            if curve.dimension.is_some() && (host(&curve.reduction) || over) {
                return Err(FitError::Curve {
                    at,
                    message: "is a curve of the host over the points of a dimension, whose \
                              values the host answers per condition and no interpolation \
                              reads"
                        .to_string(),
                });
            }
            if host(&curve.reduction) && jacobian.resolved() == JacobianChoice::Sensitivities {
                return Err(FitError::Curve {
                    at,
                    message: "is a curve of an observable of the host, whose derivative is the \
                              host's and no sensitivity of the engine: its jacobian is the \
                              finite differences, and a request of the sensitivities is \
                              refused"
                        .to_string(),
                });
            }
        }
        let refused_jacobian = refused_jacobian(&curves, &conditions);
        if let Some(message) = &refused_jacobian
            && jacobian.resolved() == JacobianChoice::Sensitivities
        {
            return Err(FitError::Request(message.clone()));
        }
        let ats = models_of(models, &conditions)?;
        for (at, condition) in conditions.iter().enumerate() {
            // the rows of a curve of a reduction are not resolved, so a condition whose
            // curves are all reductions may output the steps of the integrator
            let rowed = curves.iter().any(|curve| curve.reads(at) && curve.rowed());
            if rowed && matches!(condition.request.output, Output::IntegratorSteps) {
                return Err(FitError::Condition {
                    at,
                    message: "outputs the steps of the integrator, whose times depend on the \
                              parameters: a fit needs the times of its data or a uniform \
                              grid, unless every curve of it is a reduction"
                        .to_string(),
                });
            }
        }
        Ok(Opening {
            parameters,
            conditions,
            curves,
            priors,
            jacobian,
            varyings,
            models: ats,
            refused_jacobian,
            loss,
            inner: None,
        })
    }

    /// The same opening with the inner problem of a hierarchical fit, which the problem it
    /// resolves to profiles its residuals over, see [`Problem::with_inner`].
    ///
    /// # Errors
    ///
    /// An inner problem which does not check by itself ([`crate::Inner::check`]); one which
    /// does not fit the curves is refused where the problem is resolved.
    pub fn with_inner(mut self, inner: crate::Inner) -> Result<Opening, FitError> {
        inner.check()?;
        self.inner = Some(inner);
        Ok(self)
    }

    /// Checks the settings of an optimizer against the parameters of the fit before any of
    /// its simulations: what the optimizer would ignore and what it refuses of the bounds and
    /// the start, as the problem the opening resolves to checks them at its first tell, so a
    /// host refuses such settings before it simulates.
    ///
    /// # Errors
    ///
    /// The settings the optimizer refuses.
    pub fn check(&self, settings: &crate::Settings) -> Result<(), FitError> {
        let names: Vec<String> = self.parameters.iter().map(|p| p.id.clone()).collect();
        let search = |value: fn(&Parameter) -> f64| -> Vec<f64> {
            self.parameters
                .iter()
                .map(|p| p.scale.to_search(value(p)))
                .collect()
        };
        crate::optimize::check_space(
            settings,
            &names,
            &search(|p| p.start),
            &search(|p| p.lower),
            &search(|p| p.upper),
        )
    }

    /// Whether a condition of the definition has targets whose values the host derives
    /// ([`Condition::host`]).
    #[must_use]
    pub fn derives(&self) -> bool {
        self.conditions
            .iter()
            .any(|condition| !condition.host.is_empty())
    }

    /// The values of the parameters at the start, on the linear scale, through the scale of
    /// every parameter and back, as an optimizer which starts there sets them.
    fn start(&self) -> Vec<f64> {
        self.parameters
            .iter()
            .map(|p| p.scale.to_model(p.scale.to_search(p.start)))
            .collect()
    }

    /// The values the host derives for the targets of every condition at the values of the
    /// parameters `values`, empty for a condition without targets of the host.
    ///
    /// # Errors
    ///
    /// A condition which derives values of the host without a function of the host, a function
    /// which fails, or which fails on a condition at these values.
    #[cfg(feature = "native")]
    fn derived_at(
        &self,
        values: &[f64],
        derive: Option<&Derive>,
    ) -> Result<Vec<Vec<f64>>, FitError> {
        let mut points = Vec::new();
        for (at, (condition, varying)) in self.conditions.iter().zip(&self.varyings).enumerate() {
            if condition.host.is_empty() {
                continue;
            }
            let own = varying_values(&condition.derived, &condition.pinned, values);
            points.push(crate::derive::point(
                at,
                at,
                &condition.request,
                varying,
                &own,
                &condition.host,
            ));
        }
        let mut host: Vec<Vec<f64>> = self.conditions.iter().map(|_| Vec::new()).collect();
        if points.is_empty() {
            return Ok(host);
        }
        let derive = derive.ok_or_else(|| FitError::Request(NO_DERIVE.to_string()))?;
        let question = sbmlsim_abi::HostDerive { points };
        for (point, values) in question
            .points
            .iter()
            .zip(crate::derive::ask(derive, &question)?)
        {
            host[point.condition] = values.ok_or_else(|| FitError::Condition {
                at: point.condition,
                message: "cannot be simulated at the start of the fit: the host derived none \
                          of the values of its targets there"
                    .to_string(),
            })?;
        }
        Ok(host)
    }

    /// The simulations of the conditions at the start of the fit, one per condition in their
    /// order, whose tables [`Opening::resolve`] resolves the definition against.
    #[must_use]
    pub fn simulations(&self) -> Vec<Simulation> {
        let start = self.start();
        self.conditions
            .iter()
            .zip(&self.varyings)
            .zip(&self.models)
            .enumerate()
            .map(|(at, ((condition, varying), model))| Simulation {
                condition: at,
                model: *model,
                request: with_values(
                    &condition.request,
                    varying,
                    &varying_values(&condition.derived, &condition.pinned, &start),
                ),
            })
            .collect()
    }

    /// The problem of the definition, its curves resolved against the tables of
    /// [`Opening::simulations`], one per condition in their order, without the batch: its
    /// evaluations are computed from the tables a host hands in ([`crate::Asking`]), with the
    /// requested sensitivities or forward differences.
    ///
    /// # Errors
    ///
    /// If the tables are not one per condition, if the definition asks for central differences, or if a curve does not fit
    /// the table of its condition (its column, its times or its noise).
    pub fn resolve(self, tables: &[SimulationResult]) -> Result<Problem, FitError> {
        let tables: Vec<Option<SimulationResult>> = tables.iter().cloned().map(Some).collect();
        self.resolve_at(&tables)
    }

    /// The problem of the definition as [`Opening::resolve`], where the integration of a
    /// condition may have failed at the start of the fit (`None`): its curves are resolved
    /// against the table of every evaluation ([`Deferred`]), whose failed integration is a
    /// point the fit may not take, as at any other point of the search.
    ///
    /// # Errors
    ///
    /// As [`Opening::resolve`].
    pub fn resolve_at(self, tables: &[Option<SimulationResult>]) -> Result<Problem, FitError> {
        if tables.len() != self.conditions.len() {
            return Err(FitError::Request(format!(
                "has {} conditions and {} tables at the start",
                self.conditions.len(),
                tables.len()
            )));
        }
        let jacobian = self.jacobian.resolved();
        if jacobian == JacobianChoice::CentralDifferences {
            return Err(FitError::Request(
                "a host fit supports forward differences or sensitivities instead of central differences".to_string(),
            ));
        }
        self.assemble(tables, jacobian, None)
    }

    /// The problem of the definition, its curves resolved against the tables of its
    /// conditions at the start, on the batch of `batch` or, without it, on the tables of a
    /// host.
    ///
    /// A condition whose integration failed at the start (`None`) has no table to resolve its
    /// curves against: they are checked by what they carry themselves, stand in for the layout
    /// of the residuals and are resolved again against the table of every evaluation, see
    /// [`Deferred`]. The columns and the rows of a table do not depend on the values of the
    /// parameters (the output of a condition is its times, or its whole steps, which a curve
    /// reduces), so its curves read the table of an evaluation as they read the one at the
    /// start of a condition which integrates there.
    fn assemble(
        self,
        tables: &[Option<SimulationResult>],
        jacobian: JacobianChoice,
        batch: Option<Batch>,
    ) -> Result<Problem, FitError> {
        let Opening {
            parameters,
            conditions,
            curves,
            priors,
            varyings,
            models: ats,
            refused_jacobian,
            loss,
            inner,
            ..
        } = self;
        #[cfg(not(feature = "native"))]
        let None = batch;
        #[cfg(feature = "native")]
        let (workers, mut prepared, mut sensitive) = match batch {
            Some(Batch {
                workers,
                prepared,
                sensitive,
            }) => (
                Some(workers),
                prepared.into_iter().map(Some).collect::<Vec<_>>(),
                sensitive,
            ),
            None => (
                None,
                conditions.iter().map(|_| None).collect(),
                conditions.iter().map(|_| None).collect(),
            ),
        };
        let mut points: Vec<Point> = Vec::with_capacity(conditions.len());
        for (at, ((table, condition), varying)) in tables
            .iter()
            .zip(conditions.iter())
            .zip(varyings)
            .enumerate()
        {
            points.push(Point {
                request: condition.request.clone(),
                linear_targets: if jacobian == JacobianChoice::Sensitivities {
                    linear_targets(&varying, &parameters, &condition.derived)
                } else {
                    Vec::new()
                },
                sensitivity_layout: table
                    .as_ref()
                    .filter(|_| jacobian == JacobianChoice::Sensitivities)
                    .map(|table| (table.n_rows, table.columns.clone())),
                varying,
                #[cfg(feature = "native")]
                prepared: prepared[at].take(),
                model: ats[at],
                #[cfg(feature = "native")]
                sensitive: sensitive[at].take(),
                columns: table.as_ref().map_or(0, |table| table.columns.len()),
                curves: Vec::new(),
                n_residuals: 0,
                derived: condition.derived.clone(),
                pinned: condition.pinned.clone(),
                nodes: Vec::new(),
                node_starts: Vec::new(),
                host: None,
                derive: condition.host.clone(),
                deferred: table.is_none().then(Deferred::default),
            });
        }
        let mut n_residuals = 0;
        let mut interpolated = Vec::new();
        let mut curve_rows = Vec::with_capacity(curves.len());
        for (at, curve) in curves.iter().enumerate() {
            let fault = |message: String| FitError::Curve { at, message };
            if curve.condition >= points.len() {
                return Err(fault(format!(
                    "reads the condition {}, which the fit has not",
                    curve.condition
                )));
            }
            if let Some(dimension) = &curve.dimension {
                let mut over = resolve_dimension(at, curve, dimension, tables, n_residuals)?;
                for (index, (node, condition)) in
                    over.nodes.iter_mut().zip(&dimension.conditions).enumerate()
                {
                    // what the curve reads in the condition of the point, which is what a
                    // curve of that condition alone would read, with the reduction of the
                    // point where the points have their own
                    let own = match dimension.reductions.get(index) {
                        None => Cow::Borrowed(curve),
                        Some(reduction) => {
                            let mut own = curve.clone();
                            own.reduction = Some(reduction.clone());
                            Cow::Owned(own)
                        }
                    };
                    let resolved = resolve(at, &own, tables[*condition].as_ref(), 0)?;
                    let point = &mut points[*condition];
                    if let Some(deferred) = &mut point.deferred {
                        deferred.nodes.push((at, own.into_owned()));
                    }
                    *node = (*condition, point.nodes.len());
                    point
                        .node_starts
                        .push(point.nodes.iter().map(|node| node.values.len()).sum());
                    point.nodes.push(resolved);
                }
                n_residuals += over.n_rows();
                interpolated.push(over);
                curve_rows.push(None);
                continue;
            }
            curve_rows.push(Some((curve.condition, n_residuals)));
            let resolved = resolve(at, curve, tables[curve.condition].as_ref(), n_residuals)?;
            let point = &mut points[curve.condition];
            if let Some(deferred) = &mut point.deferred {
                deferred.curves.push((at, curve.clone(), n_residuals));
            }
            n_residuals += resolved.n_rows();
            point.n_residuals += resolved.n_rows();
            point.curves.push(resolved);
        }
        for point in &mut points {
            point.host = point_host(&point.curves);
        }
        // the rows of the priors come after every row of a curve, so that the residuals of a
        // fit of the same data are the ones of its least squares and then the ones of its
        // priors, whatever the priors are
        n_residuals += priors.n_rows();
        let problem = Problem {
            #[cfg(feature = "native")]
            noise: None,
            slots: (0..parameters.len())
                .map(|at| Slot::Free {
                    at,
                    scale: parameters[at].scale,
                })
                .collect(),
            free: parameters,
            points: Arc::new(points),
            interpolated: Arc::new(interpolated),
            priors: Arc::new(priors),
            n_residuals,
            jacobian,
            simulations: Arc::new(AtomicU64::new(0)),
            fallbacks: Arc::new(AtomicU64::new(0)),
            host: None,
            derive: None,
            refused_jacobian,
            loss,
            inner: None,
            curve_rows: Arc::new(curve_rows),
            remembered: Mutex::default(),
            #[cfg(feature = "native")]
            workers,
        };
        match inner {
            Some(inner) => problem.with_inner(inner),
            None => Ok(problem),
        }
    }
}

/// The batch of a problem: its pool and every condition prepared on it, with and without its
/// sensitivities.
#[cfg(feature = "native")]
struct Batch {
    workers: Arc<Workers>,
    prepared: Vec<PreparedSimulation>,
    sensitive: Vec<Option<PreparedSimulation>>,
}

/// No batch: a build without the feature `native` resolves a problem on the tables of a host
/// alone.
#[cfg(not(feature = "native"))]
enum Batch {}

/// A simulation a host runs for a fit whose tables it hands in: the request of a condition at
/// the values of the parameters of a point.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Simulation {
    /// The condition, its index in the definition.
    pub condition: usize,
    /// The model it simulates, its index in the models of the fit.
    pub model: usize,
    /// The request of the condition with the values of its varying targets as
    /// pre-initialization values, see [`with_values`].
    pub request: SimulationRequest,
}

/// The request a prepared request of its varying targets executes at their values, as a
/// request of its own: the request of `simulation/1` a host which has no prepared requests
/// simulates instead.
///
/// The engine prepares a request ([`sbmlsim_core_engine::Engine::prepare`]) by joining the
/// pre-initialization of its steady state to its own and by setting every varying target in
/// that list, where the list holds it, or appending it: this is the same list, so the request
/// initializes the model as the prepared one does, value by value and in the same order. A
/// varying target is found by its id.
#[must_use]
pub fn with_values(
    request: &SimulationRequest,
    varying: &[String],
    values: &[f64],
) -> SimulationRequest {
    let mut request = request.clone();
    if let Some(steady) = request.steady_state.as_mut() {
        request.preinit.append(&mut steady.preinit);
    }
    for (target, value) in varying.iter().zip(values) {
        match request.preinit.iter_mut().find(|(id, _)| id == target) {
            Some(entry) => entry.1 = *value,
            None => request.preinit.push((target.clone(), *value)),
        }
    }
    request
}

impl Problem {
    /// Resolves a definition against a model and the pool of its batch.
    ///
    /// Every condition is prepared with the parameters of the fit as its varying targets and
    /// simulated once at the start, which gives the columns and the output times its curves
    /// are resolved against; a condition whose integration fails there has its curves resolved
    /// against the table of every evaluation instead ([`Opening::resolve_at`]).
    ///
    /// # Errors
    ///
    /// If the definition is empty, if a parameter cannot be fitted (its bounds, its scale or
    /// its start), if a condition cannot be prepared or the engine refuses its simulation at
    /// the start, or if a curve does not fit the table of its condition (its column, its times
    /// or its noise).
    #[cfg(feature = "native")]
    pub fn new(
        definition: Definition,
        model: Arc<LoadedModel>,
        threads: usize,
    ) -> Result<Problem, FitError> {
        Problem::of_models(
            definition,
            vec![(DEFAULT_MODEL.to_string(), model)],
            threads,
        )
    }

    /// Resolves a definition against several models, each with the id its conditions name it
    /// by, and the pool of its batch.
    ///
    /// This is [`Problem::new`] of a fit of more than one model, e.g. of data which is the
    /// data of two builds of a model: the condition of every simulation names the model it
    /// simulates, a condition of a fit of one model needs no name, and a thread of the pool
    /// holds an instance of every model its points met.
    ///
    /// # Errors
    ///
    /// As [`Problem::new`], and if the models are empty, if two of them share an id, or if a
    /// condition names a model the fit has not or names none although the fit has several.
    #[cfg(feature = "native")]
    pub fn of_models(
        definition: Definition,
        models: Vec<(String, Arc<LoadedModel>)>,
        threads: usize,
    ) -> Result<Problem, FitError> {
        Problem::of_models_derived(definition, models, threads, None)
    }

    /// Resolves a definition against several models as [`Problem::of_models`], with the
    /// function of the host which derives the values of the targets of the host of its
    /// conditions ([`Condition::host`]), see [`Problem::with_derive`]: the tables at the start
    /// are simulated with the values the host derives there.
    ///
    /// # Errors
    ///
    /// As [`Problem::of_models`], and for a definition whose conditions derive values of the
    /// host and no function of the host, or a function which fails at the start.
    #[cfg(feature = "native")]
    pub fn of_models_derived(
        definition: Definition,
        models: Vec<(String, Arc<LoadedModel>)>,
        threads: usize,
        derive: Option<Arc<Derive>>,
    ) -> Result<Problem, FitError> {
        let ids: Vec<String> = models.iter().map(|(id, _)| id.clone()).collect();
        let workers = Workers::of_models(
            models.into_iter().map(|(_, model)| model).collect(),
            threads,
        )?;
        Problem::of_workers_derived(definition, &ids, Arc::new(workers), derive)
    }

    /// Resolves a definition against the models of a pool of the batch which other problems
    /// share, each model with the id its conditions name it by, in the order of the models of
    /// the pool: the problems of the candidates of a model selection, which differ in the
    /// parameters they estimate, fit side by side on the one pool and its instances.
    ///
    /// # Errors
    ///
    /// As [`Problem::of_models`], and ids which are not one per model of the pool.
    #[cfg(feature = "native")]
    pub fn of_workers(
        definition: Definition,
        ids: &[String],
        workers: Arc<Workers>,
    ) -> Result<Problem, FitError> {
        Problem::of_workers_derived(definition, ids, workers, None)
    }

    #[cfg(feature = "native")]
    fn of_workers_derived(
        definition: Definition,
        ids: &[String],
        workers: Arc<Workers>,
        derive: Option<Arc<Derive>>,
    ) -> Result<Problem, FitError> {
        if ids.len() != workers.models().len() {
            return Err(FitError::Request(format!(
                "names {} models of a pool of {}",
                ids.len(),
                workers.models().len()
            )));
        }
        let opening = Opening::new(definition, ids)?;
        // Reuse one validator per model for ordinary and sensitivity requests.
        let mut validators: Vec<Option<NativeInstance>> =
            workers.models().iter().map(|_| None).collect();
        let mut prepared = Vec::with_capacity(opening.conditions.len());
        for (at, ((condition, varying), model)) in opening
            .conditions
            .iter()
            .zip(opening.varyings.iter())
            .zip(opening.models.iter())
            .enumerate()
        {
            let validator = match &mut validators[*model] {
                Some(instance) => instance,
                slot => slot.insert(workers.models()[*model].instantiate_native().map_err(
                    |err| FitError::Condition {
                        at,
                        message: format!("cannot be prepared: {err}"),
                    },
                )?),
            };
            prepared.push(
                validator
                    .prepare(&condition.request, varying)
                    .map_err(|err| FitError::Condition {
                        at,
                        message: format!("cannot be prepared: {err}"),
                    })?,
            );
        }
        // the sensitivities of a condition are the ones of all of its varying targets, the
        // targets of its derived values among them, whose columns the chain rule over their
        // terms maps onto the parameters, see `Point::links`
        let (sensitive, jacobian) = if opening.jacobian.resolved() == JacobianChoice::Sensitivities
        {
            let prepared = sensitive_conditions(
                &mut validators,
                &opening.conditions,
                &opening.models,
                &opening.varyings,
                &opening.parameters,
            )?;
            (prepared, JacobianChoice::Sensitivities)
        } else {
            (
                opening.conditions.iter().map(|_| None).collect(),
                opening.jacobian.resolved(),
            )
        };
        drop(validators);
        // the table of every condition at the start, which the curves are resolved against,
        // with the values the host derives there
        let start = opening.start();
        let host = opening.derived_at(&start, derive.as_deref())?;
        let tables = simulate(
            &workers,
            &prepared,
            &opening.conditions,
            &opening.models,
            &start,
            &host,
        )?;
        let problem = opening.assemble(
            &tables,
            jacobian,
            Some(Batch {
                workers,
                prepared,
                sensitive,
            }),
        )?;
        Ok(match derive {
            Some(derive) => problem.with_derive(derive),
            None => problem,
        })
    }

    /// The same fit with parameters held at a value, which is the problem of a profile.
    ///
    /// The indices are the ones of [`Problem::parameters`] of this problem, and the problem
    /// it gives has the parameters around them: an optimizer searches those and the model
    /// sees the values the others are held at. The conditions, the curves and the pool of the
    /// batch are shared, so a profile of hundreds of points prepares and instantiates
    /// nothing again.
    ///
    /// # Errors
    ///
    /// If an index is none of the parameters of the fit, if the fit would have no parameter
    /// left, or if a value is outside the bounds of its parameter.
    pub fn fixing(&self, fixed: &[(usize, f64)]) -> Result<Problem, FitError> {
        let mut held: Vec<Option<f64>> = vec![None; self.free.len()];
        for (at, value) in fixed {
            let parameter = self.free.get(*at).ok_or_else(|| FitError::Parameter {
                id: format!("{at}"),
                message: format!("is none of the {} parameters of the fit", self.free.len()),
            })?;
            if !value.is_finite() || *value < parameter.lower || *value > parameter.upper {
                return Err(FitError::Parameter {
                    id: parameter.id.clone(),
                    message: format!(
                        "is held at {value}, outside its bounds [{}, {}]",
                        parameter.lower, parameter.upper
                    ),
                });
            }
            held[*at] = Some(*value);
        }
        let free: Vec<Parameter> = self
            .free
            .iter()
            .zip(held.iter())
            .filter(|(_, held)| held.is_none())
            .map(|(parameter, _)| parameter.clone())
            .collect();
        if free.is_empty() {
            return Err(FitError::Empty("parameter which is not held at a value"));
        }
        // the index of every parameter which is still searched, in the order of the fit
        let mut at_of: Vec<usize> = Vec::with_capacity(self.free.len());
        let mut next = 0;
        for value in &held {
            at_of.push(next);
            if value.is_none() {
                next += 1;
            }
        }
        let slots = self
            .slots
            .iter()
            .map(|slot| match slot {
                Slot::Fixed(value) => Slot::Fixed(*value),
                Slot::Free { at, scale } => match held[*at] {
                    Some(value) => Slot::Fixed(value),
                    None => Slot::Free {
                        at: at_of[*at],
                        scale: *scale,
                    },
                },
            })
            .collect();
        Ok(Problem {
            #[cfg(feature = "native")]
            noise: self.noise.clone(),
            free,
            slots,
            points: self.points.clone(),
            interpolated: self.interpolated.clone(),
            priors: self.priors.clone(),
            n_residuals: self.n_residuals,
            jacobian: self.jacobian,
            simulations: self.simulations.clone(),
            fallbacks: self.fallbacks.clone(),
            host: self.host.clone(),
            derive: self.derive.clone(),
            refused_jacobian: self.refused_jacobian.clone(),
            loss: self.loss,
            inner: self.inner.clone(),
            curve_rows: self.curve_rows.clone(),
            remembered: Mutex::default(),
            #[cfg(feature = "native")]
            workers: self.workers.clone(),
        })
    }

    /// The same problem with the function which answers the questions of the host of its
    /// curves of the host ([`Reduction::Host`]) at every native evaluation: one question per
    /// evaluation (one for every evaluation of the finite differences of a jacobian), in the
    /// shapes of the round of the observables of a scan. A problem whose tables a host hands in
    /// asks its host in a round of the fit instead ([`crate::Ask::Observe`]).
    #[must_use]
    pub fn with_host(mut self, observe: Arc<Observe>) -> Problem {
        self.host = Some(observe);
        self
    }

    /// Whether the fit has a curve of the host, whose evaluations ask the host.
    #[must_use]
    pub fn observes(&self) -> bool {
        self.points.iter().any(|point| point.host.is_some())
    }

    /// The same problem with the function which derives the values of the targets of the host
    /// of its conditions ([`Condition::host`]) at every native evaluation: one question per
    /// batch of evaluations (one for all the evaluations of the finite differences of a
    /// jacobian), whose answers are set on their targets before the initialization of every
    /// simulation. A point whose function failed fails its simulation, as a failed integration
    /// does.
    #[must_use]
    pub fn with_derive(mut self, derive: Arc<Derive>) -> Problem {
        self.derive = Some(derive);
        self
    }

    /// Whether the fit has a condition whose targets the host derives, whose evaluations ask
    /// the host for them.
    #[must_use]
    pub fn derives(&self) -> bool {
        self.points.iter().any(|point| !point.derive.is_empty())
    }

    /// The same problem with the inner problem of a hierarchical fit: offsets, scaling factors
    /// and standard deviations of the noise of measurements which are no parameters of the
    /// search, solved in closed form at every evaluation, see [`crate::Inner`]. The residuals
    /// of the inner measurements are then the two rows of their normal likelihood at the
    /// optimum of the inner parameters, and their jacobian the total derivative of those rows,
    /// on every path of the problem: the batch, the sensitivities, the finite differences and
    /// the evaluations a host tells.
    ///
    /// # Errors
    ///
    /// An inner problem which does not check ([`crate::Inner::check`]), a row of a curve the
    /// fit has not, of a curve over a dimension or of a curve which is no least squares of its
    /// column itself (no likelihood, reduction or baseline, a weight of one, values of zero
    /// and a noise of one), and a problem with a loss of its residuals.
    pub fn with_inner(mut self, inner: crate::Inner) -> Result<Problem, FitError> {
        if self.loss.is_some() {
            return Err(FitError::Inner(
                "is profiled over a fit with a loss of its residuals, whose rows are those of \
                 a likelihood"
                    .to_string(),
            ));
        }
        let profiled = inner.resolve(|(curve, point)| {
            let fault = |message: &str| {
                FitError::Inner(format!(
                    "reads the point {point} of the curve {curve}, {message}"
                ))
            };
            let (condition, offset) = self
                .curve_rows
                .get(curve)
                .ok_or_else(|| fault("which the fit has not"))?
                .ok_or_else(|| fault("a curve over a dimension"))?;
            let resolved = self.points[condition]
                .curves
                .iter()
                .find(|resolved| resolved.offset == offset)
                .ok_or_else(|| fault("which the fit has not"))?;
            let plain = resolved.likelihood.is_none()
                && resolved.reduction.is_none()
                && !resolved.baseline
                && resolved.weight == 1.0
                && resolved.values.iter().all(|value| *value == 0.0)
                && resolved.noise.iter().all(|noise| *noise == 1.0);
            if !plain {
                return Err(fault(
                    "which is no least squares of its column itself (no likelihood, reduction \
                     or baseline, a weight of one, values of zero and a noise of one)",
                ));
            }
            if point >= resolved.values.len() {
                return Err(fault("which the curve has not"));
            }
            Ok((offset + point, condition))
        })?;
        self.inner = Some(Arc::new(profiled));
        Ok(self)
    }

    /// Whether the residuals of the problem are profiled over the inner problem of a
    /// hierarchical fit, whose trust region takes a BFGS model by default, see
    /// [`crate::Settings::hessian`].
    #[must_use]
    pub fn profiled(&self) -> bool {
        self.inner.is_some()
    }

    /// The ids of the inner parameters of a hierarchical fit, in the order of
    /// [`crate::Inner::parameters`]; empty for a fit of every parameter.
    #[must_use]
    pub fn inner_ids(&self) -> Vec<String> {
        self.inner
            .as_ref()
            .map_or_else(Vec::new, |inner| inner.ids())
    }

    /// The inner parameters of a hierarchical fit at their optimum at a point whose
    /// simulations a host ran: the values of the varying targets of the point
    /// ([`Problem::values`]) and the table of the simulation of every condition there
    /// ([`Problem::simulation`], `None` for a failed integration), what the residuals of that
    /// point were profiled over. `None` for a fit without an inner problem, where a condition
    /// of an inner measurement failed and for a table which is not the one of its condition.
    #[must_use]
    pub fn inner_values(
        &self,
        values: &[f64],
        tables: &[Option<SimulationResult>],
    ) -> Option<Vec<f64>> {
        if tables.len() != self.points.len() {
            return None;
        }
        let mut outputs: Vec<Option<Vec<f64>>> = Vec::with_capacity(tables.len());
        for (condition, table) in tables.iter().enumerate() {
            outputs.push(match table {
                None => None,
                Some(table) => Some(self.output_of(condition, table).ok()?),
            });
        }
        self.inner_of_outputs(values, &outputs)
    }

    /// [`Problem::inner_values`] of the outputs of the conditions ([`Problem::output_of`]).
    fn inner_of_outputs(&self, values: &[f64], outputs: &[Option<Vec<f64>>]) -> Option<Vec<f64>> {
        let inner = self.inner.as_ref()?;
        if inner.failed(outputs) {
            return None;
        }
        Some(inner.values(&self.residuals_of(values, outputs)))
    }

    /// The inner parameters of a hierarchical fit at their optimum at a point of the search
    /// space, out of one batch of its conditions, see [`Problem::inner_values`].
    ///
    /// # Errors
    ///
    /// As [`Problem::residuals`], a fit without an inner problem and a point where a
    /// condition of an inner measurement fails to integrate.
    #[cfg(feature = "native")]
    pub fn inner_at(&self, x: &[f64]) -> Result<Vec<f64>, FitError> {
        if self.inner.is_none() {
            return Err(FitError::Inner(
                "is none: the fit has no inner problem".to_string(),
            ));
        }
        let values = self.values(x);
        let shots: Vec<Shot<'_>> = self
            .points
            .iter()
            .enumerate()
            .map(|(condition, point)| Shot {
                point,
                condition,
                values: &values,
            })
            .collect();
        let outputs = self.run(&shots)?;
        self.inner_of_outputs(&values, &outputs)
            .ok_or_else(no_inner_optimum)
    }

    /// The inner parameters of a hierarchical fit at their optimum at a point of the search
    /// space which the problem evaluated, as it profiled the residuals there: `None` for a
    /// point it does not remember (it remembers the evaluation of the lowest cost and the
    /// latest ones), and an error for one where a condition of an inner measurement failed.
    ///
    /// A fit ends at a point it evaluated, so its inner parameters are the ones of the
    /// evaluation its cost is of, without another simulation of the point.
    #[must_use]
    pub fn inner_remembered(&self, x: &[f64]) -> Option<Result<Vec<f64>, FitError>> {
        self.inner.as_ref()?;
        let remembered = self
            .remembered
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .at(&self.values(x))?;
        Some(remembered.ok_or_else(no_inner_optimum))
    }

    /// The inner parameters of a hierarchical fit at their optimum at a point of the search
    /// space: the ones of its evaluation ([`Problem::inner_remembered`]), else out of one more
    /// batch of its conditions ([`Problem::inner_at`]).
    ///
    /// # Errors
    ///
    /// As [`Problem::inner_at`].
    #[cfg(feature = "native")]
    pub fn inner_optimum(&self, x: &[f64]) -> Result<Vec<f64>, FitError> {
        match self.inner_remembered(x) {
            Some(remembered) => remembered,
            None => self.inner_at(x),
        }
    }

    /// The parameters of the fit, in the order of the vector of an optimizer.
    #[must_use]
    pub fn parameters(&self) -> &[Parameter] {
        &self.free
    }

    /// The number of residuals of one evaluation: the rows of the curves of the fit and
    /// then the rows of its priors.
    #[must_use]
    pub fn n_residuals(&self) -> usize {
        self.n_residuals
    }

    /// Which rows of the residuals are the ones of the data: every row of a curve but the row
    /// of the scale of the noise of a measurement of a likelihood, and no row of a prior.
    /// `None` for a problem whose rows are all of the data, a weighted least squares without
    /// priors.
    ///
    /// Half the sum of their squares is the misfit of a point, which the cost tolerance of
    /// the trust region is relative to ([`crate::Settings::cost_tolerance`]). The other rows
    /// carry the constants of the cost: the offset of every row of a scale
    /// ([`LIKELIHOOD_OFFSET`]) and of a prior, and the normalisation of the densities, whose
    /// logarithm of a standard deviation moves with the units of the data. None of them says
    /// how far a point is from the optimum, and a tolerance relative to them is as loose as
    /// they are large (a cost of 7147 for a negative log-likelihood of -53 on
    /// `Fujita_SciSignal2010`, whose 144 measurements carry 7200).
    #[must_use]
    pub fn data_rows(&self) -> Option<Vec<bool>> {
        let at = self.priors_at();
        let curves = self
            .points
            .iter()
            .flat_map(|point| &point.curves)
            .filter(|curve| curve.likelihood.is_some())
            .map(|curve| (curve.offset, curve.values.len()));
        let interpolated = self
            .interpolated
            .iter()
            .filter(|curve| curve.likelihood.is_some())
            .map(|curve| (curve.offset, curve.values.len()));
        let mut rows = vec![true; self.n_residuals];
        rows[at..].fill(false);
        for (offset, n) in curves.chain(interpolated) {
            // the rows of the data of the measurements, then the rows of their scales
            rows[offset + n..offset + 2 * n].fill(false);
        }
        // the rows of the scales of the measurements of an inner problem, which it writes
        // into rows of curves of least squares
        if let Some(inner) = &self.inner {
            for row in inner.scale_rows() {
                rows[row] = false;
            }
        }
        rows.contains(&false).then_some(rows)
    }

    /// The threads of the batch of an evaluation, one for a problem whose tables a host hands
    /// in.
    #[cfg(feature = "native")]
    #[must_use]
    pub fn threads(&self) -> usize {
        self.workers.as_ref().map_or(1, |workers| workers.threads())
    }

    /// The pool of the batch, or the refusal of a problem whose tables a host hands in.
    #[cfg(feature = "native")]
    fn workers(&self) -> Result<&Workers, FitError> {
        self.workers.as_deref().ok_or_else(|| {
            FitError::Request(
                "was resolved on the tables of a host, which simulates its evaluations: it has                  no batch of its own"
                    .to_string(),
            )
        })
    }

    /// The start of the fit, in the space an optimizer searches.
    #[must_use]
    pub fn start(&self) -> Vec<f64> {
        self.free
            .iter()
            .map(|p| p.scale.to_search(p.start))
            .collect()
    }

    /// The points of the search space of starts of a fit, the values of the parameters on the
    /// linear scale (the starts of a request `fit/1`); the start of the parameters when there is
    /// none.
    ///
    /// # Errors
    ///
    /// A start which is not one value per parameter, or a value outside the bounds of its
    /// parameter.
    pub fn start_points(&self, starts: &[Vec<f64>]) -> Result<Vec<Vec<f64>>, FitError> {
        if starts.is_empty() {
            return Ok(vec![self.start()]);
        }
        let parameters = &self.free;
        let mut points = Vec::with_capacity(starts.len());
        for (at, start) in starts.iter().enumerate() {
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
            points.push(point);
        }
        Ok(points)
    }

    /// The bounds of the parameters, in the space an optimizer searches.
    #[must_use]
    pub fn bounds(&self) -> (Vec<f64>, Vec<f64>) {
        (
            self.free
                .iter()
                .map(|p| p.scale.to_search(p.lower))
                .collect(),
            self.free
                .iter()
                .map(|p| p.scale.to_search(p.upper))
                .collect(),
        )
    }

    /// The values of the parameters an optimizer searches at a point of the search space,
    /// on the linear scale: the ones of [`Problem::parameters`], in their order.
    #[must_use]
    pub fn parameter_values(&self, x: &[f64]) -> Vec<f64> {
        self.free
            .iter()
            .zip(x.iter())
            .map(|(parameter, value)| parameter.value_at(*value))
            .collect()
    }

    /// The values of the varying targets of the conditions at a point of the search space:
    /// the parameters of the fit on their scale and the ones a profile holds at a value.
    #[must_use]
    pub fn values(&self, x: &[f64]) -> Vec<f64> {
        self.slots
            .iter()
            .map(|slot| match slot {
                Slot::Free { at, .. } => self.free[*at].value_at(x[*at]),
                Slot::Fixed(value) => *value,
            })
            .collect()
    }

    /// The residuals of a point of the search space: the rows of the curves of the fit, in
    /// their order, and then the rows of its priors.
    ///
    /// The conditions are one batch of the engine: every point simulates on the instance of
    /// its thread and reduces its table to the residuals of its curves there, so the tables
    /// never leave the thread which made them. The residuals of a condition whose integration
    /// failed are [`FAILED_RESIDUAL`]. The rows of the priors need no simulation and are
    /// computed from the values of the parameters themselves, see [`Priors::write`].
    ///
    /// # Errors
    ///
    /// If the engine refuses a request or fails in itself, or if a point of the batch failed
    /// outside the engine; a failed integration is no error.
    #[cfg(feature = "native")]
    pub fn residuals(&self, x: &[f64]) -> Result<Vec<f64>, FitError> {
        Ok(self
            .residuals_many(std::slice::from_ref(&x.to_vec()))?
            .remove(0))
    }

    /// The residuals of points of the search space, in their order, as **one** batch: the
    /// conditions of every point next to each other on the threads of the engine and one
    /// question of the host for all of them, which is how a generation of an evolution and
    /// the columns of a difference quotient are evaluated. The residuals of a point are the
    /// ones of [`Problem::residuals`] whatever the other points and the threads are.
    ///
    /// # Errors
    ///
    /// As [`Problem::residuals`].
    #[cfg(feature = "native")]
    pub fn residuals_many(&self, points: &[Vec<f64>]) -> Result<Vec<Vec<f64>>, FitError> {
        Ok(self
            .residuals_failed(points)?
            .into_iter()
            .map(|(residuals, _)| residuals)
            .collect())
    }

    /// The residuals of points of the search space as [`Problem::residuals_many`], each with
    /// whether the integration of a condition of the point failed, whose rows are then
    /// [`FAILED_RESIDUAL`]: a host which tells a failed evaluation from its data reads the flag,
    /// never the value of a row.
    ///
    /// # Errors
    ///
    /// As [`Problem::residuals`].
    #[cfg(feature = "native")]
    pub fn residuals_failed(&self, points: &[Vec<f64>]) -> Result<Vec<(Vec<f64>, bool)>, FitError> {
        let values: Vec<Vec<f64>> = points.iter().map(|x| self.values(x)).collect();
        let outputs = self.simulate_points(&values)?;
        let conditions = self.points.len();
        let evaluations: Vec<Evaluation<'_>> = values
            .iter()
            .enumerate()
            .map(|(e, values)| {
                (
                    values.as_slice(),
                    &outputs[e * conditions..(e + 1) * conditions],
                )
            })
            .collect();
        let failed: Vec<bool> = evaluations
            .iter()
            .map(|(_, outputs)| outputs.iter().any(Option::is_none))
            .collect();
        Ok(self
            .evaluated(&evaluations)?
            .into_iter()
            .zip(failed)
            .collect())
    }

    /// Attach the document's static noise plan. Only the builder of the compiled
    /// model can certify that its noise constants have no other effect. Host-derived
    /// targets and stochastic, pinned or indirect inputs keep the ordinary path.
    #[cfg(feature = "native")]
    #[must_use]
    pub fn with_static_noise(mut self, plan: Option<StaticNoise>) -> Self {
        self.noise = plan
            .filter(|plan| {
                let noise = |i| plan.parameters.contains(&i);
                !plan.parameters.is_empty()
                    && plan.parameters.iter().all(|i| *i < self.slots.len())
                    && plan.columns.len() == self.points.len()
                    && self.points.iter().zip(&plan.columns).all(|(p, columns)| {
                        p.derive.is_empty()
                            && p.request.seed.is_none()
                            && columns.iter().all(|(i, _)| *i < p.request.selections.len())
                            && !p.pinned.iter().any(|pin| noise(pin.parameter))
                            && !p.derived.iter().any(|d| {
                                d.terms.iter().any(|t| noise(t.parameter))
                                    || d.form
                                        .as_ref()
                                        .is_some_and(|f| f.parameters().iter().any(|&i| noise(i)))
                            })
                    })
            })
            .map(Arc::new);
        self
    }

    /// A finite-difference batch contains several vectors at exactly the same
    /// physical inputs. Resolve those columns on the worker holding the table.
    /// No timecourse survives its integration and no state carries between calls.
    #[cfg(feature = "native")]
    fn simulate_points(&self, values: &[Vec<f64>]) -> Result<Vec<Option<Vec<f64>>>, FitError> {
        let n = self.points.len();
        let shots = |i: usize| {
            self.points
                .iter()
                .enumerate()
                .map(move |(condition, point)| Shot {
                    point,
                    condition,
                    values: &values[i],
                })
        };
        // Keep arbitrary large batches (e.g. evolutionary populations) linear.
        if let Some(plan) = &self.noise
            && (2..=self.slots.len() * 2 + 1).contains(&values.len())
        {
            let inputs: Vec<_> = (0..self.slots.len())
                .filter(|i| !plan.parameters.contains(i))
                .collect();
            let mut groups: Vec<Vec<usize>> = Vec::new();
            for (i, row) in values.iter().enumerate() {
                if let Some(group) = groups.iter_mut().find(|g| {
                    inputs
                        .iter()
                        .all(|&j| row[j].to_bits() == values[g[0]][j].to_bits())
                }) {
                    group.push(i);
                } else {
                    groups.push(vec![i]);
                }
            }
            if groups.len() < values.len() {
                let jobs: Vec<_> = groups.iter().flat_map(|g| shots(g[0])).collect();
                let outputs = self.run_reduced(&jobs, |job, point, mut table| {
                    let mut results = Vec::new();
                    for (at, &i) in groups[job / n].iter().enumerate() {
                        if at != 0 {
                            for (column, scale) in &plan.columns[job % n] {
                                let sigma = scale(&values[i]);
                                for row in table.values.chunks_exact_mut(table.columns.len()) {
                                    row[*column] = sigma;
                                }
                            }
                        }
                        results.push(point.residuals(&table)?);
                    }
                    Ok(results)
                })?;
                let mut ordered = vec![None; n * values.len()];
                for (j, result) in outputs.into_iter().enumerate() {
                    if let Some(rows) = result {
                        for (&i, row) in groups[j / n].iter().zip(rows) {
                            ordered[i * n + j % n] = Some(row);
                        }
                    }
                }
                return Ok(ordered);
            }
        }
        self.run(&(0..values.len()).flat_map(shots).collect::<Vec<_>>())
    }

    /// The residuals of evaluations, the values of the varying targets of every one and the
    /// outputs of its conditions: [`Problem::residuals_of`], and the rows of the curves of the
    /// host from one question of the host of all of them, which the function of
    /// [`Problem::with_host`] answers.
    ///
    /// # Errors
    ///
    /// A fit with a curve of the host and no function which answers it, or a function which
    /// fails; an answer which does not fit a curve fails that curve.
    pub(crate) fn evaluated(
        &self,
        evaluations: &[Evaluation<'_>],
    ) -> Result<Vec<Vec<f64>>, FitError> {
        let mut residuals = self.unfinished(evaluations)?;
        for (into, (values, outputs)) in residuals.iter_mut().zip(evaluations) {
            self.finish(values, into, outputs);
        }
        Ok(residuals)
    }

    /// The residuals of evaluations with every row of their curves written, the ones of the
    /// host included, before [`Problem::finish`].
    fn unfinished(&self, evaluations: &[Evaluation<'_>]) -> Result<Vec<Vec<f64>>, FitError> {
        let mut residuals: Vec<Vec<f64>> = evaluations
            .iter()
            .map(|(values, outputs)| self.residuals_of(values, outputs))
            .collect();
        let outputs: Vec<&[Option<Vec<f64>>]> = evaluations.iter().map(|(_, o)| *o).collect();
        if let Some(question) = self.host_question(&outputs) {
            let observe = self.host.as_ref().ok_or_else(|| {
                FitError::Request(
                    "has curves of observables of the host, and no function of the host which \
                     answers them: give the problem one (`Problem::with_host`)"
                        .to_string(),
                )
            })?;
            let answer = observe(&question)
                .map_err(|message| FitError::Request(format!("the host failed: {message}")))?;
            for (e, into) in residuals.iter_mut().enumerate() {
                self.write_host(into, e, outputs[e], &question, &answer);
            }
        }
        Ok(residuals)
    }

    /// The residuals of an evaluation at the values of the varying targets `values` once
    /// every row of its curves is written, the ones of the host included, from the outputs of
    /// its conditions: profiled over the inner problem of a hierarchical fit
    /// ([`Problem::with_inner`]), whose optimum the problem remembers
    /// ([`Problem::inner_remembered`]), and through the loss of the problem; the rows of the
    /// priors have no loss.
    pub(crate) fn finish(
        &self,
        values: &[f64],
        residuals: &mut [f64],
        outputs: &[Option<Vec<f64>>],
    ) {
        self.finish_solved(values, residuals, outputs, None);
    }

    /// [`Problem::finish`] with the optimum of the inner problem, where a caller solved it
    /// already from the same rows of the inner measurements.
    fn finish_solved(
        &self,
        values: &[f64],
        residuals: &mut [f64],
        outputs: &[Option<Vec<f64>>],
        solved: Option<&crate::inner::Solution>,
    ) {
        if let Some(inner) = &self.inner {
            let owned;
            let solution = if inner.failed(outputs) {
                None
            } else if let Some(solved) = solved {
                Some(solved)
            } else {
                owned = inner.solve(residuals);
                Some(&owned)
            };
            inner.profile(residuals, solution);
            // a fit with an inner problem has no loss: the cost of the optimizer
            let cost = 0.5 * residuals.iter().map(|r| r * r).sum::<f64>();
            self.remembered
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .keep(
                    values,
                    cost,
                    solution.map(|solution| solution.values.clone()),
                    self.free.len(),
                );
        }
        if let Some(loss) = self.loss {
            let at = self.priors_at();
            for value in &mut residuals[..at] {
                *value = loss.apply(*value);
            }
        }
    }

    /// The question of the host of evaluations, the outputs of the conditions of every one:
    /// a point per evaluation and condition with a curve of the host whose integration did not
    /// fail, its index `evaluation * conditions + condition`, and every observable of the host
    /// of the fit; `None` for a fit without a curve of the host.
    pub(crate) fn host_question(
        &self,
        evaluations: &[&[Option<Vec<f64>>]],
    ) -> Option<HostObservables> {
        if !self.observes() {
            return None;
        }
        let mut observables: Vec<String> = Vec::new();
        for point in self.points.iter() {
            for curve in &point.curves {
                if let Some(Reduction::Host(host)) = &curve.reduction
                    && !observables.contains(&host.observable)
                {
                    observables.push(host.observable.clone());
                }
            }
        }
        let n = self.points.len();
        let mut points = Vec::new();
        for (e, outputs) in evaluations.iter().enumerate() {
            for (c, (point, output)) in self.points.iter().zip(outputs.iter()).enumerate() {
                if let Some(output) = output
                    && let Some(host) = point.host_point(output, e * n + c)
                {
                    points.push(host);
                }
            }
        }
        Some(HostObservables {
            observables,
            points,
            scalars: Vec::new(),
        })
    }

    /// Writes the rows of the curves of the host of the evaluation `e` from the answer of the
    /// host to `question`: the value of its observable at the point of its condition, or
    /// [`FAILED_RESIDUAL`] where the host failed there or answered no value which fits.
    pub(crate) fn write_host(
        &self,
        into: &mut [f64],
        e: usize,
        outputs: &[Option<Vec<f64>>],
        question: &HostObservables,
        answer: &HostObserved,
    ) {
        let n = self.points.len();
        for (c, (point, output)) in self.points.iter().zip(outputs).enumerate() {
            if output.is_none() || point.host.is_none() {
                continue;
            }
            let index = e * n + c;
            let at = question.points.iter().position(|p| p.index == index);
            for curve in &point.curves {
                let Some(Reduction::Host(host)) = &curve.reduction else {
                    continue;
                };
                let failed = answer
                    .errors
                    .iter()
                    .any(|error| error.observable == host.observable && error.index == index);
                let predictions = at.filter(|_| !failed).and_then(|at| {
                    let values = answer.values.get(&host.observable)?.get(at)?;
                    host.values(
                        values,
                        &question.points[at].time,
                        &curve.grid,
                        curve.values.len(),
                    )
                });
                let rows = &mut into[curve.offset..curve.offset + curve.n_rows()];
                match predictions {
                    Some(predictions) => rows.copy_from_slice(&curve.rows_from(predictions)),
                    None => rows.fill(FAILED_RESIDUAL),
                }
            }
        }
    }

    /// The residuals of the values of the varying targets of a point ([`Problem::values`])
    /// from the output of every condition there, in the order of the conditions (`None` for a
    /// failed integration): the rows of the curves and then the rows of the priors.
    pub(crate) fn residuals_of(&self, values: &[f64], outputs: &[Option<Vec<f64>>]) -> Vec<f64> {
        let mut residuals = vec![0.0; self.n_residuals];
        self.write_evaluation(&mut residuals, outputs);
        let at = self.priors_at();
        self.priors.write(&mut residuals[at..], values);
        residuals
    }

    /// The number of conditions of the fit, the simulations of one evaluation.
    #[must_use]
    pub fn n_conditions(&self) -> usize {
        self.points.len()
    }

    /// The simulation of a condition at the values of the varying targets of a point
    /// ([`Problem::values`]), which a host whose tables the problem reads simulates.
    #[must_use]
    pub fn simulation(&self, condition: usize, values: &[f64]) -> Simulation {
        let point = &self.points[condition];
        Simulation {
            condition,
            model: point.model,
            request: with_values(&point.request, &point.varying, &point.values(values, &[])),
        }
    }

    pub(crate) fn sensitive_simulation(&self, condition: usize, values: &[f64]) -> Simulation {
        let mut simulation = self.simulation(condition, values);
        let point = &self.points[condition];
        simulation.request.sensitivities.clone_from(&point.varying);
        simulation
            .request
            .linear_sensitivities
            .clone_from(&point.linear_targets);
        simulation
    }

    fn sensitivity_factors(&self, x: &[f64]) -> Vec<Option<(usize, f64)>> {
        self.slots
            .iter()
            .map(|slot| match slot {
                Slot::Free { at, scale } => Some((*at, scale.derivative(x[*at]))),
                Slot::Fixed(_) => None,
            })
            .collect()
    }

    fn write_blocks(&self, jacobian: &mut [f64], blocks: &[Option<Vec<f64>>], k: usize) {
        for (point, block) in self.points.iter().zip(blocks) {
            if let Some(block) = block {
                point.write_block(jacobian, block, k);
            }
        }
        for curve in self.interpolated.iter() {
            curve.write_block(jacobian, &self.points, blocks, k);
        }
    }

    fn apply_loss_derivative(&self, jacobian: &mut [f64], residuals: &[f64], k: usize) {
        if let Some(loss) = self.loss {
            // the chain rule of the loss: a row of a curve times the derivative of the loss at
            // its residual before the loss
            let at = self.priors_at();
            for (row, residual) in residuals[..at].iter().enumerate() {
                let derivative = loss.derivative(*residual);
                for entry in &mut jacobian[row * k..(row + 1) * k] {
                    *entry *= derivative;
                }
            }
        }
    }

    /// The residuals and Jacobian from one table per condition. A failed
    /// integration or a nonfinite derivative calls for finite differences.
    pub(crate) fn host_sensitivities(
        &self,
        x: &[f64],
        tables: Vec<Result<SimulationResult, EngineError>>,
    ) -> Result<Option<HostDerivatives>, FitError> {
        let k = self.free.len();
        let values = self.values(x);
        let factors = self.sensitivity_factors(x);
        let mut outputs = Vec::with_capacity(self.points.len());
        let mut blocks = Vec::with_capacity(self.points.len());
        let mut fallback = false;
        for (point, result) in self.points.iter().zip(tables) {
            let table = match result {
                Ok(table) => table,
                Err(EngineError::Integration { .. }) => {
                    fallback = true;
                    continue;
                }
                Err(error) => return Err(error.into()),
            };
            if table.n_rows.checked_mul(table.columns.len()) != Some(table.values.len())
                || point
                    .sensitivity_layout
                    .as_ref()
                    .is_some_and(|(rows, columns)| {
                        *rows != table.n_rows || columns != &table.columns
                    })
                || !table.sensitivities.as_ref().is_some_and(|s| {
                    s.parameters == point.varying
                        && table.values.len().checked_mul(point.varying.len())
                            == Some(s.values.len())
                })
            {
                return Err(FitError::Request(
                    "missing or inconsistent sensitivity table".to_string(),
                ));
            }
            let output = point.residuals(&table)?;
            let block = point.block(&table, &point.links(&factors, &values), k)?;
            fallback |=
                block.iter().any(|v| !v.is_finite()) && output.iter().all(|v| v.is_finite());
            blocks.push(Some(block));
            outputs.push(Some(output));
        }
        if fallback {
            return Ok(None);
        }
        let mut jacobian = vec![0.0; self.n_residuals * k];
        self.priors
            .write_block(&mut jacobian[self.priors_at() * k..], &values, &factors, k);
        self.write_blocks(&mut jacobian, &blocks, k);
        let mut residuals = self.residuals_of(&values, &outputs);
        let solution = self.inner.as_ref().and_then(|inner| {
            let solution = (!inner.failed(&outputs)).then(|| inner.solve(&residuals));
            inner.profile_jacobian(solution.as_ref(), &mut jacobian, k);
            solution
        });
        self.apply_loss_derivative(&mut jacobian, &residuals, k);
        self.finish_solved(&values, &mut residuals, &outputs, solution.as_ref());
        Ok(Some(HostDerivatives {
            residuals,
            jacobian,
        }))
    }

    /// The varying targets of every condition and their values at a point of the search space,
    /// the values the host derives for its targets of the host among them (one question of
    /// every condition with such targets): what a condition sets before its initialization at
    /// that point, which a simulation of another output of the condition takes
    /// ([`with_values`]); `None` for a condition whose values the host failed to derive.
    ///
    /// # Errors
    ///
    /// A fit which derives values of the host without a function of the host, or a function
    /// which fails as a whole.
    #[cfg(feature = "native")]
    pub fn condition_values(&self, x: &[f64]) -> Result<Vec<Option<ConditionValues>>, FitError> {
        let values = self.values(x);
        let shots: Vec<Shot<'_>> = self
            .points
            .iter()
            .enumerate()
            .map(|(condition, point)| Shot {
                point,
                condition,
                values: &values,
            })
            .collect();
        let host = self.derived_of(&shots)?;
        Ok(self
            .points
            .iter()
            .zip(host)
            .map(|(point, host)| {
                host.map(|host| {
                    (
                        point.varying.clone(),
                        point.values(&values, &host).into_owned(),
                    )
                })
            })
            .collect())
    }

    /// Simulates requests of conditions on the batch, each on the model of its condition (its
    /// index in the conditions of the fit), in their order: a simulation of a condition with
    /// another output, e.g. the whole timecourse of a curve of a report, at the values of
    /// [`Problem::condition_values`]. A failed integration is `None`.
    ///
    /// # Errors
    ///
    /// A condition the fit has not, a refusal or a failure of the engine in itself.
    #[cfg(feature = "native")]
    pub fn simulate_conditions(
        &self,
        requests: &[(usize, SimulationRequest)],
    ) -> Result<Vec<Option<SimulationResult>>, FitError> {
        if let Some((at, _)) = requests.iter().find(|(c, _)| *c >= self.points.len()) {
            return Err(FitError::Request(format!(
                "has no condition {at} of its {} conditions",
                self.points.len()
            )));
        }
        let outcomes = self.workers()?.map_at(
            requests,
            |(condition, _)| self.points[*condition].model,
            |instance, (_, request)| instance.simulate(request),
        );
        let mut tables = Vec::with_capacity(requests.len());
        for outcome in outcomes {
            tables.push(match outcome {
                Ok(table) => Some(table),
                Err(PointFailure::Engine(EngineError::Integration { .. })) => None,
                Err(PointFailure::Engine(err)) => return Err(FitError::Engine(err)),
                Err(PointFailure::Internal(message)) => return Err(FitError::Point(message)),
            });
        }
        Ok(tables)
    }

    /// The output of a condition from its table, what an evaluation reads of it, see
    /// [`Problem::residuals_of`].
    pub(crate) fn output_of(
        &self,
        condition: usize,
        table: &SimulationResult,
    ) -> Result<Vec<f64>, EngineError> {
        self.points[condition].residuals(table)
    }

    /// Writes the rows of the curves of one evaluation, the outputs of every condition in the
    /// order of the conditions (`None` for a failed integration), into the residuals of the
    /// fit: the rows of the curves of every condition and then the ones of the curves over a
    /// dimension, which interpolate between the outputs of several conditions.
    fn write_evaluation(&self, into: &mut [f64], outputs: &[Option<Vec<f64>>]) {
        for (point, output) in self.points.iter().zip(outputs) {
            match output {
                Some(output) => point.write(into, output),
                None => point.write_failed(into),
            }
        }
        for curve in self.interpolated.iter() {
            curve.write(into, curve.predictions(&self.points, outputs).as_deref());
        }
    }

    /// Where the rows of the priors begin in the residuals of the fit: after every row of
    /// its curves.
    fn priors_at(&self) -> usize {
        self.n_residuals - self.priors.n_rows()
    }

    /// The cost of a point of the search space, half the sum of the squares of its residuals.
    ///
    /// # Errors
    ///
    /// As [`Problem::residuals`].
    #[cfg(feature = "native")]
    pub fn cost(&self, x: &[f64]) -> Result<f64, FitError> {
        Ok(0.5
            * self
                .residuals(x)?
                .iter()
                .map(|value| value * value)
                .sum::<f64>())
    }

    /// Runs an optimizer over the problem, from the start of its parameters.
    ///
    /// # Errors
    ///
    /// As [`Problem::residuals`], or if the optimizer refuses the bounds of the fit.
    #[cfg(feature = "native")]
    pub fn optimize(&self, settings: &crate::Settings) -> Result<crate::Fit, FitError> {
        crate::optimize::run(self, settings, &self.start(), &crate::Stop::new(), 0)
    }

    /// Runs an optimizer over the problem, from a point of the search space.
    ///
    /// The start of a fit of many starts, the optimum of a fit a profile steps away from and
    /// the best member of a population are such points.
    ///
    /// # Errors
    ///
    /// As [`Problem::optimize`], or if the point is not one of the parameters of the fit.
    #[cfg(feature = "native")]
    pub fn optimize_from(
        &self,
        settings: &crate::Settings,
        from: &[f64],
    ) -> Result<crate::Fit, FitError> {
        crate::optimize::run(self, settings, from, &crate::Stop::new(), 0)
    }

    /// Runs an optimizer over the problem, from a point of the search space, until a caller
    /// stops it.
    ///
    /// # Errors
    ///
    /// As [`Problem::optimize_from`].
    #[cfg(feature = "native")]
    pub fn optimize_with(
        &self,
        settings: &crate::Settings,
        from: &[f64],
        stop: &crate::Stop,
    ) -> Result<crate::Fit, FitError> {
        crate::optimize::run(self, settings, from, stop, 0)
    }

    /// Runs an optimizer over the problem from every one of `starts` (points of the search
    /// space), next to each other on the threads of the batch of the problem: a start whose
    /// evaluation fans out fewer conditions than the pool has threads leaves the others to the
    /// starts beside it, as the starts of a fit of `fit/1` do. Gives, per start in its order,
    /// the cost at the start and the fit, or the error of its run, which fails it alone; the
    /// run of the start `index` is the run `index` of an evolution.
    #[cfg(feature = "native")]
    pub fn optimize_starts(
        &self,
        settings: &crate::Settings,
        starts: &[Vec<f64>],
    ) -> Vec<Result<(f64, crate::Fit), FitError>> {
        use rayon::prelude::*;
        let stop = crate::Stop::new();
        self.install(|| {
            starts
                .par_iter()
                .enumerate()
                .map(|(index, start)| {
                    let cost = self.cost(start)?;
                    let fit = crate::optimize::run(self, settings, start, &stop, index as u64)?;
                    Ok((cost, fit))
                })
                .collect()
        })
    }

    /// Runs `work` on the threads of the batch of the problem, or on the thread of the caller
    /// for a problem whose tables a host hands in.
    #[cfg(feature = "native")]
    pub fn install<R: Send>(&self, work: impl FnOnce() -> R + Send) -> R {
        match &self.workers {
            Some(workers) => workers.install(work),
            None => work(),
        }
    }

    /// The step of the finite difference of the parameter `k` at a point of the search space.
    ///
    /// A relative step of [`DIFF_STEP`], as the `diff_step` of sbmlsim, which points away
    /// from the bound it would cross.
    #[must_use]
    pub fn step(&self, k: usize, x: &[f64]) -> f64 {
        let parameter = &self.free[k];
        let step = DIFF_STEP * x[k].abs().max(1.0);
        let upper = parameter.scale.to_search(parameter.upper);
        if x[k] + step > upper { -step } else { step }
    }

    /// The finite difference of the column of the parameter `k` at a point of the search space
    /// for the jacobian of the problem ([`Problem::jacobian_of`]).
    ///
    /// The forward difference over [`Problem::step`]; the central difference over the same
    /// relative step, or, where one of its points would cross a bound of the parameter, the
    /// one-sided difference of second order whose points stay inside them, away from the bound
    /// as [`Problem::step`] points (a box of less than twice the step leaves it on that side).
    #[must_use]
    pub fn stencil(&self, k: usize, x: &[f64]) -> Stencil {
        if self.jacobian != JacobianChoice::CentralDifferences {
            return Stencil::Forward(self.step(k, x));
        }
        self.central_stencil(k, x)
    }

    /// The central difference of the column of the parameter `k` at a point of the search
    /// space, of [`JacobianChoice::CentralDifferences`] and of a condition whose sensitivities
    /// fail ([`Problem::linearize`]), see [`Problem::stencil`].
    fn central_stencil(&self, k: usize, x: &[f64]) -> Stencil {
        let parameter = &self.free[k];
        let step = DIFF_STEP * x[k].abs().max(1.0);
        let lower = parameter.scale.to_search(parameter.lower);
        let upper = parameter.scale.to_search(parameter.upper);
        if x[k] - step >= lower && x[k] + step <= upper {
            Stencil::Central(step)
        } else if x[k] + 2.0 * step <= upper {
            Stencil::OneSided(step)
        } else {
            Stencil::OneSided(-step)
        }
    }

    /// Where the jacobian of the problem comes from, resolved: the sensitivities of its
    /// conditions or the finite differences of its residuals.
    #[must_use]
    pub fn jacobian_of(&self) -> JacobianChoice {
        self.jacobian
    }

    /// The simulations the problem ran, and the ones of the problems which hold a parameter
    /// of it ([`Problem::fixing`]): what a fit costs, which the rate of an evaluation does
    /// not say once the jacobian of a step is one simulation per condition.
    #[must_use]
    pub fn simulations(&self) -> u64 {
        self.simulations.load(Ordering::Relaxed)
    }

    /// The conditions of the jacobians of the sensitivities the problem took, and the ones of
    /// the problems which hold a parameter of it, whose forward sensitivities failed to
    /// integrate where their simulation did not, so that their blocks of the jacobian are the
    /// central differences of their residuals instead, see [`Problem::linearize`]: a condition
    /// counts once per jacobian it fell back in.
    #[must_use]
    pub fn sensitivity_fallbacks(&self) -> u64 {
        self.fallbacks.load(Ordering::Relaxed)
    }

    /// The jacobian of the residuals at a point of the search space, row major
    /// (`n_residuals * parameters`), of [`Problem::jacobian_of`].
    ///
    /// # Errors
    ///
    /// As [`Problem::residuals`].
    ///
    /// A problem whose curves have no jacobian of the engine (an interpolation over another
    /// column on the steps of the integrator, see [`Problem::refused_jacobian`]) refuses it; its
    /// optimizer takes the difference quotients of the residuals all the same.
    #[cfg(feature = "native")]
    pub fn jacobian(&self, x: &[f64]) -> Result<Vec<f64>, FitError> {
        if let Some(message) = &self.refused_jacobian {
            return Err(FitError::Request(message.clone()));
        }
        self.optimizer_jacobian(x)
    }

    /// [`Problem::jacobian`] at several points of the search space, one jacobian per point in
    /// the order of the points: the conditions of the points of a jacobian of the forward
    /// sensitivities are one batch of the engine, so the points are simulated next to each
    /// other, as [`Problem::residuals_many`] simulates the ones of its residuals. The jacobian
    /// of a point is the one of [`Problem::jacobian`] whatever the other points and the
    /// threads are. The jacobians of the differences of a problem without sensitivities are
    /// taken one point after the other, each a batch of its own.
    ///
    /// # Errors
    ///
    /// As [`Problem::jacobian`].
    #[cfg(feature = "native")]
    pub fn jacobians(&self, points: &[Vec<f64>]) -> Result<Vec<Vec<f64>>, FitError> {
        if let Some(message) = &self.refused_jacobian {
            return Err(FitError::Request(message.clone()));
        }
        if self.jacobian == JacobianChoice::Sensitivities {
            let points: Vec<&[f64]> = points.iter().map(Vec::as_slice).collect();
            Ok(self
                .jacobians_of_sensitivities(&points, false)?
                .into_iter()
                .map(|(jacobian, _, _)| jacobian)
                .collect())
        } else {
            points
                .iter()
                .map(|x| Ok(self.jacobian_of_differences(x)?.0))
                .collect()
        }
    }

    /// Why the problem has no jacobian of the engine, `None` for a problem which has one.
    #[must_use]
    pub fn refused_jacobian(&self) -> Option<&str> {
        self.refused_jacobian.as_deref()
    }

    /// The jacobian an optimizer of the problem steps with: [`Problem::jacobian`], and the
    /// difference quotients of the residuals of a problem which refuses it, as the optimizers of
    /// sbmlsim take the finite differences of the same residuals.
    ///
    /// # Errors
    ///
    /// As [`Problem::residuals`].
    #[cfg(feature = "native")]
    pub fn optimizer_jacobian(&self, x: &[f64]) -> Result<Vec<f64>, FitError> {
        if self.jacobian == JacobianChoice::Sensitivities {
            Ok(self.jacobian_of_sensitivities(x, false)?.0)
        } else {
            Ok(self.jacobian_of_differences(x)?.0)
        }
    }

    /// The residuals and the jacobian of [`Problem::jacobian`] at a point of the search space
    /// out of **one** batch of the engine, with whether the integration of a condition of the
    /// point failed ([`Problem::residuals_failed`]).
    ///
    /// The jacobian of either kind simulates the point itself: the forward sensitivities
    /// integrate the states along with their derivatives, and the finite differences run the
    /// point before the columns of its steps. Its residuals are read off those simulations, so
    /// a caller which needs both (the value and the gradient of an objective) runs the batch of
    /// the jacobian alone instead of that batch and one of [`Problem::residuals`]. The
    /// residuals of the finite differences are the ones of [`Problem::residuals`]; the ones of
    /// the sensitivities are those of the integration of the sensitivities, which agree with
    /// [`Problem::residuals`] to the tolerances of the integrator.
    ///
    /// # Errors
    ///
    /// As [`Problem::jacobian`].
    #[cfg(feature = "native")]
    pub fn linearize(&self, x: &[f64]) -> Result<Linearized, FitError> {
        if let Some(message) = &self.refused_jacobian {
            return Err(FitError::Request(message.clone()));
        }
        let (jacobian, residuals, failed, fallbacks) =
            if self.jacobian == JacobianChoice::Sensitivities {
                let (jacobian, residuals, fallbacks) = self.jacobian_of_sensitivities(x, true)?;
                let (residuals, failed) = residuals.ok_or_else(|| {
                    FitError::Point("the sensitivities gave no residuals".to_string())
                })?;
                (jacobian, residuals, failed, fallbacks)
            } else {
                let (jacobian, residuals, failed) = self.jacobian_of_differences(x)?;
                (jacobian, residuals, failed, 0)
            };
        Ok(Linearized {
            residuals,
            jacobian,
            failed,
            fallbacks,
        })
    }

    /// The jacobian out of the forward sensitivities of the conditions: one simulation per
    /// condition, whatever the number of the parameters, and the derivative of a residual
    /// instead of a difference of two of them. The rows of the priors are analytic as well
    /// and need no simulation, see [`Priors::write_block`].
    ///
    /// The sensitivities of a condition are the derivatives of its columns in the values of
    /// its varying targets, which the scale of a parameter turns into the derivative in the
    /// point of the search space ([`Scale::derivative`]). The block of a condition is reduced
    /// on the thread which simulated it, as its residuals are, so the sensitivities of a
    /// table never leave it either.
    ///
    /// With `with_residuals`, the residuals of the point as well, read off the tables of the
    /// sensitivities ([`Problem::residuals_and_jacobian`]).
    ///
    /// A condition whose sensitivities fail to integrate, or are not finite where its residuals
    /// are, is simulated without them and its block is the central differences of its
    /// residuals ([`Problem::fallback_blocks`]), so that a point whose simulations succeed is a
    /// point the fit may take, whatever its sensitivities do: the sensitivities of a stiff
    /// model can stop at the maximum number of steps where its states do not, and failed rows
    /// with a jacobian of zero would stall an optimizer there. Also gives the number of such
    /// conditions.
    ///
    /// # Errors
    ///
    /// As [`Problem::residuals`].
    #[cfg(feature = "native")]
    fn jacobian_of_sensitivities(
        &self,
        x: &[f64],
        with_residuals: bool,
    ) -> Result<(Vec<f64>, Option<PointResiduals>, usize), FitError> {
        Ok(self
            .jacobians_of_sensitivities(&[x], with_residuals)?
            .remove(0))
    }

    /// [`Problem::jacobian_of_sensitivities`] at several points of the search space: the
    /// conditions of all points are one batch of the engine, so the points are simulated next
    /// to each other, and the jacobian of a point is the one of the point alone whatever the
    /// other points and the threads are.
    #[cfg(feature = "native")]
    fn jacobians_of_sensitivities(
        &self,
        points: &[&[f64]],
        with_residuals: bool,
    ) -> Result<Vec<SensitivityJacobian>, FitError> {
        let k = self.free.len();
        let values: Vec<Vec<f64>> = points.iter().map(|x| self.values(x)).collect();
        let factors: Vec<Vec<Option<(usize, f64)>>> =
            points.iter().map(|x| self.sensitivity_factors(x)).collect();
        let (values, factors) = (&values, &factors);
        // every condition of every point, with the point it is of
        let shots: Vec<(Shot<'_>, usize)> = (0..points.len())
            .flat_map(|at| {
                self.points
                    .iter()
                    .enumerate()
                    .map(move |(condition, point)| {
                        let shot = Shot {
                            point,
                            condition,
                            values: &values[at],
                        };
                        (shot, at)
                    })
            })
            .collect();
        self.simulations
            .fetch_add(shots.len() as u64, Ordering::Relaxed);
        let mut outcomes = self
            .workers()?
            .map_at(
                &shots,
                |(shot, _)| shot.point.model,
                |instance, (shot, at)| {
                    let Some(prepared) = &shot.point.sensitive else {
                        return Err(EngineError::Internal(
                            "a condition of the fit carries no sensitivities".to_string(),
                        ));
                    };
                    let values = shot.point.values(shot.values, &[]);
                    let table = instance.simulate_prepared(prepared, &values)?;
                    let block = shot.point.block(
                        &table,
                        &shot.point.links(&factors[*at], shot.values),
                        k,
                    )?;
                    // the residuals of the curves before the loss, whose derivative the rows
                    // of a fit of a loss are multiplied by, the ones an inner problem is
                    // profiled from, the residuals a caller asked for, and the ones of a block
                    // which is not finite, which tell whether its sensitivities failed
                    let finite = block.iter().all(|value| value.is_finite());
                    let output =
                        if self.loss.is_some() || self.inner.is_some() || with_residuals || !finite
                        {
                            Some(shot.point.residuals(&table)?)
                        } else {
                            None
                        };
                    Ok((block, output, finite))
                },
            )
            .into_iter();
        let conditions = self.points.len();
        points
            .iter()
            .enumerate()
            .map(|(at, x)| {
                let outcomes: Vec<_> = outcomes.by_ref().take(conditions).collect();
                self.jacobian_of_outcomes(x, &values[at], &factors[at], outcomes, with_residuals)
            })
            .collect()
    }

    /// The jacobian of a point out of the outcomes of the sensitivities of its conditions,
    /// see [`Problem::jacobian_of_sensitivities`].
    #[cfg(feature = "native")]
    fn jacobian_of_outcomes(
        &self,
        x: &[f64],
        values: &[f64],
        factors: &[Option<(usize, f64)>],
        outcomes: Vec<SensitivityOutcome>,
        with_residuals: bool,
    ) -> Result<SensitivityJacobian, FitError> {
        let k = self.free.len();
        let shots: Vec<Shot<'_>> = self
            .points
            .iter()
            .enumerate()
            .map(|(condition, point)| Shot {
                point,
                condition,
                values,
            })
            .collect();
        let mut jacobian = vec![0.0; self.n_residuals * k];
        let at = self.priors_at();
        self.priors
            .write_block(&mut jacobian[at * k..], values, factors, k);
        let mut blocks = Vec::with_capacity(shots.len());
        let mut outputs = Vec::with_capacity(shots.len());
        let mut failed = Vec::new();
        for (shot, outcome) in shots.iter().zip(outcomes) {
            let (block, output) = match outcome {
                // sensitivities which are not finite where the residuals are (a right hand side
                // without a derivative at the point, which the integration does not fail on as
                // their error control is off) failed as the ones which did not integrate did
                Ok((_, Some(output), false)) if output.iter().all(|value| value.is_finite()) => {
                    failed.push(shot.condition);
                    (None, None)
                }
                Ok((block, output, _)) => (Some(block), output),
                Err(PointFailure::Engine(EngineError::Integration { .. })) => {
                    failed.push(shot.condition);
                    (None, None)
                }
                Err(PointFailure::Engine(err)) => return Err(FitError::Engine(err)),
                Err(PointFailure::Internal(message)) => return Err(FitError::Point(message)),
            };
            blocks.push(block);
            outputs.push(output);
        }
        // the conditions whose sensitivities failed, by the differences of their simulations;
        // one whose simulation fails as well is a point of the search space the fit may not
        // take: its residuals are `FAILED_RESIDUAL` and its block of the jacobian says nothing,
        // so the optimizer rejects the step by its cost
        let mut fallbacks = 0;
        if !failed.is_empty() {
            for (&condition, found) in failed.iter().zip(self.fallback_blocks(x, &failed)?) {
                if let Some((block, output)) = found {
                    blocks[condition] = Some(block);
                    outputs[condition] = Some(output);
                    fallbacks += 1;
                }
            }
            self.fallbacks
                .fetch_add(fallbacks as u64, Ordering::Relaxed);
        }
        self.write_blocks(&mut jacobian, &blocks, k);
        // the optimum of the inner problem of the rows of the inner measurements, which the
        // residuals of the point profile as well
        let mut solution = None;
        if let Some(inner) = &self.inner {
            // a condition which has no output after its fallback (its simulation failed, or a
            // difference of its fallback did) is simulated without sensitivities: the inner
            // optimum reads the simulated values of every measurement of its groups, and the
            // rows of that condition have no derivative, as they have none in a fit without an
            // inner problem
            let mut complete = outputs.clone();
            let missing: Vec<Shot<'_>> = shots
                .iter()
                .zip(&outputs)
                .filter(|(_, output)| output.is_none())
                .map(|(shot, _)| Shot {
                    point: shot.point,
                    condition: shot.condition,
                    values,
                })
                .collect();
            if !missing.is_empty() {
                for (shot, output) in missing.iter().zip(self.run(&missing)?) {
                    complete[shot.condition] = output;
                }
            }
            // the total derivatives of the rows of the inner measurements, from the rows
            // before the inner problem; a fit with an inner problem has no loss
            let raw = self.residuals_of(values, &complete);
            solution = (!inner.failed(&complete)).then(|| inner.solve(&raw));
            inner.profile_jacobian(solution.as_ref(), &mut jacobian, k);
        }
        if self.loss.is_some() {
            self.apply_loss_derivative(&mut jacobian, &self.residuals_of(values, &outputs), k);
        }
        let residuals = if with_residuals {
            // the outputs of the conditions which failed are `None`, whose rows are
            // `FAILED_RESIDUAL`, as in `Problem::residuals_failed`
            let failed = outputs.iter().any(Option::is_none);
            // the rows of the inner measurements are the ones of `raw` above where none of
            // their conditions failed, so the optimum solved there is the one of these
            let mut residuals = self.unfinished(&[(values, outputs.as_slice())])?.remove(0);
            self.finish_solved(values, &mut residuals, &outputs, solution.as_ref());
            Some((residuals, failed))
        } else {
            None
        };
        Ok((jacobian, residuals, fallbacks))
    }

    /// The blocks of the jacobian of the conditions `failed`, whose sensitivities failed to
    /// integrate or were not finite, by the central differences of their outputs ([`Problem::central_stencil`]),
    /// with the output of the simulation of the point itself: what
    /// [`JacobianChoice::CentralDifferences`] gives their rows, out of the same simulations.
    /// One batch of `2 * parameters + 1` simulations per condition, the ones of the other
    /// conditions are not repeated.
    ///
    /// `None` for a condition whose simulation fails as well, or a difference of one of its
    /// columns which cannot be taken: a central difference one of whose points fails is the
    /// forward difference to the other one, and any other difference whose point fails fails
    /// the condition.
    ///
    /// # Errors
    ///
    /// As [`Problem::residuals`].
    #[cfg(feature = "native")]
    fn fallback_blocks(
        &self,
        x: &[f64],
        failed: &[usize],
    ) -> Result<Vec<Option<Fallback>>, FitError> {
        let k = self.free.len();
        let stencils: Vec<Stencil> = (0..k)
            .map(|column| self.central_stencil(column, x))
            .collect();
        let moved = self.moved(x, &stencils);
        let mut shots: Vec<Shot<'_>> = Vec::with_capacity(failed.len() * moved.len());
        for &condition in failed {
            for values in &moved {
                shots.push(Shot {
                    point: &self.points[condition],
                    condition,
                    values,
                });
            }
        }
        let outputs = self.run(&shots)?;
        Ok(failed
            .iter()
            .zip(outputs.chunks(moved.len()))
            .map(|(&condition, outputs)| {
                let at = outputs[0].as_ref()?;
                let block =
                    self.points[condition].difference_block(&stencils, at, &outputs[1..])?;
                Some((block, at.clone()))
            })
            .collect())
    }

    /// The jacobian by the finite differences of the residuals: the column of a parameter is
    /// the difference of the residuals of its [`Problem::stencil`], the forward difference over
    /// [`Problem::step`] or the central difference. The whole jacobian is one batch of the
    /// engine, `(parameters + 1) * conditions` points for the forward differences and
    /// `(2 * parameters + 1) * conditions` for the central ones, which do not depend on each
    /// other, so it fans out over the threads at once instead of once per column.
    ///
    /// The rows of the priors are rows of the residuals, so they are differenced as well and
    /// are as accurate as the rows of a curve here, which is the step of a forward difference
    /// and not the rounding of a derivative: the jacobian of a fit is the one of its
    /// differences or the one of its sensitivities and never a mixture of the two. A step
    /// which leaves the bounds of its parameter, which [`Problem::step`] takes only in a box
    /// of less than twice its step, differences a row of a prior which is `NaN` there.
    ///
    /// # Errors
    ///
    /// As [`Problem::residuals`].
    /// Gives the jacobian, the residuals of the point itself, the first evaluation of the
    /// batch, and whether the integration of a condition of the point failed.
    #[cfg(feature = "native")]
    fn jacobian_of_differences(&self, x: &[f64]) -> Result<(Vec<f64>, Vec<f64>, bool), FitError> {
        let (steps, moved) = self.differences(x);
        let outputs = self.simulate_points(&moved)?;
        // the residuals of the base point and of every column of the difference, one after
        // the other: the points of a column are the conditions of one evaluation
        let evaluations: Vec<Evaluation<'_>> = moved
            .iter()
            .map(Vec::as_slice)
            .zip(outputs.chunks(self.points.len()))
            .collect();
        let failed = outputs[..self.points.len()].iter().any(Option::is_none);
        let mut residuals = self.evaluated(&evaluations)?;
        let jacobian = self.difference_quotient(&steps, &residuals);
        Ok((jacobian, residuals.swap_remove(0), failed))
    }

    /// The finite differences of a point of the search space ([`Problem::stencil`]) and the
    /// values of the varying targets ([`Problem::values`]) of the point itself and then of the
    /// points of the difference of every column, whose residuals the difference quotient of
    /// the jacobian reads ([`Problem::difference_quotient`]).
    pub(crate) fn differences(&self, x: &[f64]) -> (Vec<Stencil>, Vec<Vec<f64>>) {
        let k = self.free.len();
        let stencils: Vec<Stencil> = (0..k).map(|column| self.stencil(column, x)).collect();
        let moved = self.moved(x, &stencils);
        (stencils, moved)
    }

    /// The values of the varying targets of a point of the search space and then of the
    /// points of the difference of every column, of `stencils`.
    fn moved(&self, x: &[f64], stencils: &[Stencil]) -> Vec<Vec<f64>> {
        let mut moved: Vec<Vec<f64>> = Vec::with_capacity(2 * stencils.len() + 1);
        moved.push(self.values(x));
        for (column, stencil) in stencils.iter().enumerate() {
            for shift in stencil.shifts() {
                let mut shifted = x.to_vec();
                shifted[column] += shift;
                moved.push(self.values(&shifted));
            }
        }
        moved
    }

    /// The jacobian of the finite differences, row major, from the residuals of the points of
    /// [`Problem::differences`]: the residuals of the point and then the ones of the points of
    /// every column.
    pub(crate) fn difference_quotient(
        &self,
        stencils: &[Stencil],
        residuals: &[Vec<f64>],
    ) -> Vec<f64> {
        let k = stencils.len();
        let at = &residuals[0];
        let mut jacobian = vec![0.0; self.n_residuals * k];
        let mut first = 1;
        for (column, stencil) in stencils.iter().enumerate() {
            let points = &residuals[first..first + stencil.shifts().len()];
            first += points.len();
            let mut moved = Vec::with_capacity(points.len());
            for row in 0..self.n_residuals {
                moved.clear();
                moved.extend(points.iter().map(|point| point[row]));
                jacobian[row * k + column] = stencil.quotient(at[row], &moved);
            }
        }
        jacobian
    }

    /// Runs the points of a batch and reduces every one of them on the thread of the point to
    /// its output ([`Point::residuals`]).
    ///
    /// The output of a point whose integration failed is `None`, whose residuals are
    /// [`FAILED_RESIDUAL`] ([`Problem::write_evaluation`]); any other failure of the engine
    /// is an error of the fit.
    #[cfg(feature = "native")]
    fn run(&self, shots: &[Shot<'_>]) -> Result<Vec<Option<Vec<f64>>>, FitError> {
        self.run_reduced(shots, |_, point, table| point.residuals(&table))
    }

    #[cfg(feature = "native")]
    fn run_reduced<T: Send>(
        &self,
        shots: &[Shot<'_>],
        reduce: impl Fn(usize, &Point, SimulationResult) -> Result<T, EngineError> + Sync,
    ) -> Result<Vec<Option<T>>, FitError> {
        // the values the host derives for the shots of conditions with targets of the host,
        // one question for the whole batch; a shot whose values the host failed to derive is
        // not simulated and fails as a failed integration
        let host = self.derived_of(shots)?;
        let simulated: Vec<(usize, &Shot<'_>, &[f64])> = shots
            .iter()
            .zip(&host)
            .enumerate()
            .filter_map(|(i, (shot, host))| host.as_deref().map(|host| (i, shot, host)))
            .collect();
        self.simulations
            .fetch_add(simulated.len() as u64, Ordering::Relaxed);
        let mut outcomes = self
            .workers()?
            .map_at(
                &simulated,
                |(_, shot, _)| shot.point.model,
                |instance, (i, shot, host)| {
                    let Some(prepared) = &shot.point.prepared else {
                        return Err(EngineError::Internal(
                            "a condition of the fit is not prepared on the batch".to_string(),
                        ));
                    };
                    let values = shot.point.values(shot.values, host);
                    let table = instance.simulate_prepared(prepared, &values)?;
                    reduce(*i, shot.point, table)
                },
            )
            .into_iter();
        let mut residuals = Vec::with_capacity(shots.len());
        for host in &host {
            if host.is_none() {
                residuals.push(None);
                continue;
            }
            let outcome = outcomes.next().expect("an outcome of every simulated shot");
            residuals.push(match outcome {
                Ok(residuals) => Some(residuals),
                // a failed integration is a point of the search space the fit may not take
                Err(PointFailure::Engine(EngineError::Integration { .. })) => None,
                Err(PointFailure::Engine(err)) => return Err(FitError::Engine(err)),
                Err(PointFailure::Internal(message)) => return Err(FitError::Point(message)),
            });
        }
        Ok(residuals)
    }

    /// The values the host derives for every shot of a batch ([`Problem::with_derive`]): empty
    /// values for a shot of a condition without targets of the host, `None` for one whose
    /// values the host failed to derive, from one question of every other shot, whose index
    /// is the position of the shot in the batch.
    ///
    /// # Errors
    ///
    /// A fit which derives values of the host without a function of the host, or a function
    /// which fails as a whole.
    #[cfg(feature = "native")]
    fn derived_of(&self, shots: &[Shot<'_>]) -> Result<Vec<Option<Vec<f64>>>, FitError> {
        let mut host: Vec<Option<Vec<f64>>> = shots.iter().map(|_| Some(Vec::new())).collect();
        let mut points = Vec::new();
        for (index, shot) in shots.iter().enumerate() {
            let point = shot.point;
            if point.derive.is_empty() {
                continue;
            }
            let condition = shot.condition;
            let own = point.values(shot.values, &[]);
            points.push(crate::derive::point(
                index,
                condition,
                &point.request,
                &point.varying,
                &own,
                &point.derive,
            ));
        }
        if points.is_empty() {
            return Ok(host);
        }
        let derive = self
            .derive
            .as_ref()
            .ok_or_else(|| FitError::Request(NO_DERIVE.to_string()))?;
        let question = sbmlsim_abi::HostDerive { points };
        for (point, values) in question
            .points
            .iter()
            .zip(crate::derive::ask(derive.as_ref(), &question)?)
        {
            host[point.index] = values;
        }
        Ok(host)
    }
}

/// The id of the one model of a fit of one model, which a condition may name it by.
pub const DEFAULT_MODEL: &str = "model";

/// The model of every condition, its index in `models`, or why a condition has none.
///
/// A condition of a fit of one model needs no model of its own, and a condition of a fit of
/// several names the one it simulates; a name is the id of a model of the fit whatever the
/// number of models, so a typo is an error and not the first model.
fn models_of(models: &[String], conditions: &[Condition]) -> Result<Vec<usize>, FitError> {
    if models.is_empty() {
        return Err(FitError::Empty("model"));
    }
    let mut by_id: HashMap<&str, usize> = HashMap::with_capacity(models.len());
    for (at, id) in models.iter().enumerate() {
        if by_id.insert(id.as_str(), at).is_some() {
            return Err(FitError::Request(format!(
                "two models of the fit have the id '{id}'"
            )));
        }
    }
    let mut ats = Vec::with_capacity(conditions.len());
    for (at, condition) in conditions.iter().enumerate() {
        let model = match &condition.model {
            None if models.len() == 1 => 0,
            None => {
                return Err(FitError::Condition {
                    at,
                    message: format!(
                        "names no model, and the fit has {} of them: every condition of a \
                         fit of several models names the model it simulates",
                        models.len()
                    ),
                });
            }
            Some(id) => *by_id.get(id.as_str()).ok_or_else(|| FitError::Condition {
                at,
                message: format!("simulates the model '{id}', which the fit has not"),
            })?,
        };
        ats.push(model);
    }
    Ok(ats)
}

/// The same target order and integration scales for a batch and a host.
fn linear_targets(
    varying: &[String],
    parameters: &[Parameter],
    derived: &[Derived],
) -> Vec<String> {
    // a derived value which reads a parameter on its linear scale varies on its linear
    // scale as well
    let linear = |k: &usize| parameters[*k].scale == Scale::Lin;
    parameters
        .iter()
        .filter(|parameter| parameter.scale == Scale::Lin)
        .map(|parameter| &parameter.id)
        .chain(
            derived
                .iter()
                .filter(|value| {
                    value.terms.iter().any(|term| linear(&term.parameter))
                        || value
                            .form
                            .as_ref()
                            .is_some_and(|form| form.parameters().iter().any(linear))
                })
                .map(|value| &value.target),
        )
        .filter(|id| varying.contains(id))
        .cloned()
        .collect()
}

/// Every condition of a fit prepared with the forward sensitivities of its varying targets,
/// `varyings` per condition: the targets of the parameters and of its derived values. The
/// step of the differences along the sensitivity of a parameter searched on its linear scale,
/// and of a derived value which reads one, is not relative to its value, which can be 0 or
/// close to it (`linear_sensitivities`).
///
/// A condition which carries none is refused: the jacobian of a fit is the one of the
/// sensitivities or the one of the differences, and never a mixture of the two, which would
/// be a jacobian of two accuracies. So is a condition whose derived value has a target the
/// sensitivities do not carry, which the fit would otherwise have to difference.
#[cfg(feature = "native")]
fn sensitive_conditions(
    validators: &mut [Option<NativeInstance>],
    conditions: &[Condition],
    ats: &[usize],
    varyings: &[Vec<String>],
    parameters: &[Parameter],
) -> Result<Vec<Option<PreparedSimulation>>, FitError> {
    let mut prepared = Vec::with_capacity(conditions.len());
    for (((at, condition), model), varying) in conditions
        .iter()
        .enumerate()
        .zip(ats.iter())
        .zip(varyings.iter())
    {
        let instance = validators[*model]
            .as_mut()
            .expect("this condition already prepared its ordinary request");
        let mut request = condition.request.clone();
        request.sensitivities = varying.to_vec();
        request.linear_sensitivities = linear_targets(varying, parameters, &condition.derived);
        match instance.prepare(&request, varying) {
            Ok(sensitive) => prepared.push(Some(sensitive)),
            Err(EngineError::Unsupported(message)) => {
                return Err(FitError::Condition {
                    at,
                    message: format!("carries no forward sensitivities: {message}"),
                });
            }
            Err(error) => {
                return Err(FitError::Condition {
                    at,
                    message: format!("cannot be prepared with its sensitivities: {error}"),
                });
            }
        }
    }
    Ok(prepared)
}

/// Checks the pins of a condition: a parameter of the fit, pinned once, at a finite value.
fn check_pinned(at: usize, condition: &Condition, parameters: usize) -> Result<(), FitError> {
    let mut seen = vec![false; parameters];
    for pin in &condition.pinned {
        let fault = if pin.parameter >= parameters {
            Some(format!(
                "pins the parameter {} of a fit of {parameters} parameters",
                pin.parameter
            ))
        } else if std::mem::replace(&mut seen[pin.parameter], true) {
            Some(format!("pins the parameter {} twice", pin.parameter))
        } else if !pin.value.is_finite() {
            Some(format!(
                "pins the parameter {} at {}, which is not finite",
                pin.parameter, pin.value
            ))
        } else {
            None
        };
        if let Some(message) = fault {
            return Err(FitError::Condition { at, message });
        }
    }
    Ok(())
}

/// Resolves a curve over a dimension: its points, their values and the bracket of every
/// measurement, with its nodes still to be placed in the conditions of its points.
fn resolve_dimension(
    at: usize,
    curve: &Curve,
    dimension: &Dimension,
    tables: &[Option<SimulationResult>],
    offset: usize,
) -> Result<Interpolated, FitError> {
    let fault = |message: String| FitError::Curve { at, message };
    let Dimension {
        conditions,
        values,
        x,
        reductions,
    } = dimension;
    if conditions.len() < 2 {
        return Err(fault(format!(
            "interpolates over {} points of a dimension, and a curve of one point is a curve \
             of its condition",
            conditions.len()
        )));
    }
    if values.len() != conditions.len() {
        return Err(fault(format!(
            "has {} conditions and {} values of its dimension",
            conditions.len(),
            values.len()
        )));
    }
    if let Some(condition) = conditions.iter().find(|c| **c >= tables.len()) {
        return Err(fault(format!(
            "reads the condition {condition}, which the fit has not"
        )));
    }
    if curve.condition != conditions[0] {
        return Err(fault(format!(
            "reads the condition {} and a dimension whose first condition is {}",
            curve.condition, conditions[0]
        )));
    }
    for (index, condition) in conditions.iter().enumerate() {
        if conditions[..index].contains(condition) {
            return Err(fault(format!(
                "has the condition {condition} twice in its dimension"
            )));
        }
    }
    if !values.iter().all(|value| value.is_finite())
        || values.windows(2).any(|pair| pair[0] >= pair[1])
    {
        return Err(fault(format!(
            "has the values {values:?} of its dimension, which do not increase strictly or \
             are not finite"
        )));
    }
    if !reductions.is_empty() && reductions.len() != conditions.len() {
        return Err(fault(format!(
            "has {} conditions and {} reductions of its dimension",
            conditions.len(),
            reductions.len()
        )));
    }
    if !reductions.is_empty() && curve.reduction.is_some() {
        return Err(fault(
            "carries a reduction and the reductions of the points of its dimension: a \
             point reads one of them"
                .to_string(),
        ));
    }
    if x.len() != curve.values.len() {
        return Err(fault(format!(
            "has {} values and {} x of its dimension",
            curve.values.len(),
            x.len()
        )));
    }
    let (first, last) = (values[0], values[values.len() - 1]);
    if let Some(outside) = x.iter().find(|x| !(**x >= first && **x <= last)) {
        return Err(fault(format!(
            "measures at the x {outside}, which is outside of its dimension [{first}, {last}]"
        )));
    }
    if curve
        .likelihood
        .as_ref()
        .is_some_and(|likelihood| likelihood.noise_column.is_some())
    {
        return Err(fault(
            "carries a 'noise_column' and a dimension: the noise of a column is a value of one \
             condition, which a curve over a dimension interpolates between"
                .to_string(),
        ));
    }
    // the noise of every measurement is checked with the nodes, see `resolve`
    Ok(Interpolated {
        offset,
        values: curve.values.clone(),
        noise: curve
            .noise
            .clone()
            .unwrap_or_else(|| vec![1.0; curve.values.len()]),
        weight: signed_weight(curve),
        likelihood: curve
            .likelihood
            .as_ref()
            .map(|likelihood| likelihood.distribution),
        at: values.clone(),
        brackets: x.iter().map(|x| Bracket::of(*x, values)).collect(),
        nodes: vec![(0, 0); conditions.len()],
    })
}

/// Checks the targets of the host of a condition ([`Condition::host`]) against its varying
/// targets before them, the parameters and its derived values: a target of the host is set
/// once and by the host alone.
fn check_host(at: usize, condition: &Condition, varying: &[String]) -> Result<(), FitError> {
    for (k, target) in condition.host.iter().enumerate() {
        let fault = if target.is_empty() {
            Some("has a target of the host without an id".to_string())
        } else if varying.contains(target) || condition.host[..k].contains(target) {
            Some(format!(
                "derives '{target}' in the host and sets it as a parameter, a derived value or a \
                 target of the host already"
            ))
        } else {
            None
        };
        if let Some(message) = fault {
            return Err(FitError::Condition { at, message });
        }
    }
    Ok(())
}

/// Checks the derived values of a condition and gets its varying targets.
///
/// The varying targets of a condition are the parameters of the fit and then the targets of
/// its derived values, which must be settable entities the parameters do not already set and
/// which the condition must not name twice; a term reads a parameter of the fit.
fn check_derived(
    at: usize,
    condition: &Condition,
    varying: &[String],
) -> Result<Vec<String>, FitError> {
    let mut targets = varying.to_vec();
    for value in &condition.derived {
        let fault = if value.target.is_empty() {
            Some("has a derived value without a target".to_string())
        } else if targets.contains(&value.target) {
            Some(format!(
                "sets '{}' as a derived value and as a parameter or a derived value already",
                value.target
            ))
        } else if !value.constant.is_finite() {
            Some(format!(
                "has the derived value '{}' of the constant {}, which is not finite",
                value.target, value.constant
            ))
        } else if let Some(form) = &value.form
            && let Some(parameter) = form
                .parameters()
                .iter()
                .find(|parameter| **parameter >= varying.len())
        {
            Some(format!(
                "has the derived value '{}', whose form reads the parameter {parameter} of a \
                 fit of {} parameters",
                value.target,
                varying.len()
            ))
        } else {
            value.terms.iter().find_map(|term| {
                if term.parameter >= varying.len() {
                    Some(format!(
                        "has the derived value '{}', which reads the parameter {} of a fit of \
                         {} parameters",
                        value.target,
                        term.parameter,
                        varying.len()
                    ))
                } else if !term.factor.is_finite() {
                    Some(format!(
                        "has the derived value '{}' of the factor {}, which is not finite",
                        value.target, term.factor
                    ))
                } else {
                    None
                }
            })
        };
        if let Some(message) = fault {
            return Err(FitError::Condition { at, message });
        }
        targets.push(value.target.clone());
    }
    Ok(targets)
}

/// Simulates every prepared condition once at the values of the parameters: its table, or
/// `None` for a condition whose integration failed there, see [`Deferred`].
#[cfg(feature = "native")]
fn simulate(
    workers: &Workers,
    prepared: &[PreparedSimulation],
    conditions: &[Condition],
    ats: &[usize],
    values: &[f64],
    host: &[Vec<f64>],
) -> Result<Vec<Option<SimulationResult>>, FitError> {
    let mut tables = Vec::with_capacity(prepared.len());
    let shots: Vec<(usize, &PreparedSimulation, Cow<'_, [f64]>)> = prepared
        .iter()
        .zip(conditions.iter())
        .zip(ats.iter())
        .zip(host)
        .map(|(((prepared, condition), model), host)| {
            let mut values = varying_values(&condition.derived, &condition.pinned, values);
            if !host.is_empty() {
                values.to_mut().extend_from_slice(host);
            }
            (*model, prepared, values)
        })
        .collect();
    let outcomes = workers.map_at(
        &shots,
        |(model, _, _)| *model,
        |instance, (_, prepared, values)| instance.simulate_prepared(prepared, values),
    );
    for (at, outcome) in outcomes.into_iter().enumerate() {
        match outcome {
            Ok(table) => tables.push(Some(table)),
            // a start which does not integrate is a point of the search the fit may not take,
            // as sbmlsim's evaluation of it was, and no fit which cannot be built
            Err(PointFailure::Engine(EngineError::Integration { .. })) => tables.push(None),
            Err(PointFailure::Engine(err)) => {
                return Err(FitError::Condition {
                    at,
                    message: format!("cannot be simulated at the start of the fit: {err}"),
                });
            }
            Err(PointFailure::Internal(message)) => return Err(FitError::Point(message)),
        }
    }
    Ok(tables)
}

/// Checks the parameters of a fit, which an optimizer searches between their bounds.
///
/// A bound may be infinite, a parameter which is not bounded on that side, and the lower
/// bound of a parameter searched on a logarithmic scale may be zero: its search space is
/// unbounded below, as the logarithm maps the positive values onto the real line.
fn check_parameters(parameters: &[Parameter]) -> Result<(), FitError> {
    if parameters.is_empty() {
        return Err(FitError::Empty("parameter"));
    }
    for parameter in parameters {
        let fault =
            if parameter.id.starts_with(DRAW_U_PREFIX) || parameter.id.starts_with(DRAW_X_PREFIX) {
                Some(
                "is a parameter of a draw of distrib, which the seed of its condition draws: it \
                 is no parameter of a fit"
                    .to_string(),
            )
            } else if parameter.lower.is_nan() || parameter.upper.is_nan() {
                Some("has a bound which is NaN".to_string())
            } else if parameter.lower > parameter.upper
                || (parameter.lower == parameter.upper && !parameter.lower.is_finite())
            {
                // equal finite bounds hold the parameter at its value, which an evaluation reads
                // and an optimizer refuses (`optimize::run`)
                Some(format!(
                    "has the bounds [{}, {}], which are not increasing",
                    parameter.lower, parameter.upper
                ))
            } else if !parameter.start.is_finite()
                || parameter.start < parameter.lower
                || parameter.start > parameter.upper
            {
                Some(format!(
                    "starts at {}, outside its bounds [{}, {}]",
                    parameter.start, parameter.lower, parameter.upper
                ))
            } else if parameter.scale.positive() && parameter.lower < 0.0 {
                Some(format!(
                    "is searched on a logarithmic scale and has the lower bound {}, which is \
                 negative",
                    parameter.lower
                ))
            } else if parameter.scale.positive() && parameter.start <= 0.0 {
                Some(format!(
                    "is searched on a logarithmic scale and starts at {}, which has no logarithm",
                    parameter.start
                ))
            } else {
                None
            };
        if let Some(message) = fault {
            return Err(FitError::Parameter {
                id: parameter.id.clone(),
                message,
            });
        }
    }
    Ok(())
}

/// Checks the priors of a fit and gathers them: the prior of a parameter of its own and the
/// correlated ones, which the engine evaluates at the values of the parameters.
///
/// A parameter carries one prior: a second prior of it, and a prior of a parameter which is
/// correlated, would multiply two densities into one objective, which is no prior of the host
/// and no fit a caller means.
fn check_priors(
    priors: Vec<Prior>,
    correlation: Option<Correlation>,
    parameters: &[Parameter],
) -> Result<Priors, FitError> {
    // whether a parameter carries a prior already, the correlated ones first, so that a
    // parameter which is correlated and carries one of its own is reported at that prior
    let mut carried = vec![false; parameters.len()];
    if let Some(correlation) = &correlation {
        check_correlation(correlation, parameters, &mut carried)?;
    }
    for (at, prior) in priors.iter().enumerate() {
        let fault = |message: String| FitError::Prior { at, message };
        if prior.parameter >= parameters.len() {
            return Err(fault(format!(
                "is the prior of the parameter {} of a fit of {} parameters",
                prior.parameter,
                parameters.len()
            )));
        }
        let id = &parameters[prior.parameter].id;
        if std::mem::replace(&mut carried[prior.parameter], true) {
            return Err(fault(format!(
                "is a second prior of '{id}', which carries a prior or is correlated already"
            )));
        }
        if !prior.offset.is_finite() || !prior.normalizer.is_finite() {
            return Err(fault(format!(
                "of '{id}' has the offset {} and the normalizer {}, one of which is not \
                 finite",
                prior.offset, prior.normalizer
            )));
        }
        if prior.lower.is_nan() || prior.upper.is_nan() || prior.lower >= prior.upper {
            return Err(fault(format!(
                "of '{id}' is defined between {} and {}, which are not increasing",
                prior.lower, prior.upper
            )));
        }
        // the row of a value the prior is not defined at is `NaN`, so a prior which does not
        // cover the box an optimizer searches in would be a cost of `NaN` at points of that
        // box and no error anywhere
        let parameter = &parameters[prior.parameter];
        if prior.lower > parameter.lower || prior.upper < parameter.upper {
            return Err(fault(format!(
                "of '{id}' is defined between {} and {}, which does not cover the bounds {} \
                 and {} of the parameter: its row would be `NaN` at a point of the search \
                 space",
                prior.lower, prior.upper, parameter.lower, parameter.upper
            )));
        }
        check_kind(prior.kind, &prior.parameters)
            .map_err(|message| fault(format!("of '{id}' {message}")))?;
    }
    Ok(Priors {
        independent: priors,
        correlation,
    })
}

/// Checks the parameters of a distribution of a prior, which are the ones of its kind.
fn check_kind(kind: PriorKind, parameters: &[f64]) -> Result<(), String> {
    let name = kind.name();
    let arity = kind.arity();
    if parameters.len() != arity {
        return Err(format!(
            "has {} parameters, and the kind {name} takes {}",
            parameters.len(),
            if arity == 1 { "one" } else { "two of them" }
        ));
    }
    if let Some(value) = parameters.iter().find(|value| !value.is_finite()) {
        return Err(format!(
            "has the parameter {value} of its {name} distribution, which is not finite"
        ));
    }
    let first = parameters[0];
    let second = parameters.get(1).copied().unwrap_or(f64::NAN);
    match kind {
        PriorKind::Normal
        | PriorKind::LogNormal
        | PriorKind::Laplace
        | PriorKind::LogLaplace
        | PriorKind::Cauchy => {
            if second <= 0.0 {
                return Err(format!(
                    "is a {name} prior of the scale {second}, which is not positive"
                ));
            }
        }
        PriorKind::Gamma => {
            if first <= 0.0 || second <= 0.0 {
                return Err(format!(
                    "is a {name} prior of the shape {first} and the scale {second}, which are \
                     not both positive"
                ));
            }
        }
        PriorKind::ChiSquare | PriorKind::Exponential | PriorKind::Rayleigh => {
            if first <= 0.0 {
                return Err(format!(
                    "is a {name} prior of the parameter {first}, which is not positive"
                ));
            }
        }
        PriorKind::Uniform | PriorKind::LogUniform => {
            if first >= second {
                return Err(format!(
                    "is a {name} prior between {first} and {second}, which are not increasing"
                ));
            }
            if kind == PriorKind::LogUniform && first <= 0.0 {
                return Err(format!(
                    "is a {name} prior from {first}, which is not positive and has no logarithm"
                ));
            }
        }
    }
    Ok(())
}

/// Checks the correlated priors of a fit and marks their parameters in `carried`.
///
/// The lengths are the ones of a correlation of `k` parameters, so that a row of it is read
/// where the host wrote it, and every value is a number the engine can evaluate the scores
/// and the whitened rows with. The bounds are the ones of the parameters, which the engine
/// does not normalize the multivariate normal over, see [`Correlation`]; a logarithmic prior
/// needs a positive lower bound, since the score of its parameter is a logarithm.
fn check_correlation(
    correlation: &Correlation,
    parameters: &[Parameter],
    carried: &mut [bool],
) -> Result<(), FitError> {
    let fault = |message: String| FitError::Correlation(message);
    let k = correlation.parameters.len();
    if k == 0 {
        return Err(fault("has no parameter".to_string()));
    }
    for (what, length) in [
        ("log", correlation.log.len()),
        ("location", correlation.location.len()),
        ("scale", correlation.scale.len()),
        ("lower", correlation.lower.len()),
        ("upper", correlation.upper.len()),
    ] {
        if length != k {
            return Err(fault(format!(
                "has {k} parameters and {length} of '{what}'"
            )));
        }
    }
    if correlation.inverse.len() != k * k {
        return Err(fault(format!(
            "has {k} parameters and the {} values of its inverse, which is no {k} by {k} \
             matrix",
            correlation.inverse.len()
        )));
    }
    let logarithmic = correlation.log.iter().filter(|log| **log).count();
    if correlation.offsets.len() != logarithmic {
        return Err(fault(format!(
            "has {logarithmic} logarithmic priors and {} offsets of their rows",
            correlation.offsets.len()
        )));
    }
    if let Some(value) = correlation
        .inverse
        .iter()
        .chain(correlation.offsets.iter())
        .find(|value| !value.is_finite())
    {
        return Err(fault(format!(
            "has the value {value} of its inverse or of its offsets, which is not finite"
        )));
    }
    for (at, parameter) in correlation.parameters.iter().enumerate() {
        if *parameter >= parameters.len() {
            return Err(fault(format!(
                "correlates the parameter {parameter} of a fit of {} parameters",
                parameters.len()
            )));
        }
        let id = &parameters[*parameter].id;
        if std::mem::replace(&mut carried[*parameter], true) {
            return Err(fault(format!(
                "correlates '{id}' twice, and a parameter of a correlation is one of its \
                 priors"
            )));
        }
        if !correlation.location[at].is_finite() {
            return Err(fault(format!(
                "gives '{id}' the location {}, which is not finite",
                correlation.location[at]
            )));
        }
        let scale = correlation.scale[at];
        if !scale.is_finite() || scale <= 0.0 {
            return Err(fault(format!(
                "gives '{id}' the scale {scale}, which is not positive and finite"
            )));
        }
        let (lower, upper) = (correlation.lower[at], correlation.upper[at]);
        if lower.is_nan() || upper.is_nan() || lower >= upper {
            return Err(fault(format!(
                "defines the prior of '{id}' between {lower} and {upper}, which are not \
                 increasing"
            )));
        }
        if correlation.log[at] && lower <= 0.0 {
            return Err(fault(format!(
                "gives the logarithmic prior of '{id}' the lower bound {lower}, which is not \
                 positive and has no logarithm"
            )));
        }
    }
    Ok(())
}

/// The weight of a curve which multiplies its residuals: negative for a curve whose residuals
/// are negated ([`Curve::negated`]), which the jacobian follows as well.
fn signed_weight(curve: &Curve) -> f64 {
    if curve.negated {
        -curve.weight
    } else {
        curve.weight
    }
}

/// The residual of least squares of a measurement, `difference / noise * weight`: the
/// difference is divided by the standard deviation and not multiplied by its reciprocal, which
/// rounds once more, so the residual is the one of the caller bitwise (`0.9 / 2.5` is `0.36`
/// where `0.9 * (1.0 / 2.5)` is `0.36000000000000004`). A residual of zero is `0.0` and never
/// `-0.0`, e.g. the one of a measurement of an infinite standard deviation, which carries no
/// information, or of a negated curve where the prediction is the measurement.
fn least_squares(difference: f64, noise: f64, weight: f64) -> f64 {
    difference / noise * weight + 0.0
}

/// The column of a name in the table of a condition, `Err` with the columns of the table where
/// it has none; the column `0` of a condition without a table, see [`resolve`].
fn column_in(table: Option<&SimulationResult>, name: &str) -> Result<usize, Vec<String>> {
    match table {
        None => Ok(0),
        Some(table) => table
            .columns
            .iter()
            .position(|column| column == name)
            .ok_or_else(|| table.columns.clone()),
    }
}

/// Resolves a curve against the table of its condition: its column and the row of a point.
///
/// Without a table (a condition whose integration failed at the start of the fit) the curve is
/// checked by what it carries itself and its columns and rows are none: a stand-in which the
/// fit keeps for the layout of its residuals, while every evaluation resolves the curve again
/// against the table it simulated ([`Deferred`]).
fn resolve(
    at: usize,
    curve: &Curve,
    table: Option<&SimulationResult>,
    offset: usize,
) -> Result<Resolved, FitError> {
    let fault = |message: String| FitError::Curve { at, message };
    match &curve.reduction {
        Some(reduction) => reduction
            .check(&curve.times, curve.values.len())
            .map_err(fault)?,
        None if curve.times.len() != curve.values.len() => {
            return Err(fault(format!(
                "has {} times and {} values",
                curve.times.len(),
                curve.values.len()
            )));
        }
        None => {}
    }
    if curve.values.is_empty() {
        return Err(fault("has no measurement".to_string()));
    }
    if !curve.weight.is_finite() || curve.weight <= 0.0 {
        return Err(fault(format!(
            "has the weight {}, which is not positive and finite",
            curve.weight
        )));
    }
    if curve.negated && curve.likelihood.is_some() {
        return Err(fault(
            "negates its residuals and carries a likelihood: only the residuals of least \
             squares are negated"
                .to_string(),
        ));
    }
    let column = column_in(table, &curve.column).map_err(|columns| {
        fault(format!(
            "reads the column '{}', which its condition does not select: {columns:?}",
            curve.column
        ))
    })?;
    let noise = match &curve.noise {
        None => vec![1.0; curve.values.len()],
        Some(noise) if noise.len() == curve.values.len() => noise.clone(),
        Some(noise) => {
            return Err(fault(format!(
                "has {} values and {} standard deviations",
                curve.values.len(),
                noise.len()
            )));
        }
    };
    for value in &noise {
        // an infinite standard deviation is a measurement which carries no information
        if value.is_nan() || *value <= 0.0 {
            return Err(fault(format!(
                "has the standard deviation {value}, which is no standard deviation of a curve; pass a positive value, or an infinity to drop the point"
            )));
        }
    }
    let likelihood = match &curve.likelihood {
        None => None,
        Some(likelihood) => {
            let column = match &likelihood.noise_column {
                None if curve.noise.is_none() => {
                    return Err(fault(
                        "carries a likelihood and neither a 'noise' nor a 'noise_column': a \
                         standard deviation of one is no noise model"
                            .to_string(),
                    ));
                }
                None => None,
                Some(_) if curve.noise.is_some() => {
                    return Err(fault(
                        "carries a 'noise_column' and a 'noise' as well: the standard \
                         deviation of a measurement is the column of its condition or the \
                         number of its request, not both"
                            .to_string(),
                    ));
                }
                Some(name) => Some(column_in(table, name).map_err(|columns| {
                    fault(format!(
                        "reads the noise_column '{name}', which its condition does not select: \
                         {columns:?}"
                    ))
                })?),
            };
            if column.is_some()
                && curve
                    .reduction
                    .as_ref()
                    .is_some_and(|r| !matches!(r, Reduction::At { .. }))
            {
                return Err(fault(
                    "carries a 'noise_column' and a reduction to one value: the noise of a \
                     column is a value at the time of a measurement, which a reduction to one \
                     value has none of"
                        .to_string(),
                ));
            }
            Some(ResolvedLikelihood {
                distribution: likelihood.distribution,
                noise_column: column,
            })
        }
    };
    if !curve.values.iter().all(|value| value.is_finite()) {
        return Err(fault("has a measurement which is not finite".to_string()));
    }
    if curve.baseline && likelihood.is_some() {
        return Err(fault(
            "carries a baseline and a likelihood: the noise model of a measurement is not the \
             one of its difference to the first measurement"
                .to_string(),
        ));
    }
    if let Some(reduction) = &curve.reduction {
        check_skip(&curve.skip, Some(reduction)).map_err(fault)?;
        let arguments = match reduction {
            Reduction::Formula(formula) => formula
                .arguments
                .iter()
                .map(|argument| {
                    column_in(table, &argument.column).map_err(|columns| {
                        fault(format!(
                            "reads the column '{}' in its formula, which its condition does \
                             not select: {columns:?}",
                            argument.column
                        ))
                    })
                })
                .collect::<Result<Vec<usize>, FitError>>()?,
            Reduction::Host(host) => host
                .columns
                .iter()
                .map(|name| {
                    column_in(table, name).map_err(|columns| {
                        fault(format!(
                            "reads the column '{name}' for the observable '{}' of the host, \
                             which its condition does not select: {columns:?}",
                            host.observable
                        ))
                    })
                })
                .collect::<Result<Vec<usize>, FitError>>()?,
            Reduction::Pk(pk) => match &pk.dose_column {
                None => Vec::new(),
                Some(name) => vec![column_in(table, name).map_err(|columns| {
                    fault(format!(
                        "reads the doses of its analysis from the column '{name}', which its \
                         condition does not select: {columns:?}"
                    ))
                })?],
            },
            _ => Vec::new(),
        };
        if curve.after_change.is_some() {
            return Err(fault(
                "carries the flags of the state after a change and a reduction: a reduction \
                 reads the whole column, an interpolation its flags of the state before a jump"
                    .to_string(),
            ));
        }
        let resolved = Resolved {
            offset,
            column,
            rows: Vec::new(),
            values: curve.values.clone(),
            noise,
            weight: signed_weight(curve),
            likelihood,
            reduction: Some(reduction.clone()),
            grid: curve.times.clone(),
            baseline: curve.baseline,
            skip: curve.skip.clone(),
            arguments,
        };
        if let Some(table) = table {
            check_reduction(&resolved, reduction, table).map_err(fault)?;
        }
        return Ok(resolved);
    }
    check_skip(&curve.skip, None).map_err(fault)?;
    let after = match &curve.after_change {
        None => vec![false; curve.times.len()],
        Some(after) if after.len() == curve.times.len() => after.clone(),
        Some(after) => {
            return Err(fault(format!(
                "has {} times and {} flags of the state after a change",
                curve.times.len(),
                after.len()
            )));
        }
    };
    let mut rows = Vec::with_capacity(curve.times.len());
    if let Some(table) = table {
        let times: Vec<f64> = (0..table.n_rows)
            .map(|row| table.values[row * table.columns.len()])
            .collect();
        for (time, after) in curve.times.iter().zip(after.iter()) {
            rows.push(row_of(*time, &times, *after).ok_or_else(|| {
                fault(format!(
                    "measures at t = {time}, which is no output time of its condition"
                ))
            })?);
        }
    }
    Ok(Resolved {
        offset,
        column,
        rows,
        values: curve.values.clone(),
        noise,
        weight: signed_weight(curve),
        likelihood,
        reduction: None,
        grid: Vec::new(),
        baseline: curve.baseline,
        skip: Vec::new(),
        arguments: Vec::new(),
    })
}

/// Checks the `skip` of a curve and of the arguments of its formula: a reduction to one value
/// of a column reads it (`max`, `min`, `mean`, `at`, which interpolates over the kept rows, and
/// a `PK` analysis of fixed doses), every other curve reads every row and has none to skip, a
/// `PK` of the doses of a column reads them from its rows, a formula and a function of the host
/// carry none of the curve (an argument of a formula carries its own), and a skip time is
/// finite.
fn check_skip(skip: &[f64], reduction: Option<&Reduction>) -> Result<(), String> {
    if let Some(time) = skip.iter().find(|time| !time.is_finite()) {
        return Err(format!("skips the rows at t = {time}, which is not finite"));
    }
    if let Some(Reduction::Formula(formula)) = reduction {
        for argument in &formula.arguments {
            if !argument.skip.is_empty() {
                let reduced = argument.reduction.as_ref();
                if reduced.is_none() {
                    return Err(format!(
                        "skips rows of the argument '{}' of its formula, a column at a row, \
                         which no reduction reads",
                        argument.column
                    ));
                }
                check_skip(&argument.skip, reduced)?;
            }
        }
    }
    if skip.is_empty() {
        return Ok(());
    }
    match reduction {
        Some(
            Reduction::Max { .. }
            | Reduction::Min { .. }
            | Reduction::Mean { .. }
            | Reduction::At { .. },
        ) => Ok(()),
        Some(Reduction::Pk(pk)) if pk.dose_column.is_none() => Ok(()),
        Some(Reduction::Pk(_)) => Err(
            "skips rows of a PK analysis which reads its doses from a column, whose rows it \
             reads whole"
                .to_string(),
        ),
        Some(Reduction::Formula(_) | Reduction::Host(_)) => Err(
            "skips rows of a formula or of a function of the host, whose arguments carry \
             their own"
                .to_string(),
        ),
        None => Err(
            "skips rows and has no reduction, which reads the column at the rows of its times"
                .to_string(),
        ),
    }
}

/// Checks a curve of a reduction against the table of its condition at the start of the fit:
/// the times of an interpolation are within the rows of the simulation, whose rows are the
/// same span of time at every point of the search, and the analysis of a parameter of the
/// non-compartmental analysis runs and has that parameter.
fn check_reduction(
    resolved: &Resolved,
    reduction: &Reduction,
    table: &SimulationResult,
) -> Result<(), String> {
    let full = resolved.column_of(table, table.columns.len(), reduction.time_shift());
    let kept = crate::reduction::Skipped::of(&full, &resolved.skip)?;
    let column = match &kept {
        None => full,
        Some(kept) => kept.column(),
    };
    match reduction {
        Reduction::At { .. } => {
            let finite = column.times.iter().copied().filter(|time| time.is_finite());
            let (first, last) = finite.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), t| {
                (a.min(t), b.max(t))
            });
            if let Some(time) = resolved
                .grid
                .iter()
                .find(|time| **time < first || **time > last)
            {
                return Err(format!(
                    "interpolates at t = {time}, which is outside of the simulation of its \
                     condition [{first}, {last}] in the time of the reduction"
                ));
            }
        }
        Reduction::Formula(formula) => {
            for (k, argument) in formula.arguments.iter().enumerate() {
                if !argument.skip.is_empty() {
                    let column =
                        resolved.column_at(table, table.columns.len(), 0.0, resolved.arguments[k]);
                    crate::reduction::Skipped::of(&column, &argument.skip)?;
                }
            }
            if let Some(over) = formula.at.as_ref().and_then(|at| at.over) {
                let x =
                    resolved.column_at(table, table.columns.len(), 0.0, resolved.arguments[over]);
                let (first, last) = match x.rows() {
                    0 => (f64::NAN, f64::NAN),
                    rows => (x.at(0), x.at(rows - 1)),
                };
                if let Some(value) = resolved
                    .grid
                    .iter()
                    .find(|value| !(**value >= first && **value <= last))
                {
                    return Err(format!(
                        "interpolates at x = {value} over the column '{}', which is outside of \
                         its values [{first}, {last}] from the first row of its condition to \
                         the last",
                        table.columns[resolved.arguments[over]]
                    ));
                }
            }
        }
        Reduction::Pk(pk)
            if !pk.derives(
                &column,
                pk.dose_column
                    .as_ref()
                    .map(|_| {
                        resolved.column_at(
                            table,
                            table.columns.len(),
                            pk.time_shift,
                            resolved.arguments[0],
                        )
                    })
                    .as_ref(),
            )? =>
        {
            return Err(format!(
                "reads the parameter '{}', which the analysis of its column does not derive",
                pk.parameter
            ));
        }
        _ => {}
    }
    Ok(())
}

/// The row of an output time, the nearest one within the resolution of the time.
///
/// The output of a condition has two rows of one time at a change after its start, the state
/// before the change and the state after it, and a chain of a change and the events it fired
/// has more: `after` reads the last row of the nearest time, the state after the whole chain,
/// where the default reads the first of them, the state before the change.
fn row_of(time: f64, times: &[f64], after: bool) -> Option<usize> {
    let mut best: Option<(usize, f64)> = None;
    for (row, output) in times.iter().enumerate() {
        // the row of the steady state after the end is at the time `inf`, which a measurement
        // at steady state (PEtab's `inf`) reads, and whose difference to it is no number
        let distance = if *output == time {
            0.0
        } else {
            (output - time).abs()
        };
        let closer = best.is_none_or(|(_, other)| {
            if after {
                distance <= other
            } else {
                distance < other
            }
        });
        if closer {
            best = Some((row, distance));
        }
    }
    let (row, distance) = best?;
    // the time of a row is the one the integrator reached, so a measurement matches the row
    // of its own time to the resolution of that time and not exactly
    let tolerance = 1e-9 * time.abs().max(1.0);
    (distance <= tolerance).then_some(row)
}

/// A host evaluation with derivatives in the optimizer's coordinates.
pub(crate) struct HostDerivatives {
    pub residuals: Vec<f64>,
    pub jacobian: Vec<f64>,
}
