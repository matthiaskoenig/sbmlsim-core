//! The inputs of the builders: plain structs read from JSON, the shapes the hosts already give.
//!
//! The fit of a PEtab problem (`PetabProblem.fit` of JavaScript, the fit of `FitProblem` of
//! python) is a [`Fit`]: its `runs`, each with `objective`, `cost`, `offset`, `status`,
//! `iterations`, `x` and the `trace` of its costs. The evaluation at a point is an
//! [`Evaluation`]: what `PetabProblem.evaluate(x)` gives (`simulated`, `sigma`) together with
//! the rows of the measurement table, keyed by the column names of PEtab (`observableId`,
//! `experimentId`, `time`, `measurement`). Every other field of these objects is ignored, so a host passes them
//! as they are.
//!
//! A number may be `null` (JSON has no `NaN` and no infinity: a non-finite value is written
//! `null` by `JSON.stringify` and by the python package), which is read as NaN, or a string of a
//! number (the cells of a table read from TSV, `inf` the time of a steady state).

use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize};

/// A number of JSON, `null` (NaN) or the text of a number.
#[derive(Deserialize)]
#[serde(untagged)]
enum Number {
    Value(f64),
    Text(String),
    Null(()),
}

impl Number {
    fn value<E: de::Error>(self) -> Result<f64, E> {
        match self {
            Number::Value(v) => Ok(v),
            Number::Null(()) => Ok(f64::NAN),
            Number::Text(t) => {
                parse_number(&t).ok_or_else(|| E::custom(format!("`{t}` is no number")))
            }
        }
    }
}

/// The number of a text: a decimal number, `inf`, `-inf`, `nan` (in any case) or an empty text
/// (NaN, an empty cell).
fn parse_number(text: &str) -> Option<f64> {
    let text = text.trim();
    if text.is_empty() {
        return Some(f64::NAN);
    }
    text.parse::<f64>().ok()
}

/// Reads a number, see the module.
pub(crate) fn number<'de, D: Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
    Number::deserialize(d)?.value()
}

/// Reads an array of numbers, see the module.
pub(crate) fn numbers<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<f64>, D::Error> {
    Vec::<Number>::deserialize(d)?
        .into_iter()
        .map(Number::value)
        .collect()
}

/// Reads an optional array of numbers, `null` for none.
pub(crate) fn optional_numbers<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<Vec<f64>>, D::Error> {
    Option::<Vec<Number>>::deserialize(d)?
        .map(|v| v.into_iter().map(Number::value).collect())
        .transpose()
}

/// Reads a matrix of numbers, a list of its rows.
pub(crate) fn rows<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Vec<f64>>, D::Error> {
    Vec::<Vec<Number>>::deserialize(d)?
        .into_iter()
        .map(|row| row.into_iter().map(Number::value).collect())
        .collect()
}

fn nan() -> f64 {
    f64::NAN
}

/// The statuses of a run whose optimizer converged (`FIT_CONVERGED` of the python package,
/// `CONVERGED` of `sbmlsim-fit`): the trust region at a tolerance, a differential evolution
/// whose population converged, and the convergences of the optimizers of basin.
pub const CONVERGED: [&str; 14] = [
    "SolverConverged",
    "RelativeCostTolerance",
    "RelativeParamTolerance",
    "RelativeCostAndParamTolerance",
    "PopulationConverged",
    "GradientTolerance",
    "RelativeGradientTolerance",
    "ProjectedGradientTolerance",
    "ParamTolerance",
    "CostTolerance",
    "SimplexTolerance",
    "CmaEsTolerance",
    "RhoTolerance",
    "MeshTolerance",
];

/// A fit of several starts: the result of `PetabProblem.fit`, whose other fields are ignored.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct Fit {
    /// Every start, in the order of the starts.
    pub runs: Vec<Run>,
    /// The title of the figure, a default one without; an empty one for none.
    #[serde(default)]
    pub title: Option<String>,
}

