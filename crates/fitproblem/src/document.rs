//! The document `fitproblem/1`: the declarative description of an initialized optimization
//! problem of sbmlsim, what `OptimizationProblem.initialize` resolved from the definition of a
//! fit (`sbmlsim.fit.problem_contract.fit_problem`). The fields are the ones of the contract,
//! in its order (`testdata/fit/README.md`); an unknown field is refused, so a document of a
//! later contract is not read as one of this one.
//!
//! A document is read with its estimated noise parameters joined to its parameters
//! ([`FitProblem::join_noise_parameters`]), so the parameter vector of everything which reads a
//! document is the one of the fit.

use sbmlsim_fit::numbers;
use sbmlsim_scan::{Ordered, ScanRequest};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The contract of the document, `fitproblem/1.<minor>`; a reader reads every minor version up
/// to its own ([`readable_contract`]). The minor version 1 (sbmlsim-core 0.80.0) estimates the
/// noise parameters of `estimate: true`, the minor version 2 (sbmlsim-core 0.82.0) gives the
/// start of the curve of a mapping (`start` of [`Data`]).
pub const FITPROBLEM_CONTRACT: &str = "fitproblem/1.2";

/// Whether a document of a contract is read: `fitproblem/1` (the minor version 0) and every
/// `fitproblem/1.<minor>` up to the one of [`FITPROBLEM_CONTRACT`], which a document read is a
/// document of. A minor version adds to the contract; the minor version 1 changes what an earlier
/// one meant by an estimated noise parameter of a likelihood, which was fixed at its value.
#[must_use]
pub fn readable_contract(contract: &str) -> bool {
    let own = contract_minor(FITPROBLEM_CONTRACT).expect("the contract of the document");
    contract_minor(contract).is_some_and(|m| m <= own)
}

