//! The request of the contract `fit/1`: a fit as a file, which a host writes.
//!
//! A host of the engine (sbmlsim, the command line, JavaScript) resolves its own problem into
//! this schema: the parameters with their bounds and their scale, a request of `simulation/1`
//! per condition, the data of every curve and the optimizer to run. The semantics a fit of
//! the engine and a fit of its host have to agree on lives in the schema, so that a fit is a
//! file one can replay, as `model/2` and `simulation/1` are for a model and a simulation.
//!
//! The types are the request alone and build without the feature `native`, so a planner which
//! writes a request (`sbmlsim-fitproblem`) builds for every target; running it is
//! [`crate::fit`] of the feature `native`. A number of the request which may be infinite (the
//! noise of a measurement which carries no information, the time of a steady state) is
//! written as JSON writes the numbers of sbmlsim: a number, `null` for `NaN` and the strings
//! `"inf"` and `"-inf"`, and every number is read back from any of them.

use sbmlsim_abi::SimulationRequest;
use serde::{Deserialize, Serialize};

use crate::numbers;
use crate::{JacobianChoice, NoiseKind, PriorKind, Reduction, Scale, Settings, Walk};

/// Whether the jacobian of a request is the one of [`JacobianChoice::Auto`], which its
/// serialization leaves out.
fn is_auto(choice: &JacobianChoice) -> bool {
    *choice == JacobianChoice::Auto
}

/// The contract of a fit: the version of the schema of a request and of its answer.
pub const FIT_CONTRACT: &str = "fit/1";

/// The additive fields of `fit/1` this build reads (since 0.35.0) which a release before
/// them would not refuse, or would refuse with an error a host cannot tell from another: a
/// host reads them before it sends such a field, as it reads [`crate::REDUCTIONS`] before it
/// sends a reduction.
///
/// - `"curve.dimension"`: a curve over the points of a dimension of a scan, which
///   interpolates between their conditions ([`CurveRequest::dimension`]);
/// - `"condition.pinned"`: a parameter whose target a condition holds at a value of its own
///   ([`ConditionRequest::pinned`]);
/// - `"curve.baseline"`: a curve whose residuals subtract the first prediction of the curve
///   from every one, the residuals to a baseline of sbmlsim ([`CurveRequest::baseline`]);
/// - `"derived.expression"`: a derived value of a condition which is no linear form of the
///   parameters, an expression of them ([`DerivedRequest::expression`]);
/// - `"loss"`: the loss of the residuals of a least squares fit, which a release before
///   would not apply, fitting the residuals as they are ([`FitRequest::loss`]);
/// - `"condition.derive"`: the targets of a condition whose values a function of the host
///   derives from the parameters at every evaluation ([`ConditionRequest::derive`]);
/// - `"reduction.skip"`: the rows a reduction to one value skips, of a curve
///   ([`CurveRequest::skip`]) and of an argument of a formula
///   ([`crate::FormulaArgument::skip`]).
pub const FIELDS: &[&str] = &[
    "curve.dimension",
    "condition.pinned",
    "curve.baseline",
    "derived.expression",
    "loss",
    "condition.derive",
    "reduction.skip",
];

/// The weight of a curve which does not give one.
fn one() -> f64 {
    1.0
}