/// One start of a fit.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Run {
    /// The final objective (the negative log posterior of a PEtab problem); `null` for a start
    /// which failed.
    #[serde(default = "nan", deserialize_with = "number")]
    pub objective: f64,
    /// The final cost of the least squares; `null` or absent for none.
    #[serde(default = "nan", deserialize_with = "number")]
    pub cost: f64,
    /// The cost less the objective (`offset` of a run of `PetabProblem.fit`: the constant terms
    /// of the likelihood, which the optimizer leaves out), with which the trace of the costs is
    /// one of the objective; `null` or absent for none.
    #[serde(default = "nan", deserialize_with = "number")]
    pub offset: f64,
    /// The status of the optimizer, one of [`CONVERGED`] for a run which converged.
    #[serde(default)]
    pub status: Option<String>,
    /// The iterations of the optimizer.
    #[serde(default)]
    pub iterations: Option<u64>,
    /// The final point, the values of the estimated parameters.
    #[serde(default, deserialize_with = "numbers")]
    pub x: Vec<f64>,
    /// The cost of every iteration, an array of numbers or of the steps of `onStep`
    /// (`{"cost": ...}`); absent for a run without one.
    #[serde(default)]
    pub trace: Option<Vec<TracePoint>>,
    /// Whether the run converged, which overrides its `status`.
    #[serde(default)]
    pub converged: Option<bool>,
}

/// A point of the trace of a run: its cost, or a step object with a `cost`.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(untagged)]
pub enum TracePoint {
    /// The cost of the iteration.
    Cost(#[serde(deserialize_with = "number")] f64),
    /// A step of the fit, of which the cost is read.
    Step {
        /// The cost of the step.
        #[serde(deserialize_with = "number")]
        cost: f64,
    },
}

impl TracePoint {
    /// The cost of the point, NaN for none.
    pub fn cost(&self) -> f64 {
        match self {
            TracePoint::Cost(c) | TracePoint::Step { cost: c } => *c,
        }
    }
}

/// How a run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The optimizer converged.
    Converged,
    /// The optimizer stopped without converging (at its iterations, its time, ...).
    Stopped,
    /// The run failed: an objective which is not finite.
    Failed,
}

impl Run {
    /// How the run ended: failed for an objective which is not finite (or the status `Failed`),
    /// converged for `converged` or a status of [`CONVERGED`], else stopped.
    pub fn outcome(&self) -> Outcome {
        if !self.objective.is_finite() || self.status.as_deref() == Some("Failed") {
            return Outcome::Failed;
        }
        let converged = self.converged.unwrap_or_else(|| {
            self.status
                .as_deref()
                .is_some_and(|s| CONVERGED.contains(&s))
        });
        if converged {
            Outcome::Converged
        } else {
            Outcome::Stopped
        }
    }

    /// The costs of the trace, empty without one.
    pub fn trace_costs(&self) -> Vec<f64> {
        self.trace
            .as_ref()
            .map(|t| t.iter().map(TracePoint::cost).collect())
            .unwrap_or_default()
    }
}

/// A row of the measurement table of PEtab, of which the builders read four columns.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Measurement {
    /// The observable.
    #[serde(rename = "observableId")]
    pub observable: String,
    /// The experiment; absent or empty for none.
    #[serde(rename = "experimentId", default)]
    pub experiment: Option<String>,
    /// The time, `inf` for a steady state.
    #[serde(default = "nan", deserialize_with = "number")]
    pub time: f64,
    /// The measured value.
    #[serde(deserialize_with = "number")]
    pub measurement: f64,
    /// The distribution of its noise (`normal`, `laplace`, `log-normal` or `log-laplace`),
    /// before the one of its observable in [`Evaluation::observables`]; absent or empty for
    /// that one.
    #[serde(rename = "noiseDistribution", alias = "noise_distribution", default)]
    pub noise_distribution: Option<String>,
}

/// A row of the observable table of PEtab, of which the builders read the distribution of the
/// noise.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Observable {
    /// The observable.
    #[serde(rename = "observableId")]
    pub observable: String,
    /// The distribution of its noise, `normal` when absent or empty.
    #[serde(rename = "noiseDistribution", alias = "noise_distribution", default)]
    pub noise_distribution: Option<String>,
}