/// The minor version of a contract `fitproblem/1.<minor>`, 0 for `fitproblem/1`; `None` for
/// another contract.
fn contract_minor(contract: &str) -> Option<u32> {
    let rest = contract.strip_prefix("fitproblem/1")?;
    if rest.is_empty() {
        return Some(0);
    }
    let digits = rest.strip_prefix('.')?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// The minor version which adds the start of a curve (`start` of [`Data`]).
const START_MINOR: u32 = 2;

/// A document `fitproblem/1`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self", deny_unknown_fields)]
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
    /// The parameters of the fit, in the order of the parameter vector: the ones of the
    /// document, then every estimated noise parameter which is none of them
    /// ([`FitProblem::join_noise_parameters`], `noise` of a [`Parameter`]).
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
    /// Whether it is an estimated noise parameter (`estimate` of a [`NoiseParameter`]), which
    /// the reader joins to the parameters of the document ([`FitProblem::join_noise_parameters`]):
    /// a constant of the models of the fit, `target` its id, which the noise of the mappings
    /// which name it reads. Since `fitproblem/1.1`; absent is `false`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub noise: bool,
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
    /// The start of the curve of a timecourse over the time, in the time of `x`: the time of
    /// the dose or of the collection the curve starts at, whose measurements take the state
    /// after a change at it. Read only with `data_at_change` [`DataAtChange::Before`], under
    /// which the first points of a curve, the ones at its start, take the state after a change.
    /// Absent (or `null`), the smallest time of `x`; written only before it, e.g. for urine
    /// collected from the dose whose first row is the end of the first collection. A finite
    /// JSON number. Since `fitproblem/1.2`; a document of an earlier minor version with it is
    /// refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<f64>,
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

/// A parameter of a noise formula which is no entity. With `estimate` it is a parameter of the
/// fit ([`FitProblem::join_noise_parameters`]), and every mapping which names it gives it the
/// same value and bounds.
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
    /// The scale the optimizer searches an estimated noise parameter on, `lin`, `log` or
    /// `log10`; absent, the default scale of the settings. Since `fitproblem/1.1`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<sbmlsim_fit::Scale>,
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

impl Mapping {
    /// Whether the mapping reads the time as its x.
    #[must_use]
    pub fn reads_time(&self) -> bool {
        self.x.as_ref().is_some_and(|x| x.id == crate::linear::TIME)
    }
}

impl Serialize for FitProblem {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        FitProblem::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for FitProblem {
    /// A document of a readable contract ([`readable_contract`]) with its estimated noise
    /// parameters joined to its parameters ([`FitProblem::join_noise_parameters`]), which is a
    /// document of [`FITPROBLEM_CONTRACT`] then; another contract is refused by
    /// [`FitProblem::check`].
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<FitProblem, D::Error> {
        let mut document = FitProblem::deserialize(deserializer)?;
        if readable_contract(&document.contract) {
            // only the latest contract is read with what it adds: an earlier one with a field
            // of a later minor version is refused
            let minor = contract_minor(&document.contract).unwrap_or_default();
            if minor < START_MINOR
                && let Some(mapping) = document.mappings.iter().find(|m| m.data.start.is_some())
            {
                return Err(serde::de::Error::custom(format!(
                    "the document of the contract '{}' gives the mapping '{}' the start of its \
                     curve, which is a field of 'fitproblem/1.{START_MINOR}'",
                    document.contract, mapping.id
                )));
            }
            document
                .join_noise_parameters()
                .map_err(|err| serde::de::Error::custom(err.message))?;
            FITPROBLEM_CONTRACT.clone_into(&mut document.contract);
        }
        Ok(document)
    }
}

impl FitProblem {
    /// Joins the estimated noise parameters of a likelihood to the parameters of the document,
    /// as PEtab estimates a parameter which is no entity of the model.
    ///
    /// A noise parameter is joined when the objective reads the noise (not least squares) and
    /// a training mapping estimates it (`estimate`), once per id, after the parameters and in
    /// the order of the mappings: its bounds and its value (the start) are the ones of the
    /// noise parameter, its scale its own or else the default scale of the settings, its prior
    /// uniform over the bounds, and it sets the constant of its id, which every model of the
    /// fit adds, in every condition ([`Parameter::noise`]); it is no target of a group, which
    /// writes an entity of the model. Every mapping which names it, of any kind, names the same
    /// noise parameter, which the evaluated mappings read at the value of the fit. A noise
    /// parameter which is a parameter of the document already (a document read back) is not
    /// joined again. Reading a document joins them.
    ///
    /// # Errors
    ///
    /// Two mappings which name a joined noise parameter differently (another value, other
    /// bounds, another scale or not estimated); bounds which do not hold the value or are not
    /// positive on a logarithmic scale; a parameter of the document of its id which is another
    /// one; a parameter of the document which is a noise parameter no mapping estimates.
    pub fn join_noise_parameters(&mut self) -> Result<(), crate::FitProblemError> {
        use crate::FitProblemError as E;
        let likelihood = self.settings.objective != Objective::LeastSquares;
        let estimated: Vec<&str> = self
            .mappings
            .iter()
            .filter(|mapping| likelihood && mapping.kind == Kind::Training)
            .flat_map(|mapping| mapping.noise.parameters.iter())
            .filter(|p| p.estimate)
            .map(|p| p.id.as_str())
            .collect();
        let mut joined: Vec<(&NoiseParameter, &str)> = Vec::new();
        for mapping in &self.mappings {
            for parameter in &mapping.noise.parameters {
                if !estimated.contains(&parameter.id.as_str()) {
                    continue;
                }
                match joined.iter().find(|(p, _)| p.id == parameter.id) {
                    Some((first, at)) if *first != parameter => {
                        return Err(E::document(format!(
                            "has the estimated noise parameter '{}' of the mappings '{at}' and \
                             '{}', which give it another value, other bounds, another scale or \
                             do not estimate it",
                            parameter.id, mapping.id
                        )));
                    }
                    Some(_) => {}
                    None => joined.push((parameter, &mapping.id)),
                }
            }
        }
        let default = match self.settings.parameter_scale {
            ParameterScale::Linear => sbmlsim_fit::Scale::Lin,
            ParameterScale::Log => sbmlsim_fit::Scale::Log,
            ParameterScale::Log10 => sbmlsim_fit::Scale::Log10,
        };
        let mut added: Vec<Parameter> = Vec::new();
        for (p, at) in joined {
            let scale = p.scale.unwrap_or(default);
            let logarithmic = scale != sbmlsim_fit::Scale::Lin;
            if !(p.lower.is_finite() && p.upper.is_finite())
                || p.lower > p.upper
                || !(p.lower..=p.upper).contains(&p.value)
                || (logarithmic && p.lower <= 0.0)
            {
                return Err(E::document(format!(
                    "has the estimated noise parameter '{}' of the mapping '{at}' of the value \
                     {} and the bounds [{}, {}], which do not hold the value or are not \
                     positive on the scale '{}'",
                    p.id,
                    p.value,
                    p.lower,
                    p.upper,
                    match scale {
                        sbmlsim_fit::Scale::Lin => "lin",
                        sbmlsim_fit::Scale::Log => "log",
                        sbmlsim_fit::Scale::Log10 => "log10",
                    }
                )));
            }
            let parameter = Parameter {
                id: p.id.clone(),
                target: p.id.clone(),
                external: false,
                versioned: false,
                unit: None,
                resolved_unit: None,
                lower: p.lower,
                upper: p.upper,
                start: p.value,
                start_value: Some(p.value),
                scale,
                prior: None,
                groups: (0..self.groups.len()).collect(),
                // a linear scale of its own under the linear default, which `scale` does not
                // tell, as sbmlsim writes `own_scale` of a parameter
                own_scale: (p.scale == Some(sbmlsim_fit::Scale::Lin)
                    && default == sbmlsim_fit::Scale::Lin)
                    .then_some(true),
                noise: true,
            };
            match self.parameters.iter().find(|q| q.id == p.id) {
                // the parameter of a document read back
                Some(existing) if *existing == parameter => {}
                Some(_) => {
                    return Err(E::document(format!(
                        "has the parameter '{}', which is another one than the estimated noise \
                         parameter '{}' of the mapping '{at}'",
                        p.id, p.id
                    )));
                }
                None => added.push(parameter),
            }
        }
        if let Some(orphan) = self
            .parameters
            .iter()
            .find(|q| q.noise && !estimated.contains(&q.id.as_str()))
        {
            return Err(E::document(format!(
                "has the noise parameter '{}', which no training mapping of a likelihood \
                 estimates",
                orphan.id
            )));
        }
        self.parameters.extend(added);
        Ok(())
    }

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
        if !readable_contract(&self.contract) {
            return Err(E::document(format!(
                "is of the contract '{}' and not of '{FITPROBLEM_CONTRACT}' or an earlier minor \
                 version of it",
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
            if let Some(start) = mapping.data.start {
                if mapping.observation != Observation::Timecourse || !mapping.reads_time() {
                    return Err(E::document(format!(
                        "the mapping '{}' has the start {start} of its curve, but it is no \
                         timecourse over the time",
                        mapping.id
                    )));
                }
                let smallest = mapping
                    .data
                    .x
                    .iter()
                    .flatten()
                    .copied()
                    .filter(|t| t.is_finite())
                    .fold(f64::INFINITY, f64::min);
                if start > smallest {
                    return Err(E::document(format!(
                        "the mapping '{}' has the start {start} of its curve, which is after \
                         the smallest time {smallest} of its data",
                        mapping.id
                    )));
                }
            }
        }
        Ok(())
    }
}