/// A fit as a host hands it over.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct FitRequest {
    /// The contract, [`FIT_CONTRACT`].
    pub contract: String,
    /// The parameters of the fit, in the order of the vector of an optimizer.
    pub parameters: Vec<ParameterRequest>,
    /// The conditions of the fit, every one of them a request of `simulation/1`.
    pub conditions: Vec<ConditionRequest>,
    /// The curves of data of the fit.
    pub curves: Vec<CurveRequest>,
    /// The optimizer of the fit and what it may spend; the defaults of [`Settings`] when it
    /// is absent.
    #[serde(default)]
    pub optimizer: Settings,
    /// The points the fit starts from, the values of its parameters on the linear scale, one
    /// run per point and the best of their runs the answer; the start of the parameters
    /// themselves when it is empty.
    #[serde(default)]
    pub starts: Vec<Vec<f64>>,
    /// The threads of the batch of an evaluation; the CPUs of the machine when it is absent,
    /// and what the caller gives takes precedence.
    #[serde(default)]
    pub threads: Option<usize>,
    /// Where the jacobian of a step of the optimizer comes from: `"auto"` what is fastest
    /// for the model, which is the finite differences of the residuals today,
    /// `"sensitivities"` the forward sensitivities of the conditions, where a condition which
    /// does not carry them is refused, `"difference_quotient"` the differences.
    /// `"auto"` when it is absent.
    #[serde(default, skip_serializing_if = "is_auto")]
    pub jacobian: JacobianChoice,
    /// The identifiability of the optimum the fit finds; none of it when the block is absent.
    #[serde(default)]
    pub identifiability: Option<Identifiability>,
    /// The priors of the parameters of the fit, one residual row each, which make the cost
    /// of the fit its negative log posterior up to a constant of the problem, see
    /// [`PriorRequest`]. A parameter whose prior is correlated carries none here.
    ///
    /// Absent, which is every request written before the block existed, the fit has none and
    /// its cost is the one of its curves alone.
    #[serde(default)]
    pub priors: Vec<PriorRequest>,
    /// The correlated priors of the fit, which are one multivariate normal of the scores of
    /// their values, see [`CorrelationRequest`]; none when the block is absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prior_correlation: Option<CorrelationRequest>,
    /// The loss function of the residuals of the curves of a least squares fit, sbmlsim's
    /// `loss_function` (`"soft_l1"`, `"cauchy"`, `"arctan"`): every residual of a curve is
    /// `sign(r) * sqrt(rho(r^2))` of the residual `r` before the loss, with the `rho` of scipy,
    /// so the cost of the fit is `0.5 * sum(rho(r^2))`, the residuals and the jacobian a fit
    /// answers are the ones through the loss, and the rows of the priors have none (since
    /// 0.48.0, which [`FIELDS`] names as `"loss"`: the `FitRequest` of a release before denies
    /// no unknown field, so it would fit the residuals without the loss, and a host sends the
    /// field only to a build which names `"loss"` in [`FIELDS`]). None, or `"linear"`, is the
    /// residuals as they are. The robust loss of the
    /// optimizer, scipy's `loss` with its `f_scale`, is [`Settings::loss`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loss: Option<String>,
}

/// The prior of one parameter of a fit, which the engine evaluates without a simulation.
///
/// The row of a prior is `sqrt(c - 2 log p)` of its log density and of the offset `c` of this
/// block, so that half the sum of the squares of every residual of the fit is its negative
/// log posterior up to `0.5 * c` per prior, a constant of the problem which the host
/// subtracts, as it subtracts the one of a likelihood. The rows of the priors come **after**
/// every row of the curves, the ones of this block in its order and then the rows of
/// [`FitRequest::prior_correlation`].
///
/// The engine evaluates the density of the kind and the host the normalization of the
/// truncation at the bounds, [`PriorRequest::normalizer`]: a distribution function is no term
/// of a density, and a host which truncates a prior at the bounds of its parameter has it
/// already. The row of a value outside the bounds is `NaN`: the prior is not defined there,
/// which is no claim about the cost of such a point, and the bounds of a prior cover the ones
/// of its parameter, so it is no point an optimizer of the fit takes. The row of a value
/// inside them whose density is zero, e.g. outside the support of a uniform prior narrower
/// than its parameter, is the penalty `1e3` of a failed point (since 0.48.0; `NaN` before).
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PriorRequest {
    /// The position of the parameter in the parameters of the fit.
    pub parameter: usize,
    /// The distribution of the prior, one of the eleven of PEtab v2: `"normal"`,
    /// `"log-normal"`, `"uniform"`, `"log-uniform"`, `"laplace"`, `"log-laplace"`, `"cauchy"`,
    /// `"gamma"`, `"chisquare"`, `"exponential"` or `"rayleigh"`.
    pub kind: PriorKind,
    /// The parameters of that distribution, the ones of PEtab, whose meaning is the one of the
    /// kind:
    ///
    /// ```text
    /// normal(mu, s)       the mean and the standard deviation of the value
    /// log-normal(mu, s)   the mean and the standard deviation of its logarithm
    /// laplace(mu, b)      the location and the scale of the value
    /// log-laplace(mu, b)  the location and the scale of its logarithm
    /// uniform(a, b)       the bounds of the value, which increase
    /// log-uniform(a, b)   the bounds of the value as well, both positive
    /// cauchy(x0, g)       the location and the scale of the value
    /// gamma(k, t)         the shape and the scale of the value
    /// chisquare(k)        the degrees of freedom
    /// exponential(b)      the scale of the value, the inverse of its rate
    /// rayleigh(s)         the scale of the value
    /// ```
    ///
    /// The bounds of a `log-uniform` prior are the ones of the value and not of its
    /// logarithm, as PEtab writes them, so its density is `1 / (x (ln(b) - ln(a)))`; a scale,
    /// a shape and the degrees of freedom are positive and the bounds of a uniform kind
    /// increase.
    #[serde(with = "numbers::many")]
    pub parameters: Vec<f64>,
    /// The offset `c` of the row, which keeps `c - 2 log p` positive between the bounds: the
    /// density of a narrow distribution is larger than one, whose negative logarithm has no
    /// root. Twice the largest log density between the bounds makes the row zero at the mode
    /// of the prior, where it is a distance from the mode, which a least squares optimizer
    /// steps to as it steps to the optimum of a curve.
    #[serde(with = "numbers::one")]
    pub offset: f64,
    /// The logarithm of the mass of the prior between the bounds, which the engine subtracts
    /// from the density of the kind; zero for a prior the host does not truncate.
    #[serde(with = "numbers::one")]
    pub normalizer: f64,
    /// The smallest value the prior is defined at, the lower bound of the parameter, which
    /// may be `-inf` as the bound of the parameter may (a host of the library, JSON has no
    /// infinity).
    ///
    /// The bounds have to cover the ones of the parameter, and a prior whose bounds lie
    /// inside them is refused: the row of a value the prior is not defined at is `NaN`, so a
    /// prior narrower than the box an optimizer searches in would be a cost of `NaN` at
    /// points of the fit and no error anywhere.
    #[serde(with = "numbers::one")]
    pub lower: f64,
    /// The largest value it is defined at, the upper bound of the parameter.
    #[serde(with = "numbers::one")]
    pub upper: f64,
}