/// The distribution of the noise of a measurement, the four of PEtab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Noise {
    /// `normal`, the default.
    #[default]
    Normal,
    /// `laplace`.
    Laplace,
    /// `log-normal`: the noise of the natural logarithm of the value is normal.
    LogNormal,
    /// `log-laplace`: the noise of the natural logarithm of the value is laplace.
    LogLaplace,
}

impl Noise {
    /// The distribution of a name of PEtab, `normal` for an empty one.
    ///
    /// # Errors
    ///
    /// Another name.
    pub fn from_name(name: &str) -> Result<Noise, String> {
        match name.trim() {
            "" | "normal" => Ok(Noise::Normal),
            "laplace" => Ok(Noise::Laplace),
            "log-normal" => Ok(Noise::LogNormal),
            "log-laplace" => Ok(Noise::LogLaplace),
            other => Err(format!(
                "the noise distribution `{other}` is none of normal, laplace, log-normal and \
                 log-laplace"
            )),
        }
    }

    /// Whether the noise is of the logarithm of the value, whose residual PEtab takes of the
    /// logarithms of the measurement and the simulation.
    pub fn logarithmic(self) -> bool {
        matches!(self, Noise::LogNormal | Noise::LogLaplace)
    }
}

/// What the panels of an evaluation are of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    /// A panel (or a row) per observable, coloured by experiment.
    #[default]
    Observable,
    /// A panel (or a row) per experiment, coloured by observable.
    Experiment,
}

/// Axes of the goodness-of-fit and Bland-Altman plots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AgreementScale {
    /// Logarithmic when all finite pairs in the panel are positive.
    #[default]
    Auto,
    /// Use the original measurement scale.
    Linear,
    /// Only show positive pairs, counting omissions in the panel.
    Log,
}

/// The evaluation of a problem at a point (the best fit): the measurements and what the model
/// gives for them.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct Evaluation {
    /// Scale of the agreement plots.
    #[serde(default)]
    pub agreement_scale: AgreementScale,
    /// Show central 95% observation intervals under the fitted noise model (default true).
    #[serde(default)]
    pub prediction_intervals: Option<bool>,
    /// The rows of the measurement table, in the order of `simulated`.
    pub measurements: Vec<Measurement>,
    /// The simulated value of every measurement (`evaluate(x).simulated`), NaN where a
    /// simulation failed.
    #[serde(deserialize_with = "numbers")]
    pub simulated: Vec<f64>,
    /// The normal standard deviation or Laplace scale of each measurement (`evaluate(x).sigma`); the
    /// residuals are weighted by it.
    #[serde(default, deserialize_with = "optional_numbers")]
    pub sigma: Option<Vec<f64>>,
    /// The rows of the observable table, for the distribution of the noise of every
    /// observable; a measurement of an observable without one has a normal noise, unless its
    /// row names one.
    #[serde(default)]
    pub observables: Option<Vec<Observable>>,
    /// The simulated curves of the observables over time, for the plot of the observables;
    /// without them the prediction at the measured times is drawn.
    #[serde(default)]
    pub curves: Option<Vec<Curve>>,
    /// What the panels are of, observables by default.
    #[serde(default)]
    pub by: Group,
    /// A logarithmic axis of the values in the plot of the observables.
    #[serde(default)]
    pub log: bool,
    /// The title of the figure, a default one without; an empty one for none.
    #[serde(default)]
    pub title: Option<String>,
    /// The label of the axis of the groups of `residual_boxplot` and of a `cost_bar` without
    /// measurements, `Observable` or `Experiment` (of `by`) without: the name of what the
    /// groups are where the observables of the measurements stand for groups of another kind,
    /// e.g. `Error group`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_label: Option<String>,
    /// The width of the figure in pixels where it is drawn at another width than its own:
    /// `cost_bar` places the share of every bar inside or right of it, and `residual_boxplot`
    /// rotates the labels of its groups, for that width. The builder's own width without.
    #[serde(
        default,
        deserialize_with = "optional_number",
        skip_serializing_if = "Option::is_none"
    )]
    pub width: Option<f64>,
}

