//! The document `fitproblem/1`: the declarative description of an initialized optimization
//! problem of sbmlsim, what `OptimizationProblem.initialize` resolved from the definition of a
//! fit (`sbmlsim.fit.problem_contract.fit_problem`). The fields are the ones of the contract,
//! in its order (`testdata/fit/README.md`); an unknown field is refused, so a document of a
//! later contract is not read as one of this one.

use sbmlsim_fit::numbers;
use sbmlsim_scan::{Ordered, ScanRequest};
use serde::{Deserialize, Serialize};

/// The contract of the document.
pub const FITPROBLEM_CONTRACT: &str = "fitproblem/1";

/// A document `fitproblem/1`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FitProblem {
    /// The contract, [`FITPROBLEM_CONTRACT`].
    pub contract: String,
    /// The id of the problem.
    pub id: String,
    /// The settings the problem was initialized with.
    pub settings: Settings,
    /// The id of every model, in the order of their first mapping; the host gives the models
    /// by these ids.
    pub models: Vec<String>,
    /// The parameters of the fit, in the order of the parameter vector.
    pub parameters: Vec<Parameter>,
    /// The values the problem keeps fixed, folded into the groups already.
    pub fixed_values: Ordered<f64>,
    /// The correlation of the normal scores of the priors.
    pub prior_correlation: Option<Covariance>,
    /// The simulation groups.
    pub groups: Vec<Group>,
    /// The evaluated fit mappings, in the order of the residuals.
    pub mappings: Vec<Mapping>,
    /// The units the document names which the registry defines and pint has not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub units: Option<Ordered<String>>,
}

/// The residuals of a fit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Residual {
    /// The difference of the simulation and the data.
    Absolute,
    /// The difference over the mean of the data.
    Normalized,
    /// The difference of the differences to the first point.
    AbsoluteToBaseline,
    /// The same over the mean of the data.
    NormalizedToBaseline,
}

/// The loss function of the residuals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Loss {
    /// The residuals as they are.
    Linear,
    /// `soft_l1`.
    SoftL1,
    /// `cauchy`.
    Cauchy,
    /// `arctan`.
    Arctan,
}

/// When a measurement at a change is compared with the state before the change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DataAtChange {
    /// The state before, but the first points of a curve.
    Before,
    /// The state after.
    After,
}

/// The default scale of the parameters of a fit, sbmlsim's `ParameterScaleType` by its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum ParameterScale {
    /// The parameters themselves.
    Linear,
    /// Their natural logarithm.
    Log,
    /// Their decimal logarithm.
    Log10,
}

impl ParameterScale {
    /// The name of the scale, sbmlsim's `ParameterScaleType.name`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            ParameterScale::Linear => "LINEAR",
            ParameterScale::Log => "LOG",
            ParameterScale::Log10 => "LOG10",
        }
    }
}

/// What a fit minimizes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Objective {
    /// The weighted least squares.
    LeastSquares,
    /// The negative log-likelihood of the noise models.
    Likelihood,
    /// The negative log posterior, the likelihood and the priors.
    Posterior,
}

/// The settings of a problem, `FitSettings.to_dict()`. Since 0.59.0 without
/// `variable_step_size`, which nothing read (the output of a simulation is the one of its plan)
/// and which is refused as an unknown field.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// The residuals.
    pub residual: Residual,
    /// The default scale of a parameter, `LINEAR`, `LOG` or `LOG10`; another name is refused
    /// when the document is read.
    pub parameter_scale: ParameterScale,
    /// The loss function.
    pub loss_function: Loss,
    /// The weighting of the curves, `MAPPING`, `POINTS`.
    pub weighting_curves: Vec<String>,
    /// The weighting of the points, `NO_WEIGHTING`, `ERROR_WEIGHTING`.
    pub weighting_points: String,
    /// The relative tolerance of the integrator.
    pub relative_tolerance: f64,
    /// The absolute tolerance, `AbsoluteTolerance.to_dict()`.
    pub absolute_tolerance: serde_json::Value,
    /// The initial step of the integrator.
    pub initial_time_step: f64,
    /// The state a measurement at a change reads.
    pub data_at_change: DataAtChange,
    /// What the fit minimizes.
    pub objective: Objective,
}

/// A parameter of the fit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Parameter {
    /// The id.
    pub id: String,
    /// The entity it writes.
    pub target: String,
    /// Whether the target is no entity of a model.
    pub external: bool,
    /// Whether it applies to a part of the data only.
    pub versioned: bool,
    /// The unit as the definition gives it.
    pub unit: Option<String>,
    /// The unit with the unit ids of the model resolved.
    pub resolved_unit: Option<String>,
    /// The lower bound, in the unit of the parameter.
    #[serde(with = "numbers::one")]
    pub lower: f64,
    /// The upper bound.
    #[serde(with = "numbers::one")]
    pub upper: f64,
    /// The value of the model as loaded, in the unit of the parameter.
    #[serde(with = "numbers::one")]
    pub start: f64,
    /// The start value of the definition.
    pub start_value: Option<f64>,
    /// The scale the optimizer searches, `lin`, `log` or `log10`.
    pub scale: sbmlsim_fit::Scale,
    /// The prior of PEtab v2, uniform over the bounds without one.
    pub prior: Option<Prior>,
    /// The groups whose simulation the parameter writes.
    pub groups: Vec<usize>,
    /// Whether `scale` is the scale of the parameter's own and not the default scale of the
    /// settings, which a logarithmic sampling of the starts reads: a parameter on the linear
    /// scale of its own is drawn uniformly, one which follows the default log-uniformly. sbmlsim
    /// writes it only where `scale` does not tell it, `true` of a linear scale of its own under
    /// a linear default; absent, a parameter on the linear scale is one of its own under a
    /// logarithmic default and one which follows the default under the linear one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own_scale: Option<bool>,
}