/// The correlated priors of a fit, one multivariate normal of the scores of their values.
///
/// The priors of several parameters are correlated when their normal scores
/// `z_i = (v_i - location_i) / scale_i` carry a correlation, `v` being the value of the
/// parameter or its logarithm where [`CorrelationRequest::log`] says so, i.e. a normal and a
/// log-normal prior. Their rows are the whitened scores `w = L^-1 z` of the Cholesky factor
/// `L` of that correlation, whose inverse this block carries, so that half the sum of their
/// squares is the quadratic form of the multivariate normal, and one row more per logarithmic
/// prior for the density of its logarithm in the value, `1 / x`.
///
/// The engine normalizes no truncation of a correlated prior: the normal is normalized
/// without the bounds and its constant, `sum(ln(scale)) + ln(det(L)) + k ln(2 pi) / 2`, is a
/// term of the offset of the cost which the host keeps, as it keeps the
/// [`CorrelationRequest::offsets`] of the logarithmic rows. A parameter of this block carries
/// no prior of [`FitRequest::priors`] of its own, which would be a second prior of it.
///
/// The bounds of this block are checked when the fit is read and are no term of its rows: a
/// whitened score outside them is an ordinary number of the multivariate normal and finite
/// wherever the scores are, while the row of an independent prior of [`FitRequest::priors`]
/// outside its bounds is `NaN`. An optimizer searches a parameter between its own bounds, so
/// no point of a fit reaches that difference.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CorrelationRequest {
    /// The positions of the parameters in the parameters of the fit, `k` of them, every one
    /// of them once.
    pub parameters: Vec<usize>,
    /// Whether the score of a prior is the one of the logarithm of the value, i.e. whether
    /// the prior is log-normal; one flag per parameter.
    pub log: Vec<bool>,
    /// The mean of the value of every prior, or of its logarithm.
    pub location: Vec<f64>,
    /// Its standard deviation, which is positive.
    pub scale: Vec<f64>,
    /// The inverse of the lower Cholesky factor of the correlation, `k` rows of `k` values.
    pub inverse: Vec<Vec<f64>>,
    /// The offset `c` of the row `sqrt(c + 2 ln(x))` of every logarithmic prior, in the order
    /// of the logarithmic priors.
    pub offsets: Vec<f64>,
    /// The smallest value of every parameter, its lower bound, which is positive for a
    /// logarithmic prior; checked and no term of the rows, see the block.
    pub lower: Vec<f64>,
    /// Its largest value, its upper bound; checked and no term of the rows as well.
    pub upper: Vec<f64>,
}