/// The prediction bands of an ensemble over the measurements: the answer of the prediction of
/// an ensemble of a PEtab problem (`predict_ensemble`) with the rows of the measurement table.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct PredictionBands {
    /// The rows of the measurement table, drawn as the data; none without.
    #[serde(default)]
    pub measurements: Vec<Measurement>,
    /// The curves of the ensemble, each with the summary of its prediction and optionally of
    /// its observation.
    pub curves: Vec<BandCurve>,
    /// Whether the bands of the observation (the prediction with the noise of the
    /// measurements) are drawn; those of every curve which carries them without.
    #[serde(default)]
    pub observation: Option<bool>,
    /// What the panels are of, observables by default.
    #[serde(default)]
    pub by: Group,
    /// A logarithmic axis of the values.
    #[serde(default)]
    pub log: bool,
    /// The title of the figure, a default one without; an empty one for none.
    #[serde(default)]
    pub title: Option<String>,
}

/// The summary of the ensemble of an observable in an experiment over time.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct BandCurve {
    /// The observable.
    pub observable: String,
    /// The experiment; absent for none.
    #[serde(default)]
    pub experiment: Option<String>,
    /// The times.
    #[serde(deserialize_with = "numbers")]
    pub time: Vec<f64>,
    /// The summary of the predictions of the members.
    pub prediction: BandSummary,
    /// The summary of the observation, the predictions with the noise of the measurements.
    #[serde(default)]
    pub observation: Option<BandSummary>,
}

/// The median and the central bands of an ensemble at every time.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct BandSummary {
    /// The median.
    #[serde(deserialize_with = "numbers")]
    pub median: Vec<f64>,
    /// The bands of the levels.
    #[serde(default)]
    pub bands: Vec<BandLevel>,
}

/// The central band of a level.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct BandLevel {
    /// The level, e.g. `0.95`.
    #[serde(deserialize_with = "number")]
    pub level: f64,
    /// The lower quantile at every time.
    #[serde(deserialize_with = "numbers")]
    pub lower: Vec<f64>,
    /// The upper quantile at every time.
    #[serde(deserialize_with = "numbers")]
    pub upper: Vec<f64>,
}

/// A simulated curve of an observable in an experiment.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Curve {
    /// The observable.
    pub observable: String,
    /// The experiment; absent for none.
    #[serde(default)]
    pub experiment: Option<String>,
    /// The times.
    #[serde(deserialize_with = "numbers")]
    pub time: Vec<f64>,
    /// The simulated values.
    #[serde(deserialize_with = "numbers")]
    pub values: Vec<f64>,
    /// Optional noise scale evaluated on the same grid as the prediction.
    #[serde(default, deserialize_with = "optional_numbers")]
    pub sigma: Option<Vec<f64>>,
    /// Noise distribution of this prediction, otherwise inferred from the rows.
    #[serde(default)]
    pub distribution: Option<String>,
}

/// The scale a parameter is estimated on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scale {
    /// Linear.
    Lin,
    /// Natural logarithm.
    Log,
    /// Decimal logarithm.
    Log10,
}

impl Scale {
    /// The scale of a name: `lin`, `linear`, `log`, `ln` or `log10`.
    pub fn from_name(name: &str) -> Option<Scale> {
        match name.to_ascii_lowercase().as_str() {
            "lin" | "linear" => Some(Scale::Lin),
            "log" | "ln" => Some(Scale::Log),
            "log10" => Some(Scale::Log10),
            _ => None,
        }
    }

    /// The default scale of the bounds of a parameter, as `sbmlsim-petab` estimates it:
    /// `log10` for a positive lower and a finite upper bound, else linear.
    pub fn of_bounds(lower: f64, upper: f64) -> Scale {
        if lower > 0.0 && upper.is_finite() {
            Scale::Log10
        } else {
            Scale::Lin
        }
    }

    /// Whether the scale is logarithmic.
    pub fn is_log(self) -> bool {
        self != Scale::Lin
    }
}