/// A prior of PEtab v2, `Prior.to_dict()`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prior {
    /// The distribution, a name of PEtab.
    pub distribution: String,
    /// Its parameters, in the unit of the parameter.
    #[serde(with = "numbers::many")]
    pub parameters: Vec<f64>,
}

/// The correlation of the normal scores of the priors, `Covariance.to_dict()`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Covariance {
    /// The ids of the parameters.
    pub targets: Vec<String>,
    /// The matrix, rows of numbers.
    pub matrix: Vec<Vec<f64>>,
    /// `correlation` or `covariance`.
    pub kind: String,
    /// `linear` or `log`.
    pub scale: String,
    /// One unit per target.
    pub units: Option<Vec<Option<String>>>,
}

/// A simulation group: the mappings which share one simulation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Group {
    /// `<experiment>|<mapping>` of its first mapping.
    pub id: String,
    /// The simulation experiment.
    pub experiment: String,
    /// The model of the group, one of the models of the document.
    pub model: String,
    /// The id of the model in its experiment.
    pub task_model: String,
    /// The id of the simulation of the task.
    pub simulation: String,
    /// The mappings of the group, ascending.
    pub mappings: Vec<usize>,
    /// For a scan the points the mappings read, flat indices of the scan in C order.
    pub points: Option<Vec<usize>>,
    /// What the parameters write in the group, in the order of the parameters.
    pub targets: Vec<Target>,
    /// The entities the derived changes of the simulation of the group set (sbmlsim's
    /// hybridizations, functions of the host of the parameters), whose values the host derives
    /// at every evaluation; absent for a group without derived changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub derived: Option<Vec<String>>,
    /// The simulation of the group as a request `scan/1`.
    pub scan: ScanRequest,
}

/// What a parameter writes in a group.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    /// The id of the parameter.
    pub parameter: String,
    /// The entity it writes.
    pub target: String,
    /// The value of the entity is the value of the parameter times the factor.
    pub factor: f64,
}

/// The kind of the data of a mapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Data the cost is made of.
    Training,
    /// Data the fit is checked against, evaluated and never in the cost.
    Validation,
    /// Data which is not usable, evaluated and never in the cost.
    Outlier,
}

/// What the data of a mapping is compared with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Observation {
    /// Over the time or another selection.
    Timecourse,
    /// A value per simulation.
    Scalar,
    /// Values over the one dimension of a scan its selection leaves.
    Dimension,
}

/// Where `y` comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// A column of the simulation.
    Selection,
    /// An output of the observables of the group.
    Observable,
    /// The observable model of the mapping.
    Formula,
}

/// The x of a mapping.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct X {
    /// The time, another selection or `<dimension>.<target>`.
    pub id: String,
    /// Its unit in the model.
    pub unit: Option<String>,
    /// The dimension of a mapping over a dimension.
    pub dimension: Option<String>,
}

/// The y of a mapping.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Y {
    /// A selection, an observable output or the name of the observable model.
    pub id: String,
    /// Its unit in the model.
    pub unit: Option<String>,
}

/// A value of a placeholder: a number or a formula.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PlaceholderValue {
    /// A number.
    Number(f64),
    /// A formula, e.g. an estimated parameter.
    Formula(String),
}

/// The formula of selections an observable is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObservableModel {
    /// The math of PEtab over the selections.
    pub formula: String,
    /// The symbols with a value per measurement.
    pub placeholders: Vec<String>,
    /// Per measurement a value per placeholder.
    pub placeholder_values: Vec<Vec<PlaceholderValue>>,
    /// The unit.
    pub unit: Option<String>,
}

/// The resolved data of a mapping, in the units of `x` and `y`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Data {
    /// The x of every measurement, `None` for a value per simulation.
    #[serde(with = "numbers::optional")]
    pub x: Option<Vec<f64>>,
    /// The measurements.
    #[serde(with = "numbers::many")]
    pub y: Vec<f64>,
    /// The standard deviation of every measurement.
    #[serde(with = "numbers::optional")]
    pub sd: Option<Vec<f64>>,
    /// `SD`, `GSD` or none.
    pub error: Option<String>,
    /// `log(gsd)` per measurement for geometric standard deviations.
    #[serde(with = "numbers::optional")]
    pub log_sd: Option<Vec<f64>>,
    /// The number of subjects of every measurement.
    #[serde(with = "numbers::optional")]
    pub count: Option<Vec<f64>>,
    /// Whether the data has the error of a measurement.
    pub measured: Option<Vec<bool>>,
}