/// What to ask of the optimum of a fit: how well its data determines it.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Identifiability {
    /// The ids of the parameters to profile, in the order of the profiles; every parameter of
    /// the fit when it is empty.
    pub parameters: Vec<String>,
    /// What a profile walks, see [`Walk`].
    pub walk: Walk,
    /// The first step of the walk of every parameter of `parameters`, in its order and in the
    /// space that parameter is searched, which replaces [`Walk::step`] for it: a caller which
    /// knows the scale of a parameter, e.g. from the standard error of the Fisher information
    /// of the optimum, starts its walk there instead of at one step for every parameter.
    /// Empty for the step of the walk for every one of them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<f64>,
    /// Whether the profiles are walked, which is a fit per point of every one of them.
    pub profiles: bool,
    /// Whether the Fisher information of the optimum is computed, which is one jacobian.
    pub fisher: bool,
    /// The optimizer of the points of a profile, which fit the other parameters while one is
    /// held at a value; the optimizer of the fit itself when it is absent. A caller which
    /// profiles an optimum it already has runs the fit of `max_iterations: 0`, whose answer
    /// is the start it was given, and gives the points an optimizer of their own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub optimizer: Option<Settings>,
}

impl Default for Identifiability {
    fn default() -> Identifiability {
        Identifiability {
            parameters: Vec::new(),
            walk: Walk::default(),
            steps: Vec::new(),
            profiles: true,
            fisher: true,
            optimizer: None,
        }
    }
}

/// A parameter of a fit.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ParameterRequest {
    /// The id of the entity the parameter sets, a selection of the model.
    pub id: String,
    /// The value the fit starts from, on the linear scale.
    #[serde(with = "numbers::one")]
    pub start: f64,
    /// The smallest value, `-inf` for a parameter which is not bounded below (which a host
    /// of the library writes, JSON has no infinity), see [`crate::Parameter::lower`].
    #[serde(with = "numbers::one")]
    pub lower: f64,
    /// The largest value, `inf` for a parameter which is not bounded above.
    #[serde(with = "numbers::one")]
    pub upper: f64,
    /// The scale an optimizer searches the parameter on; the value itself when it is absent.
    #[serde(default)]
    pub scale: Scale,
}

/// A condition of a fit: what to simulate, under an id its curves read.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ConditionRequest {
    /// The id of the condition, which the curves of the fit read it by.
    pub id: String,
    /// The simulation of the condition, a request of `simulation/1` whose output is the times
    /// of the data of its curves.
    pub request: SimulationRequest,
    /// The id of the model the condition simulates, one of the models of the fit.
    ///
    /// A fit of one model needs none, and every request written before 0.22.0 has none: the
    /// condition simulates that model. A fit of several models names the model of every
    /// condition, since nothing else says which one it simulates, e.g. the male and the
    /// female body of a model whose data is the data of both.
    ///
    /// Absent, which is the request every release before 0.22.0 reads, there is one model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The values of the condition which follow the parameters of the fit, each a linear form
    /// over them which is evaluated before every simulation and set on its target.
    ///
    /// A value of a request of `simulation/1` is a number, so a condition whose value is a
    /// parameter the fit estimates, e.g. the initial amount of a species which a PEtab
    /// condition assigns an estimated parameter, could not be a condition of a fit: a number
    /// folded when the request was built would hold that value at the start of the fit while
    /// the optimizer moves the parameter. Such a value is given here instead, and the fit
    /// sets it on its target as a pre-initialization of the condition, with the values the
    /// optimizer is at.
    ///
    /// Absent, which is the request every release before 0.17.0 reads, there are none.
    #[serde(default)]
    pub derived: Option<Vec<DerivedRequest>>,
    /// The parameters of the fit whose targets the condition holds at a value of its own.
    ///
    /// The engine sets the target of every parameter to the value the optimizer is at, over
    /// the values of the request of a condition. A condition whose own value of such a target
    /// wins, e.g. the point of a scan whose dimension sets the target of a parameter of the
    /// fit before the simulation, pins the parameter: its target takes the value of the pin
    /// in this condition, the parameter has no effect on the condition and its column of the
    /// jacobian of the curves of the condition is zero. A derived value of the condition
    /// reads the value of the parameter and not the pin.
    ///
    /// Absent, which is every request written before the field existed, there are none. A
    /// release before 0.35.0 does not deny the field and would set the parameter over the value
    /// of the condition, so a host sends it only to a build which names `"condition.pinned"`
    /// in [`crate::FIELDS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned: Option<Vec<PinnedRequest>>,
    /// The targets of the condition whose values a function of the host derives from the
    /// parameters of the fit before every simulation, e.g. the outputs of a neural network
    /// which set parameters and initial values of the model (the hybridizations of sbmlsim).
    ///
    /// The fit asks the host for their values at the values the optimizer is at (a function of
    /// the host natively, [`crate::Problem::with_derive`]) and sets them on their targets before
    /// the initialization, after the values of the parameters and the derived values of the
    /// condition. The values are the host's, so the jacobian of such a fit is the one of the
    /// finite differences and a request of the sensitivities is refused.
    ///
    /// Absent, which is every request written before the field existed, there are none. A
    /// release before 0.48.0 does not deny the field and would simulate the condition without
    /// them, so a host sends it only to a build which names `"condition.derive"` in
    /// [`crate::FIELDS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub derive: Option<Vec<String>>,
}