/// The estimated parameters with their bounds, their nominal values and the best fit.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct Parameters {
    /// The ids of the estimated parameters (`problem.parameters`).
    pub parameters: Vec<String>,
    /// The lower bounds (`problem.lower`).
    #[serde(deserialize_with = "numbers")]
    pub lower: Vec<f64>,
    /// The upper bounds (`problem.upper`).
    #[serde(deserialize_with = "numbers")]
    pub upper: Vec<f64>,
    /// The nominal values (`problem.nominal`); absent for none.
    #[serde(default, deserialize_with = "optional_numbers")]
    pub nominal: Option<Vec<f64>>,
    /// The best fit (`fit.x`).
    #[serde(deserialize_with = "numbers")]
    pub x: Vec<f64>,
    /// The scale of every parameter, `lin`, `log` or `log10`; absent, the scale `sbmlsim-petab`
    /// estimates it on (see [`Scale::of_bounds`]).
    #[serde(default)]
    pub scales: Option<Vec<String>>,
    /// The runs of the fit (`fit.runs`), whose final points of the converged runs are drawn.
    #[serde(default)]
    pub runs: Option<Vec<Run>>,
    /// The title of the figure, a default one without; an empty one for none.
    #[serde(default)]
    pub title: Option<String>,
    /// The width of the figure in pixels where it is drawn at another width than its own: the
    /// value of every parameter right of its bounds ends inside the panel, and the label of
    /// the axis inside the figure, at that width. The builder's own width without.
    #[serde(
        default,
        deserialize_with = "optional_number",
        skip_serializing_if = "Option::is_none"
    )]
    pub width: Option<f64>,
}

/// The profile likelihoods of parameters at the best fit.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct Profiles {
    /// The objective below which a value is inside the confidence region: the minimum and half
    /// the quantile of the chi-square distribution of the level.
    #[serde(deserialize_with = "number")]
    pub threshold: f64,
    /// The minimal objective, the best fit; the lowest objective of the profiles without it.
    #[serde(default = "nan", deserialize_with = "number")]
    pub minimum: f64,
    /// The confidence level, e.g. `0.95`, for the title.
    #[serde(default)]
    pub level: Option<f64>,
    /// The profile of every parameter.
    pub profiles: Vec<Profile>,
    /// The panels per row, 3 by default.
    #[serde(default)]
    pub columns: Option<u32>,
    /// The title of the figure, a default one without; an empty one for none.
    #[serde(default)]
    pub title: Option<String>,
}

/// The profile of one parameter.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Profile {
    /// The id of the parameter.
    pub parameter: String,
    /// The values of the parameter along the profile.
    #[serde(deserialize_with = "numbers")]
    pub values: Vec<f64>,
    /// The objective at every value, the others optimized.
    #[serde(deserialize_with = "numbers")]
    pub objectives: Vec<f64>,
    /// Whether the optimization of every point converged; all of them without.
    #[serde(default)]
    pub converged: Option<Vec<bool>>,
    /// The value of the parameter at the best fit.
    #[serde(default = "nan", deserialize_with = "number")]
    pub value: f64,
    /// The objective at the best fit.
    #[serde(default = "nan", deserialize_with = "number")]
    pub objective: f64,
    /// The lower bound.
    #[serde(default = "nan", deserialize_with = "number")]
    pub lower: f64,
    /// The upper bound.
    #[serde(default = "nan", deserialize_with = "number")]
    pub upper: f64,
    /// The scale, `lin`, `log` or `log10`; absent, the one of the bounds.
    #[serde(default)]
    pub scale: Option<String>,
    /// The confidence interval, `[lower, upper]` with `null` for an open side.
    #[serde(default, deserialize_with = "optional_numbers")]
    pub interval: Option<Vec<f64>>,
    /// The identifiability: `identifiable`, `non_identifiable_lower`,
    /// `non_identifiable_upper`, `non_identifiable` or `structural`.
    #[serde(default)]
    pub identifiability: Option<String>,
    /// The unit of the parameter.
    #[serde(default)]
    pub unit: Option<String>,
}

/// The correlations of the estimated parameters.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct Correlation {
    /// The ids of the parameters, the rows and the columns.
    pub parameters: Vec<String>,
    /// The correlation matrix, a list of its rows; also read as `correlation`, so the Fisher
    /// information of a PEtab problem is an input as it is.
    #[serde(alias = "correlation", deserialize_with = "rows")]
    pub matrix: Vec<Vec<f64>>,
    /// The title of the figure, a default one without; an empty one for none.
    #[serde(default)]
    pub title: Option<String>,
}