/// The weights of a mapping: the weight of a measurement is `curve * points[i]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Weights {
    /// The weight of every measurement.
    #[serde(with = "numbers::many")]
    pub points: Vec<f64>,
    /// The weight of the curve.
    #[serde(with = "numbers::one")]
    pub curve: f64,
}

/// A parameter of a noise formula which is no entity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NoiseParameter {
    /// The id.
    pub id: String,
    /// The nominal value.
    #[serde(with = "numbers::one")]
    pub value: f64,
    /// Whether the fit estimates it.
    pub estimate: bool,
    /// The lower bound.
    #[serde(with = "numbers::one")]
    pub lower: f64,
    /// The upper bound.
    #[serde(with = "numbers::one")]
    pub upper: f64,
}

/// The noise model of a mapping.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Noise {
    /// Whether the mapping declares it.
    pub declared: bool,
    /// The noise formula.
    pub formula: String,
    /// The distribution.
    pub distribution: sbmlsim_fit::NoiseKind,
    /// The symbol of the simulated value at the measurement.
    pub observable: Option<String>,
    /// The symbols with a value per measurement.
    pub placeholders: Vec<String>,
    /// Per measurement a value per placeholder.
    pub placeholder_values: Vec<Vec<PlaceholderValue>>,
    /// The parameters of the formula which are no entity.
    pub parameters: Vec<NoiseParameter>,
    /// The selections the noise reads.
    pub selections: Vec<String>,
}

/// An evaluated fit mapping.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mapping {
    /// `<experiment>.<mapping>`.
    pub id: String,
    /// The experiment.
    pub experiment: String,
    /// The key of the mapping in it.
    pub mapping: String,
    /// Its group.
    pub group: usize,
    /// Its kind.
    pub kind: Kind,
    /// What the data is compared with.
    pub observation: Observation,
    /// The x, `None` for a value per simulation.
    pub x: Option<X>,
    /// The y.
    pub y: Y,
    /// Where `y` comes from.
    pub source: Source,
    /// The observable model.
    pub observable_model: Option<ObservableModel>,
    /// The selections the mapping alone reads, sorted.
    pub selections: Vec<String>,
    /// The resolved data.
    pub data: Data,
    /// The values of the target of a dimension at the points of the group.
    #[serde(with = "numbers::optional")]
    pub dimension_values: Option<Vec<f64>>,
    /// The weights.
    pub weights: Weights,
    /// The noise model.
    pub noise: Noise,
    /// The metadata, field to text.
    pub metadata: Ordered<String>,
}

impl FitProblem {
    /// Reads a document from its JSON.
    ///
    /// # Errors
    ///
    /// A text which is no document of the contract.
    pub fn from_json(text: &str) -> Result<FitProblem, crate::FitProblemError> {
        let document: FitProblem = serde_json::from_str(text)
            .map_err(|err| crate::FitProblemError::document(format!("{err}")))?;
        document.check()?;
        Ok(document)
    }

    /// Checks the contract and that the positions of the document point into it.
    ///
    /// # Errors
    ///
    /// Another contract, or a position or an id which names nothing.
    pub fn check(&self) -> Result<(), crate::FitProblemError> {
        use crate::FitProblemError as E;
        if self.contract != FITPROBLEM_CONTRACT {
            return Err(E::document(format!(
                "is of the contract '{}' and not of '{FITPROBLEM_CONTRACT}'",
                self.contract
            )));
        }
        for (g, group) in self.groups.iter().enumerate() {
            if !self.models.contains(&group.model) {
                return Err(E::document(format!(
                    "the group {g} names the model '{}', which is no model of the document",
                    group.model
                )));
            }
            for &k in &group.mappings {
                if self.mappings.get(k).is_none_or(|m| m.group != g) {
                    return Err(E::document(format!(
                        "the group {g} names the mapping {k}, which is no mapping of it"
                    )));
                }
            }
            for target in &group.targets {
                if !self.parameters.iter().any(|p| p.id == target.parameter) {
                    return Err(E::document(format!(
                        "the group {g} names the parameter '{}', which is no parameter of the \
                         document",
                        target.parameter
                    )));
                }
            }
        }
        for (k, mapping) in self.mappings.iter().enumerate() {
            let Some(group) = self.groups.get(mapping.group) else {
                return Err(E::document(format!(
                    "the mapping {k} names the group {}, which the document has not",
                    mapping.group
                )));
            };
            if !group.mappings.contains(&k) {
                return Err(E::document(format!(
                    "the mapping {k} is not among the mappings of its group {}",
                    mapping.group
                )));
            }
            let n = mapping.data.y.len();
            let same = |len: Option<usize>| len.is_none_or(|len| len == n);
            if !same(mapping.data.x.as_ref().map(Vec::len))
                || !same(mapping.data.sd.as_ref().map(Vec::len))
                || mapping.weights.points.len() != n
            {
                return Err(E::document(format!(
                    "the data of the mapping '{}' has not one entry per measurement",
                    mapping.id
                )));
            }
        }
        Ok(())
    }
}