/// A parameter of a fit whose target a condition holds at a value of its own, see
/// [`ConditionRequest::pinned`].
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PinnedRequest {
    /// The position of the parameter in the parameters of the fit.
    pub parameter: usize,
    /// The value its target holds in the condition, on the linear scale.
    #[serde(with = "numbers::one")]
    pub value: f64,
}

/// A value of a condition which follows the parameters of a fit, `constant + Σ factor * p`,
/// or an expression of them.
///
/// The form is linear by its shape, so a jacobian of the sensitivities carries it exactly, by
/// the chain rule over its terms, see [`crate::Derived`]; an expression carries it by the
/// chain rule over its derivatives (forward mode).
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct DerivedRequest {
    /// The entity of the model the value is set on, a settable selection, which must be no
    /// parameter of the fit and no other derived value of the same condition.
    pub target: String,
    /// The constant term of the linear form, `0` when it is absent.
    #[serde(default, with = "numbers::one")]
    pub constant: f64,
    /// The terms over the parameters of the fit, which may be empty for a constant value.
    #[serde(default)]
    pub terms: Vec<TermRequest>,
    /// A value which is no linear form of the parameters, e.g. the product `ke * ke` of a
    /// pre-initialization: an expression whose [`crate::Expression::Argument`] `k` is the value
    /// of the parameter `k` of the fit on the linear scale, evaluated with its operations as
    /// written at the values the optimizer is at and added to the linear form; the value is the
    /// expression alone when the linear form has no term and the constant zero.
    ///
    /// Absent, there is none. A release before the field does not deny it and would set the
    /// linear form alone, so a host sends it only to a build which names
    /// `"derived.expression"` in [`crate::FIELDS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expression: Option<crate::Expression>,
}

/// One term of a linear form of a derived value, the parameter it reads and its factor.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct TermRequest {
    /// The position of the parameter in the parameters of the fit.
    pub parameter: usize,
    /// What the value of that parameter is multiplied by.
    #[serde(with = "numbers::one")]
    pub factor: f64,
}