/// The global sensitivity of outputs (the objective, observables) to the parameters: the indices
/// of Sobol or FAST, or the elementary effects of Morris.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct Sensitivity {
    /// The ids of the parameters.
    pub parameters: Vec<String>,
    /// The indices of every output, a panel each.
    pub outputs: Vec<SensitivityOutput>,
    /// The method, `sobol`, `fast` or `morris`: the indices of `morris` are its `mu_star` and
    /// `sigma`, those of the others `S1` and `ST`.
    #[serde(default)]
    pub method: Option<String>,
    /// The title of the figure, none without.
    #[serde(default)]
    pub title: Option<String>,
}

/// The indices of one output, the keys of `sobol_indices`, `fast_indices` and `morris_effects`.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SensitivityOutput {
    /// The name of the output.
    pub name: String,
    /// The first order indices, one per parameter.
    #[serde(rename = "S1", default, deserialize_with = "numbers")]
    pub first: Vec<f64>,
    /// The total order indices, one per parameter.
    #[serde(rename = "ST", default, deserialize_with = "numbers")]
    pub total: Vec<f64>,
    /// The bootstrap standard deviations of the first order indices.
    #[serde(
        rename = "S1_sd",
        alias = "S1Sd",
        default,
        deserialize_with = "optional_numbers"
    )]
    pub first_sd: Option<Vec<f64>>,
    /// The bootstrap standard deviations of the total order indices.
    #[serde(
        rename = "ST_sd",
        alias = "STSd",
        default,
        deserialize_with = "optional_numbers"
    )]
    pub total_sd: Option<Vec<f64>>,
    /// The half widths of the confidence intervals of the first order indices.
    #[serde(
        rename = "S1_conf",
        alias = "S1Conf",
        default,
        deserialize_with = "optional_numbers"
    )]
    pub first_conf: Option<Vec<f64>>,
    /// The half widths of the confidence intervals of the total order indices.
    #[serde(
        rename = "ST_conf",
        alias = "STConf",
        default,
        deserialize_with = "optional_numbers"
    )]
    pub total_conf: Option<Vec<f64>>,
    /// The means of the absolute elementary effects of Morris, one per parameter.
    #[serde(alias = "muStar", default, deserialize_with = "numbers")]
    pub mu_star: Vec<f64>,
    /// The standard deviations of the elementary effects of Morris, one per parameter.
    #[serde(default, deserialize_with = "numbers")]
    pub sigma: Vec<f64>,
    /// The half widths of the confidence intervals of `mu_star`.
    #[serde(alias = "muStarConf", default, deserialize_with = "optional_numbers")]
    pub mu_star_conf: Option<Vec<f64>>,
}

/// Reads an optional matrix of numbers, `null` for none.
fn optional_rows<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Vec<Vec<f64>>>, D::Error> {
    Option::<Vec<Vec<Number>>>::deserialize(d)?
        .map(|rows| {
            rows.into_iter()
                .map(|row| row.into_iter().map(Number::value).collect())
                .collect()
        })
        .transpose()
}

/// The samples of every chain, a matrix of a sample per row each.
type Blocks = Vec<Vec<Vec<f64>>>;

/// Reads an optional array of matrices of numbers, `null` for none.
fn optional_blocks<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Blocks>, D::Error> {
    Option::<Vec<Vec<Vec<Number>>>>::deserialize(d)?
        .map(|blocks| {
            blocks
                .into_iter()
                .map(|rows| {
                    rows.into_iter()
                        .map(|row| row.into_iter().map(Number::value).collect())
                        .collect()
                })
                .collect()
        })
        .transpose()
}

/// Reads an optional number, `null` for none.
fn optional_number<'de, D: Deserializer<'de>>(d: D) -> Result<Option<f64>, D::Error> {
    Option::<Number>::deserialize(d)?
        .map(Number::value)
        .transpose()
}

/// A chain of a sampling as Rust and JavaScript give it.
#[derive(Debug, Clone, Deserialize)]
struct RawChain {
    #[serde(deserialize_with = "rows")]
    x: Vec<Vec<f64>>,
    #[serde(default, alias = "logPosterior", deserialize_with = "optional_numbers")]
    log_posterior: Option<Vec<f64>>,
    #[serde(default, deserialize_with = "optional_number")]
    beta: Option<f64>,
}

/// The diagnostics of a sampling, of which the plots read the burn-in.
#[derive(Debug, Clone, Default, Deserialize)]
struct RawDiagnostics {
    #[serde(default, alias = "burnIn")]
    burn_in: Option<usize>,
}

/// The answer of a sampling in any of its forms, see [`Samples`].
#[derive(Debug, Clone, Deserialize)]
struct RawSamples {
    parameters: Vec<String>,
    #[serde(default)]
    scales: Option<Vec<String>>,
    #[serde(default)]
    chains: Option<Vec<RawChain>>,
    #[serde(default, deserialize_with = "optional_blocks")]
    x: Option<Blocks>,
    #[serde(default, alias = "logPosterior", deserialize_with = "optional_rows")]
    log_posterior: Option<Vec<Vec<f64>>>,
    #[serde(default, deserialize_with = "optional_numbers")]
    betas: Option<Vec<f64>>,
    #[serde(default)]
    diagnostics: Option<RawDiagnostics>,
    #[serde(default, alias = "burnIn")]
    burn_in: Option<usize>,
    #[serde(default)]
    show: Option<Vec<String>>,
    #[serde(default, deserialize_with = "optional_numbers")]
    best: Option<Vec<f64>>,
    #[serde(
        rename = "true",
        alias = "truth",
        default,
        deserialize_with = "optional_numbers"
    )]
    truth: Option<Vec<f64>>,
    #[serde(default)]
    bins: Option<usize>,
    #[serde(default, alias = "maxPoints")]
    max_points: Option<usize>,
    #[serde(default)]
    kind: Option<PairsKind>,
    #[serde(default)]
    columns: Option<u32>,
    #[serde(default)]
    title: Option<String>,
}

/// A chain of the posterior: its samples in the space of the sampling and their log posterior.
#[derive(Debug, Clone)]
pub struct SampleChain {
    /// The samples, a row of the parameters per sample, the start first.
    pub x: Vec<Vec<f64>>,
    /// The unnormalized log posterior of every sample, empty where the input has none.
    pub log_posterior: Vec<f64>,
}

/// What the panels of `pairs` below the diagonal draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PairsKind {
    /// The samples as points.
    #[default]
    Scatter,
    /// The samples as a histogram of two dimensions, a heat map of their counts.
    Histogram,
}

/// The samples of the posterior of a sampling (`sample/1`), the input of `chains`, `marginals`
/// and `pairs`: the answer of `sample` as it is, in each of its forms, the one of Rust and of
/// the command line (`chains`, each with `x` and `log_posterior`, and `diagnostics`), of
/// JavaScript (the same in camel case) and of python (`x` of the shape `(chains, samples,
/// parameters)`, `log_posterior` and `betas`). The chains of a temperature above one (a
/// `beta` below one, of a parallel tempering) are no samples of the posterior and left out.
#[derive(Debug, Clone)]
pub struct Samples {
    /// The ids of the parameters, the columns of a sample.
    pub parameters: Vec<String>,
    /// The scale of every parameter in the space of the sampling, the space of the samples.
    pub scales: Vec<Scale>,
    /// The chains of the posterior.
    pub chains: Vec<SampleChain>,
    /// The samples of every chain before it are left out of the marginals and the pairs: the
    /// `burn_in` of the input, else the one of its `diagnostics`, else 0.
    pub burn_in: usize,
    /// The indices of the parameters to draw, in their order: the ids of `show`, every
    /// parameter without.
    pub shown: Vec<usize>,
    /// The best values of the parameters (e.g. the `x` of a fit), in the units of the model.
    pub best: Option<Vec<f64>>,
    /// The true values of the parameters (of synthetic data), in the units of the model, the
    /// field `true` (or `truth`).
    pub truth: Option<Vec<f64>>,
    /// The bins of a histogram, 30 by default.
    pub bins: Option<usize>,
    /// The most samples a chain of `chains` and a panel of `pairs` draws, by a stride.
    pub max_points: Option<usize>,
    /// What the panels below the diagonal of `pairs` draw.
    pub kind: PairsKind,
    /// The panels per row of `marginals`, 3 by default.
    pub columns: Option<u32>,
    /// The title of the figure, a default one without; an empty one for none.
    pub title: Option<String>,
}