/// A curve of data of a fit.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CurveRequest {
    /// The id of the curve, which the answer names it by.
    #[serde(default)]
    pub id: Option<String>,
    /// The id of the condition the curve is read from; none for a curve over a
    /// [`CurveRequest::dimension`], which reads the conditions of its points.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub condition: String,
    /// The column of the simulation of that condition the curve is read from.
    pub column: String,
    /// The times of the measurements, which have to be output times of the condition; for a
    /// curve of a [`CurveRequest::reduction`], the times its column is interpolated at
    /// ([`Reduction::At`]) and none for every other kind, which is what an absent field is.
    #[serde(default, with = "numbers::many")]
    pub times: Vec<f64>,
    /// The measurements, one per time.
    #[serde(with = "numbers::many")]
    pub values: Vec<f64>,
    /// The standard deviation of every measurement, which its residual is divided by; the
    /// scale of the noise of a measurement for a curve whose `likelihood` is one of the
    /// Laplace kinds, whose standard deviation is `sqrt(2)` times it.
    /// Every value is positive; a positive infinity is allowed and means the point carries
    /// no information: it stays in the residual vector and contributes nothing (its
    /// residuals are zero and its rows of the jacobian are zeros, both rows of a curve
    /// of a likelihood; the residual of least squares is `0.0`, the data row of a likelihood
    /// a zero of the sign of the difference, `-0.0` where the prediction is below the
    /// measurement). Zero, a negative value and `NaN` are refused.
    #[serde(default, with = "numbers::optional")]
    pub noise: Option<Vec<f64>>,
    /// The weight of the curve, which multiplies its residuals; one when it is absent.
    #[serde(default = "one", with = "numbers::one")]
    pub weight: f64,
    /// Whether the residuals of the curve are negated, `(value - simulated) / noise *
    /// weight`; false when it is absent. sbmlsim's normalized residual divides the
    /// difference by the mean of the data, `(simulated - value) / mean * sqrt(w)`: for data
    /// of a negative mean, e.g. a change from a baseline, its noise is the positive
    /// `|mean| / sqrt(w)` and the curve negated, so its residuals and the rows of its
    /// jacobian are sbmlsim's by sign and value. Only a curve of least squares is negated.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub negated: bool,
    /// Whether a measurement reads the state after a change of its condition rather than
    /// the one before it, one flag per time in their order.
    ///
    /// The output of a condition has two rows at the time of a change after its start, the
    /// state before the change and the state after it. A measurement reads the first of
    /// them, the state before the change, and one whose flag is true reads the last row of
    /// its time, the state after it and after every event the change fired. Every
    /// measurement reads the state before a change when the field is absent, which is the
    /// behaviour of the releases before 0.16.0.
    #[serde(default)]
    pub after_change: Option<Vec<bool>>,
    /// The noise distribution of the measurements of the curve, which makes its residuals the
    /// ones of a likelihood.
    ///
    /// A curve with a likelihood has **twice** its measurements as residuals: the residual of
    /// every measurement and then, in the same order, the residual of the scale of its noise,
    /// so that half the sum of their squares is the negative log-likelihood of the curve up
    /// to `0.5 * LIKELIHOOD_OFFSET` per measurement, a constant of the data which the host
    /// subtracts (a measurement of a log kind carries `(-2 value).max(0)` more of it). A
    /// curve without one is the weighted least squares of [`CurveRequest::noise`], one
    /// residual per measurement, which no field of this block changes.
    ///
    /// The log kinds mean that the column of the curve and its values are logarithms: the
    /// engine transforms nothing, a host which fits data of a geometric standard deviation
    /// selects a column which is a logarithm and gives the logarithms of its measurements,
    /// and the density of such a kind carries the measurement itself.
    ///
    /// The noise of a measurement is the `noise` of the curve or the `noise_column` of this
    /// block, its standard deviation for a normal kind and the scale of its distribution for
    /// a Laplace one; a curve which carries both, and one which carries neither, is refused.
    ///
    /// Absent, which is every request written before the block existed, there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub likelihood: Option<LikelihoodRequest>,
    /// The reduction of the column the measurements are compared with, a value of the whole
    /// column over the time of the simulation: its largest or its smallest value, its mean
    /// over the time, its value interpolated at the times of the curve, or a parameter of the
    /// non-compartmental analysis of pkpdutils, see [`Reduction`]. A curve of a reduction
    /// carries no `after_change` and no `noise_column`, which are values at a row, and its
    /// condition may output the steps of the integrator when every curve of it is one.
    ///
    /// Absent, which is every request written before 0.32.0, the curve reads the column at
    /// the row of every measurement. A release before 0.32.0 does not deny the field and
    /// would read the column at the rows of the times of the curve, so a host gates it on the
    /// version of the engine it speaks to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reduction: Option<Reduction>,
    /// The points of a dimension of a scan the curve interpolates over, every one of them a
    /// condition, and the x of every measurement on that dimension, see
    /// [`crate::Dimension`]. A measurement between two points is compared with the line
    /// between what the curve reads in their two conditions at its x, the interpolation of
    /// `numpy.interp`, and one at a point with what it reads in the condition of that point;
    /// what the curve reads in a condition is its column at the row of the time of the
    /// measurement or its reduction, as for a curve of that condition alone. A curve over a
    /// dimension names no `condition` and carries no `noise_column`, which is a value of one
    /// condition.
    ///
    /// Absent, which is every request written before the field existed, the curve reads its
    /// `condition`. A release before 0.35.0 requires the `condition` of a curve and refuses
    /// such a request; a host sends it to a build which names `"curve.dimension"` in
    /// [`crate::FIELDS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dimension: Option<DimensionRequest>,
    /// Whether the residuals of the curve are the ones to its baseline: the prediction of the
    /// first measurement is subtracted from the prediction of every measurement, so the curve
    /// compares the change of its column since its first measurement with measurements which
    /// the host shifted by their first one, sbmlsim's residuals `absolute_to_baseline` and
    /// `normalized_to_baseline` (`f - f[0]`). The jacobian is the one of the difference.
    /// A curve of a likelihood, whose noise model is the one of the measurement and not of a
    /// difference, and a curve over a dimension carry none.
    ///
    /// `false`, which is what an absent field is, is every request written before the field
    /// existed; a release before it does not deny the field and would compare the column
    /// itself, so a host sends it only to a build which names `"curve.baseline"` in
    /// [`crate::FIELDS`].
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub baseline: bool,
    /// The times of the simulation of the condition (without the `time_shift` of the
    /// reduction) whose rows the reduction of the curve skips: the rows
    /// of the changes a host added to the output times of a condition for its timecourses,
    /// which a value per simulation of its plan is not computed over (sbmlsim's values per
    /// simulation of a group which keeps its explicit output times, a run of which has no row
    /// at a change between them). A time is matched by its bits against the time of a row of
    /// the table of the condition, and a time of no row is refused. `max`, `min`, `mean`, `at`
    /// (which interpolates over the kept rows) and a `PK` analysis of fixed doses read it; a
    /// curve of no reduction, of a `PK` analysis of the doses of a column, of a formula (whose
    /// arguments carry their own) or of the host is refused with one.
    ///
    /// Empty, which is what an absent field is, the reduction reads every row. A release
    /// before it does not deny the field and would reduce every row, so a host sends it only
    /// to a build which names `"reduction.skip"` in [`crate::FIELDS`].
    #[serde(default, skip_serializing_if = "Vec::is_empty", with = "numbers::many")]
    pub skip: Vec<f64>,
}