impl<'de> Deserialize<'de> for Samples {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Samples, D::Error> {
        Samples::of(RawSamples::deserialize(d)?).map_err(de::Error::custom)
    }
}

impl Samples {
    fn of(raw: RawSamples) -> Result<Samples, String> {
        let d = raw.parameters.len();
        let scales = match &raw.scales {
            Some(names) => {
                if names.len() != d {
                    return Err(format!("{d} parameters and {} scales", names.len()));
                }
                names
                    .iter()
                    .map(|name| {
                        Scale::from_name(name).ok_or_else(|| {
                            format!("the scale '{name}' is none of lin, log and log10")
                        })
                    })
                    .collect::<Result<Vec<_>, _>>()?
            }
            None => vec![Scale::Lin; d],
        };
        // every chain with its inverse temperature, of either form
        let all: Vec<(SampleChain, f64)> = match (raw.chains, raw.x) {
            (Some(chains), _) => chains
                .into_iter()
                .map(|chain| {
                    (
                        SampleChain {
                            x: chain.x,
                            log_posterior: chain.log_posterior.unwrap_or_default(),
                        },
                        chain.beta.unwrap_or(1.0),
                    )
                })
                .collect(),
            (None, Some(x)) => {
                let posteriors = raw.log_posterior.unwrap_or_default();
                let betas = raw.betas.unwrap_or_default();
                x.into_iter()
                    .enumerate()
                    .map(|(k, x)| {
                        (
                            SampleChain {
                                x,
                                log_posterior: posteriors.get(k).cloned().unwrap_or_default(),
                            },
                            betas.get(k).copied().unwrap_or(1.0),
                        )
                    })
                    .collect()
            }
            (None, None) => return Err("the samples have no chains and no x".to_owned()),
        };
        let chains: Vec<SampleChain> = all
            .into_iter()
            .filter(|(_, beta)| *beta == 1.0 || beta.is_nan())
            .map(|(chain, _)| chain)
            .collect();
        for (k, chain) in chains.iter().enumerate() {
            if let Some(row) = chain.x.iter().find(|row| row.len() != d) {
                return Err(format!(
                    "{d} parameters and a sample of {} values in the chain {k}",
                    row.len()
                ));
            }
            if !chain.log_posterior.is_empty() && chain.log_posterior.len() != chain.x.len() {
                return Err(format!(
                    "the chain {k} has {} samples and {} log posteriors",
                    chain.x.len(),
                    chain.log_posterior.len()
                ));
            }
        }
        let burn_in = raw
            .burn_in
            .or(raw.diagnostics.and_then(|diagnostics| diagnostics.burn_in))
            .unwrap_or(0);
        let shown = match raw.show {
            Some(ids) => ids
                .iter()
                .map(|id| {
                    raw.parameters
                        .iter()
                        .position(|p| p == id)
                        .ok_or_else(|| format!("show names {id}, which is no parameter"))
                })
                .collect::<Result<Vec<_>, _>>()?,
            None => (0..d).collect(),
        };
        for (name, values) in [("best", &raw.best), ("true", &raw.truth)] {
            if let Some(values) = values
                && values.len() != d
            {
                return Err(format!(
                    "{d} parameters and {} values of {name}",
                    values.len()
                ));
            }
        }
        if raw.bins == Some(0) {
            return Err("a histogram has at least one bin".to_owned());
        }
        if raw.max_points == Some(0) {
            return Err("max_points is at least one".to_owned());
        }
        Ok(Samples {
            parameters: raw.parameters,
            scales,
            chains,
            burn_in,
            shown,
            best: raw.best,
            truth: raw.truth,
            bins: raw.bins,
            max_points: raw.max_points,
            kind: raw.kind.unwrap_or_default(),
            columns: raw.columns,
            title: raw.title,
        })
    }
}