/// The points of a dimension of a scan a curve interpolates over, see
/// [`CurveRequest::dimension`].
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct DimensionRequest {
    /// The ids of the conditions of the points, in the order of their values; at least two,
    /// every one of them once.
    pub conditions: Vec<String>,
    /// The value of the dimension at every point, finite and strictly increasing.
    #[serde(with = "numbers::many")]
    pub values: Vec<f64>,
    /// The value of the dimension of every measurement of the curve, between the first and
    /// the last of `values`.
    #[serde(with = "numbers::many")]
    pub x: Vec<f64>,
    /// The reduction of the curve in the condition of every point, one per point, in place of
    /// the `reduction` of the curve, which a curve that carries them carries none of: the
    /// reduction of a point which is not the one of every other point, e.g. the analysis of
    /// a parameter of the non-compartmental analysis whose batch carries the dose of the
    /// point. Empty, which is what an absent field is, every point reads the `reduction` of
    /// the curve, or its column at the rows of its times.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reductions: Vec<Reduction>,
}

/// The noise distribution of the measurements of a curve, see [`CurveRequest::likelihood`].
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct LikelihoodRequest {
    /// The distribution of the noise of every measurement of the curve: `"normal"`,
    /// `"log-normal"`, `"laplace"` or `"log-laplace"`.
    pub distribution: NoiseKind,
    /// The column of the simulation of the condition which is the noise of a measurement,
    /// read in the row of that measurement, e.g. a parameter of the fit itself or an
    /// assignment rule of the model over it, which is the noise a fit moves. It is the
    /// standard deviation of the measurement for the `normal` and `log-normal` kinds and the
    /// scale of its distribution for the `laplace` and `log-laplace` kinds, whose standard
    /// deviation is `sqrt(2)` times it, as the `noise` of the curve is.
    ///
    /// The `noise` of the curve when it is absent, and a curve which carries the two together
    /// is refused. The condition has to select the column, as it selects the one of the
    /// curve. The value there is positive: an infinity is a measurement which carries no
    /// information, both of whose rows are zero as a `noise` of an infinity makes them, and
    /// zero, a negative value and `NaN` are no noise of a measurement
    /// ([`crate::FAILED_RESIDUAL`] for both of its rows, which is what a failed integration
    /// gives the rows of a curve; the point fails, the fit goes on).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub noise_column: Option<String>,
}
