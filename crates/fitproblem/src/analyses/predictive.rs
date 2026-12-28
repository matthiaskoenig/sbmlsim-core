//! The predictive check of the mappings of a document, sbmlsim's `variability.predictive_check`.
//!
//! The subjects of a study differ from the typical subject of its simulation by the factors of
//! a [`Variability`]: relative distributions of targets of the model, correlated by the
//! correlation of their normal scores and drawn on the streams of sbmlsim-core (`unit_points`
//! and `copula` of `sbmlsim-stats`), a subject having every target at its factor times the
//! value its simulation gives it. With a variability between the studies the subjects of a
//! parameter vector are `studies` studies of `n_subjects` subjects each, whose factors multiply
//! the factors of their study. A data point of a group of `N` subjects (its count) is compared
//! with the distribution of the mean (the geometric mean for geometric standard deviations) of
//! virtual groups of `N` subjects drawn with replacement from the subjects of a study; the
//! distributions of all vectors and studies are pooled and its quantiles are the band of the
//! point, the share of the observations inside the outer quantiles the coverage.
//!
//! A subject is a point of one request of the document ([`Of::Subjects`]): the target of a
//! parameter of the fit is the parameter at its value times the factor, a target which no
//! simulation of the chosen mappings sets is a parameter of the request at its value in the
//! model times the factor, which the engine sets before the initialization, and a target which
//! a simulation sets (a value before the initialization, a change, a steady state or a point of
//! a scan) is the factor times every value the simulation sets, sbmlsim's `Plan.scaled`, and
//! the value of the model times the factor in a condition which sets none before the
//! initialization ([`SubjectTarget::Scaled`]). A value of a formula of such a target, a point of
//! a scan which pins a parameter of the fit, a covariance of the factors (a correlation of them
//! is taken) and a target of several models of other values are refused.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use sbmlsim_fit::{ParameterRequest, Scale};
use sbmlsim_sampling::datum::{Datum, Number};
use sbmlsim_sampling::distributions::Distribution;
use sbmlsim_scan::Ordered;
use sbmlsim_stats::draws::Design;

use super::metrics::Table;
use super::seeds::seed_sequence_u64;
use super::{Analyses, Miss, Of, Source, number, repr};
use crate::FitProblemError;
use crate::build::{ModelInput, assigned_targets};
use crate::document::{Covariance, FitProblem};

/// The variability of the subjects of a document, sbmlsim's `Variability`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Variability {
    /// Target to the relative distribution of its factor, the dictionary of a distribution of
    /// sbmlsim (`Distribution.to_dict()`, e.g. `{"type": "LogNormal", "cv": 0.3}`).
    pub factors: Ordered<Datum>,
    /// The correlations of the normal scores of the factors, by their targets
    /// (`Covariance.to_dict()` of the kind `correlation`).
    #[serde(default)]
    pub covariance: Vec<Covariance>,
    /// The variability between the studies, whose factors the subjects of a study share.
    #[serde(default)]
    pub between: Option<Box<Variability>>,
}

/// The settings of a predictive check. `n_subjects` and `seed` are required, as in sbmlsim,
/// whose host draws a seed where its caller gives none (the bindings draw one alike); the
/// others have the defaults of sbmlsim.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PredictiveOptions {
    /// The subjects of every parameter vector, of every study with a variability between them.
    pub n_subjects: usize,
    /// The mappings, every evaluated mapping when it is absent.
    #[serde(default)]
    pub indices: Option<Vec<usize>>,
    /// The quantiles of the bands, at least two in `(0, 1)`; 5 %, 50 % and 95 %.
    #[serde(default = "default_quantiles")]
    pub quantiles: Vec<f64>,
    /// The virtual groups of a data point of a group per study; 1000.
    #[serde(default = "default_groups")]
    pub groups: usize,
    /// The seed of the subjects and of the groups.
    pub seed: u64,
    /// The design of the factors, `sobol` (the default), `lhs` or `random`.
    #[serde(default = "default_design")]
    pub design: String,
    /// The studies of every parameter vector with a variability between the studies; 16.
    #[serde(default = "default_studies")]
    pub studies: usize,
}

fn default_quantiles() -> Vec<f64> {
    vec![0.05, 0.5, 0.95]
}

fn default_groups() -> usize {
    1000
}

fn default_design() -> String {
    "sobol".to_string()
}

fn default_studies() -> usize {
    16
}

impl PredictiveOptions {
    /// The settings of `n_subjects` subjects of a seed, the others the defaults of sbmlsim.
    #[must_use]
    pub fn new(n_subjects: usize, seed: u64) -> PredictiveOptions {
        PredictiveOptions {
            n_subjects,
            indices: None,
            quantiles: default_quantiles(),
            groups: default_groups(),
            seed,
            design: default_design(),
            studies: default_studies(),
        }
    }
}

/// The predictive check, `PredictiveCheck` without the predictions of its subjects.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PredictiveCheck {
    /// The quantiles of the bands, ascending.
    pub quantiles: Vec<f64>,
    /// The subjects of every study of a parameter vector.
    pub n_subjects: usize,
    /// The parameter vectors.
    pub n_vectors: usize,
    /// The studies of every parameter vector.
    pub n_studies: usize,
    /// The virtual groups of a data point of a group.
    pub groups: usize,
    /// The seed.
    pub seed: u64,
    /// The targets of the variability.
    pub targets: Vec<String>,
    /// The subjects whose simulation failed.
    pub failed: usize,
    /// A row per data point of the checked mappings, `PredictiveCheck.points`.
    pub points: Table,
    /// The share of the data points inside their band, none without a band.
    pub coverage: Option<f64>,
    /// The coverage of every mapping, `coverage_by_mapping()`.
    pub coverage_by_mapping: Table,
}

/// How a subject sets a target of its factors.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SubjectTarget {
    /// The target of these parameters of the fit, at their values times the factor.
    Parameters(Vec<usize>),
    /// A parameter of the request of the subjects at the value of the model times the factor.
    Value(f64),
    /// A target a simulation of a chosen mapping sets: a parameter of the request of the
    /// subjects at the factor itself (the constant of the models of the evaluation which holds
    /// it, [`crate::names::factor_holder`]), which every value of the target of every condition
    /// reads, the value the simulation sets times the factor, the value of the model times the
    /// factor where the condition sets none before the initialization.
    Scaled,
}

/// The subjects of a variability of a document: the targets of its factors and of the factors
/// between its studies, how a subject sets every one of them and the request of the subjects.
#[derive(Clone, Debug)]
pub(crate) struct Subjects {
    pub targets: Vec<String>,
    pub of: Vec<SubjectTarget>,
    /// The request of the subjects: the curves of the chosen mappings and the conditions they
    /// read.
    pub request: sbmlsim_fit::FitRequest,
    /// The mappings of the check, every evaluated mapping without a choice.
    pub indices: Option<Vec<usize>>,
    /// The chosen mappings.
    pub chosen: Vec<usize>,
    /// The mapping and the measurement of every row of the request.
    pub rows: Vec<super::PredictionRow>,
}

/// The design of a name.
fn design_of(name: &str) -> Result<Design, FitProblemError> {
    match name {
        "sobol" => Ok(Design::Sobol),
        "lhs" => Ok(Design::Lhs),
        "random" => Ok(Design::Random),
        other => Err(FitProblemError::analysis(format!(
            "The design of the factors is 'sobol', 'lhs' or 'random', not '{other}'."
        ))),
    }
}

fn stats(error: sbmlsim_stats::StatsError) -> FitProblemError {
    FitProblemError::analysis(error.message)
}

impl Variability {
    /// The targets of the factors, in their order.
    fn targets(&self) -> Vec<String> {
        self.factors.0.iter().map(|(t, _)| t.clone()).collect()
    }

    /// The targets of the factors and of the factors between the studies.
    pub(crate) fn all_targets(&self) -> Vec<String> {
        let mut targets = self.targets();
        if let Some(between) = &self.between {
            for target in between.targets() {
                if !targets.contains(&target) {
                    targets.push(target);
                }
            }
        }
        targets
    }

    /// Checks the variability, sbmlsim's `Variability.__post_init__`, and gives its
    /// distributions.
    fn distributions(&self) -> Result<Vec<Distribution>, FitProblemError> {
        let mut distributions = Vec::with_capacity(self.factors.0.len());
        let mut located = Vec::new();
        for (target, datum) in &self.factors.0 {
            let distribution = Distribution::from_datum(datum).map_err(|e| {
                FitProblemError::analysis(format!("The factor of '{target}': {}", e.message))
            })?;
            if !distribution.is_relative() {
                located.push(target.clone());
            }
            distributions.push(distribution);
        }
        if !located.is_empty() {
            let named: Vec<String> = located.iter().map(|t| repr(t)).collect();
            return Err(FitProblemError::analysis(format!(
                "The factors of [{}] have distributions with a location; a subject varies \
                 relative to the value of its simulation, give a relative distribution, e.g. \
                 LogNormal(cv=0.3).",
                named.join(", ")
            )));
        }
        if !self.covariance.is_empty() && self.factors.0.is_empty() {
            return Err(FitProblemError::analysis(
                "A variability without factors has no covariance.",
            ));
        }
        if self.between.as_ref().is_some_and(|b| b.between.is_some()) {
            return Err(FitProblemError::analysis(
                "The variability between the studies has no variability between studies of \
                 its own.",
            ));
        }
        Ok(distributions)
    }

    /// The correlation of the normal scores of the factors, sbmlsim's
    /// `normal_score_correlation` of correlations.
    fn correlation(&self) -> Result<Vec<f64>, FitProblemError> {
        let targets = self.targets();
        let d = targets.len();
        let mut r = vec![0.0; d * d];
        for i in 0..d {
            r[i * d + i] = 1.0;
        }
        let mut covered: Vec<String> = Vec::new();
        for covariance in &self.covariance {
            if covariance.kind != "correlation" {
                return Err(FitProblemError::unsupported(format!(
                    "The variability has a covariance of the factors of {}; the predictive \
                     check of sbmlsim-core takes a correlation of their normal scores.",
                    super::python_list(&covariance.targets)
                )));
            }
            let unknown: Vec<String> = covariance
                .targets
                .iter()
                .filter(|t| !targets.contains(t))
                .cloned()
                .collect();
            if !unknown.is_empty() {
                return Err(FitProblemError::analysis(format!(
                    "The covariance of {} names {}, which are no variables of the analysis: \
                     {}.",
                    super::python_list(&covariance.targets),
                    super::python_list(&unknown),
                    super::python_list(&targets)
                )));
            }
            let mut twice: Vec<String> = covariance
                .targets
                .iter()
                .filter(|t| covered.contains(t))
                .cloned()
                .collect();
            if !twice.is_empty() {
                twice.sort();
                return Err(FitProblemError::analysis(format!(
                    "The variables {} are in two covariances.",
                    super::python_list(&twice)
                )));
            }
            covered.extend(covariance.targets.iter().cloned());
            let rows: Vec<usize> = covariance
                .targets
                .iter()
                .map(|t| targets.iter().position(|u| u == t).expect("checked"))
                .collect();
            for (a, &i) in rows.iter().enumerate() {
                for (b, &j) in rows.iter().enumerate() {
                    r[i * d + j] = covariance.matrix[a][b];
                }
            }
        }
        // symmetric, and checked as a correlation which names the conflicting pair
        let mut symmetric = vec![0.0; d * d];
        for i in 0..d {
            for j in 0..d {
                symmetric[i * d + j] = (r[i * d + j] + r[j * d + i]) / 2.0;
            }
        }
        let names: Vec<&str> = targets.iter().map(String::as_str).collect();
        sbmlsim_stats::correlation::validate(&symmetric, &[d, d], &names, true, None)
            .map_err(stats)?;
        Ok(symmetric)
    }

    /// The factors of `n` subjects, a row per subject and a column per target,
    /// `Variability.draw`.
    fn draw(
        &self,
        n: usize,
        seed: u64,
        design: Design,
        start: u64,
    ) -> Result<Vec<Vec<f64>>, FitProblemError> {
        let distributions = self.distributions()?;
        let d = distributions.len();
        if d == 0 {
            return Ok(vec![Vec::new(); n]);
        }
        let r = self.correlation()?;
        let mut u = sbmlsim_stats::draws::unit_points(d, n, design, seed, start).map_err(stats)?;
        sbmlsim_stats::draws::copula(&mut u, n, d, &r).map_err(stats)?;
        let mut factors = vec![vec![0.0; d]; n];
        let one = Number::float(1.0);
        for (k, distribution) in distributions.iter().enumerate() {
            let column: Vec<f64> = (0..n).map(|i| u[i * d + k]).collect();
            let values = distribution
                .ppf(&column, Some(&one))
                .map_err(|e| FitProblemError::analysis(e.message))?;
            for (row, value) in factors.iter_mut().zip(values.values) {
                row[k] = value;
            }
        }
        Ok(factors)
    }
}

/// The subjects of a variability of a document, see the module.
pub(crate) fn subjects_of(
    document: &FitProblem,
    models: &[ModelInput],
    simulated: &sbmlsim_fit::FitRequest,
    layout: &[super::PredictionRow],
    evaluated: &[usize],
    variability: &Variability,
    indices: Option<&[usize]>,
) -> Result<Subjects, FitProblemError> {
    let chosen: Vec<usize> = match indices {
        None => evaluated.to_vec(),
        Some(indices) => {
            if let Some(bad) = indices.iter().find(|i| !evaluated.contains(i)) {
                return Err(FitProblemError::analysis(format!(
                    "'{}': the index '{bad}' is no index of an evaluated fit mapping.",
                    document.id
                )));
            }
            indices.to_vec()
        }
    };
    // a variability of no factors has no correlation to check, as `draw` draws none: its
    // subjects are the simulations of the parameters, sbmlsim's predictions without factors
    variability.distributions()?;
    if !variability.factors.0.is_empty() {
        variability.correlation()?;
    }
    if let Some(between) = &variability.between {
        between.distributions()?;
        if !between.factors.0.is_empty() {
            between.correlation()?;
        }
    }
    let targets = variability.all_targets();
    let (assigned, infos) = assigned_targets(document, models, &targets)?;
    // the groups of the chosen mappings, the ones a subject of sbmlsim scales
    let groups: Vec<usize> = chosen.iter().map(|&k| document.mappings[k].group).collect();
    // the request searches every parameter on the linear scale, so the value of a subject is
    // the value of the parameter times the factors as sbmlsim computes it, with no logarithm
    // and power between them
    let mut request = simulated.clone();
    for parameter in &mut request.parameters {
        parameter.scale = Scale::Lin;
    }
    let mut of = Vec::with_capacity(targets.len());
    // the targets a simulation sets, with the position of the parameter of their factor
    let mut scaled: Vec<(String, usize)> = Vec::new();
    // the parameters of the fit whose target a simulation sets, which no point may pin
    let mut set_parameters: Vec<(String, Vec<usize>)> = Vec::new();
    for (t, target) in targets.iter().enumerate() {
        let parameters: Vec<usize> = document
            .parameters
            .iter()
            .enumerate()
            .filter(|(_, p)| p.target == *target)
            .map(|(k, _)| k)
            .collect();
        // a simulation which sets the target itself (a value before the initialization, a
        // change, a steady state, a dimension of a scan), whose values a subject of sbmlsim
        // scales (`Plan.scaled`): the target of a parameter of the fit is the parameter wherever
        // the simulation sets it, so the subject scales the parameter, and any other target is
        // the factor times every value its simulation sets
        let set = (0..assigned.len()).any(|g| groups.contains(&g) && assigned[g][t]);
        if !parameters.is_empty() {
            if set {
                set_parameters.push((target.clone(), parameters.clone()));
            }
            of.push(SubjectTarget::Parameters(parameters));
            continue;
        }
        if set {
            scaled.push((target.clone(), request.parameters.len()));
            request.parameters.push(ParameterRequest {
                id: crate::names::factor_holder(target),
                start: 1.0,
                lower: f64::NEG_INFINITY,
                upper: f64::INFINITY,
                scale: Scale::Lin,
            });
            of.push(SubjectTarget::Scaled);
            continue;
        }
        let mut value: Option<f64> = None;
        for (_, group) in document
            .groups
            .iter()
            .enumerate()
            .filter(|(g, _)| groups.contains(g))
        {
            let at = document
                .models
                .iter()
                .position(|m| *m == group.model)
                .expect("a model of the document");
            let info = &infos[at];
            let loaded = (info.constant_parameter(target) || !info.is_parameter(target))
                .then(|| info.loaded_value(target))
                .flatten()
                .ok_or_else(|| {
                    FitProblemError::unsupported(format!(
                        "'{}': the factor of '{target}' has no value of the model '{}' to scale; \
                         the predictive check of sbmlsim-core takes a constant parameter, a \
                         compartment or the amount of a species.",
                        document.id, group.model
                    ))
                })?;
            match value {
                Some(v) if v.to_bits() != loaded.to_bits() => {
                    return Err(FitProblemError::unsupported(format!(
                        "'{}': the models of the document give '{target}' other values; the \
                         predictive check of sbmlsim-core scales one value of a target.",
                        document.id
                    )));
                }
                _ => value = Some(loaded),
            }
        }
        let value = value.unwrap_or(f64::NAN);
        request.parameters.push(ParameterRequest {
            id: target.clone(),
            start: value,
            lower: f64::NEG_INFINITY,
            upper: f64::INFINITY,
            scale: Scale::Lin,
        });
        of.push(SubjectTarget::Value(value));
    }
    // the curves of the chosen mappings and the conditions they read: sbmlsim simulates no
    // group of no chosen mapping (`evaluations`), so a subject fails where a simulation of a
    // chosen mapping fails and nowhere else
    let mut rows = Vec::new();
    let mut curves = Vec::new();
    let mut offset = 0;
    for curve in std::mem::take(&mut request.curves) {
        let n = curve.values.len();
        let of_curve = &layout[offset..offset + n];
        offset += n;
        if of_curve.iter().any(|row| chosen.contains(&row.mapping)) {
            rows.extend_from_slice(of_curve);
            curves.push(curve);
        }
    }
    let read: Vec<String> = curves
        .iter()
        .flat_map(|curve| {
            let mut ids = vec![curve.condition.clone()];
            if let Some(dimension) = &curve.dimension {
                ids.extend(dimension.conditions.iter().cloned());
            }
            ids
        })
        .collect();
    request
        .conditions
        .retain(|condition| read.contains(&condition.id));
    request.curves = curves;
    for (target, parameters) in &set_parameters {
        // the point of a scan which pins a parameter holds its target at the value of the
        // point, which sbmlsim scales and a parameter of the subject does not reach
        if let Some(condition) = request.conditions.iter().find(|c| {
            c.pinned
                .iter()
                .flatten()
                .any(|pin| parameters.contains(&pin.parameter))
        }) {
            return Err(FitProblemError::unsupported(format!(
                "'{}': the point of the condition '{}' sets '{target}', the target of a \
                 parameter of the fit, whose value there a subject of the variability scales; \
                 the predictive check of sbmlsim-core scales a parameter of the fit wherever its \
                 value is the one of the parameter.",
                document.id, condition.id
            )));
        }
    }
    for (target, parameter) in &scaled {
        for condition in &mut request.conditions {
            let at = match &condition.model {
                Some(id) => document.models.iter().position(|m| m == id),
                None => Some(0),
            }
            .expect("a model of the document");
            scale_condition(document, condition, target, *parameter, &infos[at])?;
        }
    }
    Ok(Subjects {
        targets,
        of,
        request,
        indices: indices.map(<[usize]>::to_vec),
        chosen,
        rows,
    })
}

/// The condition of the request of the subjects with every value of a target a simulation
/// sets times the factor of the subject, the parameter `parameter` of the request
/// ([`SubjectTarget::Scaled`]), sbmlsim's `Plan.scaled`: a value before the initialization (of
/// the simulation or of its steady state, the later one of a target winning) is a derived value
/// of the factor, a value at a change a form of the constant which holds the factor, and a
/// condition which sets no value before the initialization takes the value of its model times
/// the factor; a value of a formula has no value to scale and is refused, as in sbmlsim.
fn scale_condition(
    document: &FitProblem,
    condition: &mut sbmlsim_fit::ConditionRequest,
    target: &str,
    parameter: usize,
    model: &sbmlsim_scan::ModelInfo,
) -> Result<(), FitProblemError> {
    let concentration = format!("[{target}]");
    let names = |id: &str| id == target || id == concentration;
    let formula = |what: &str| {
        FitProblemError::unsupported(format!(
            "'{}': the simulation of the condition '{}' sets '{target}' {what}, which has no \
             value a subject of the variability scales.",
            document.id, condition.id
        ))
    };
    if condition.derived.iter().flatten().any(|d| names(&d.target)) {
        return Err(formula("before the initialization by a formula"));
    }
    let request = &mut condition.request;
    if request.changes.iter().any(|c| {
        c.forms.iter().any(|f| names(&f.target)) || c.increments.iter().any(|(id, _)| names(id))
    }) {
        return Err(formula("at a change by a formula or an increment"));
    }
    let mut before: Vec<(String, f64)> = Vec::new();
    let mut take = |preinit: &mut Vec<(String, f64)>| {
        preinit.retain(|(id, value)| {
            if !names(id) {
                return true;
            }
            match before.iter_mut().find(|(b, _)| b == id) {
                Some(entry) => entry.1 = *value,
                None => before.push((id.clone(), *value)),
            }
            false
        });
    };
    take(&mut request.preinit);
    if let Some(steady) = request.steady_state.as_mut() {
        take(&mut steady.preinit);
    }
    let holder = crate::names::factor_holder(target);
    for change in &mut request.changes {
        let mut kept = Vec::with_capacity(change.values.len());
        for (id, value) in std::mem::take(&mut change.values) {
            if names(&id) {
                change.forms.push(sbmlsim_abi::Form {
                    target: id,
                    constant: 0.0,
                    terms: vec![(holder.clone(), value)],
                });
            } else {
                kept.push((id, value));
            }
        }
        change.values = kept;
    }
    if before.is_empty() {
        let loaded = (model.settable_parameter(target) || !model.is_parameter(target))
            .then(|| model.loaded_value(target))
            .flatten()
            .ok_or_else(|| {
                FitProblemError::unsupported(format!(
                    "'{}': the factor of '{target}' has no value of the model of the condition \
                     '{}' to scale; the predictive check of sbmlsim-core takes a parameter of \
                     no rule, a compartment or the amount of a species.",
                    document.id, condition.id
                ))
            })?;
        before.push((target.to_string(), loaded));
    }
    let derived = condition.derived.get_or_insert_with(Vec::new);
    for (id, value) in before {
        derived.push(sbmlsim_fit::DerivedRequest {
            target: id,
            constant: 0.0,
            terms: vec![sbmlsim_fit::TermRequest {
                parameter,
                factor: value,
            }],
            expression: None,
        });
    }
    Ok(())
}

/// The column of a quantile, sbmlsim's `quantile_column`: `q5` of 0.05, `q2.5` of 0.025.
#[must_use]
pub fn quantile_column(q: f64) -> String {
    // python's `g` of six significant digits, written as its shortest double
    let rounded: f64 = format!("{:.5e}", 100.0 * q).parse().unwrap_or(f64::NAN);
    format!("q{rounded}")
}

/// The predictions of the subjects of a unit (a parameter vector and a study) at the data of
/// the checked mappings: per mapping a row per subject, `NaN` of a subject which failed.
struct UnitPredictions {
    predictions: Vec<Vec<f64>>,
}

/// The predictive check of a document at parameter vectors (the values of the parameters in
/// their units, one row per vector), see the module.
///
/// # Errors
///
/// [`Miss::Pending`] for an evaluation a host has not told; no parameter vector, a vector of
/// another length than the parameters, quantiles which are not at least two in `(0, 1)`, a
/// number of groups, studies or subjects which is not positive, an index which is no evaluated
/// mapping (kind `analysis`), a variability the analyses were not prepared for
/// ([`Analyses::with_variability`]), and the errors of the engine.
pub fn predictive_check(
    analyses: &Analyses,
    source: &mut dyn Source,
    parameters: &[Vec<f64>],
    variability: &Variability,
    options: &PredictiveOptions,
) -> Result<PredictiveCheck, Miss> {
    let document = analyses.document();
    let refused = |message: String| Miss::Failed(FitProblemError::analysis(message));
    if parameters.is_empty() {
        return Err(refused(
            "A predictive check needs at least one parameter vector.".to_string(),
        ));
    }
    let k = document.parameters.len();
    if let Some(vector) = parameters.iter().find(|v| v.len() != k) {
        return Err(refused(format!(
            "'{}': a parameter vector has {} values of the {k} parameters.",
            document.id,
            vector.len()
        )));
    }
    let mut qs = options.quantiles.clone();
    qs.sort_by(f64::total_cmp);
    if qs.len() < 2 || !qs.iter().all(|q| *q > 0.0 && *q < 1.0) {
        let given: Vec<String> = options
            .quantiles
            .iter()
            .map(|q| sbmlsim_stats::python::python_repr(*q))
            .collect();
        return Err(refused(format!(
            "The quantiles of a band are at least two in (0, 1), not [{}].",
            given.join(", ")
        )));
    }
    if options.groups < 1 {
        return Err(refused(format!(
            "The number of virtual groups must be positive, not {}.",
            options.groups
        )));
    }
    if options.studies < 1 {
        return Err(refused(format!(
            "The number of studies must be positive, not {}.",
            options.studies
        )));
    }
    if options.n_subjects < 1 {
        return Err(refused(format!(
            "The number of subjects must be positive, not {}.",
            options.n_subjects
        )));
    }
    let design = design_of(&options.design)?;
    let subjects = analyses.subjects().ok_or_else(|| {
        refused(
            "the analyses of the document were not prepared for the variability of the check"
                .to_string(),
        )
    })?;
    if subjects.targets != variability.all_targets() {
        return Err(refused(
            "the analyses of the document were prepared for another variability".to_string(),
        ));
    }
    if subjects.indices != options.indices {
        return Err(refused(
            "the analyses of the document were prepared for the mappings of another check"
                .to_string(),
        ));
    }
    let chosen = subjects.chosen.clone();
    let seed = options.seed;
    let n_subjects = options.n_subjects;
    let n_studies = if variability.between.is_none() {
        1
    } else {
        options.studies
    };
    let n_vectors = parameters.len();
    // the factors of the studies, a sequence of their own
    let study_factors: Vec<Vec<f64>> = match &variability.between {
        None => vec![Vec::new(); n_vectors * n_studies],
        Some(between) => between.draw(n_vectors * n_studies, seed + 1, design, 0)?,
    };
    let between_targets = variability
        .between
        .as_ref()
        .map(|b| b.targets())
        .unwrap_or_default();
    let own_targets = variability.targets();
    // Resolve the target and output positions once for every study and subject.
    let factors_of: Vec<_> = subjects
        .targets
        .iter()
        .map(|target| {
            (
                own_targets.iter().position(|t| t == target),
                between_targets.iter().position(|t| t == target),
            )
        })
        .collect();
    let mut widths = vec![0; document.mappings.len()];
    for &k in &chosen {
        widths[k] = document.mappings[k].data.y.len();
    }
    let mut units: Vec<UnitPredictions> = Vec::with_capacity(n_vectors * n_studies);
    let mut failed = 0;
    for (o, vector) in parameters.iter().enumerate() {
        for s in 0..n_studies {
            let unit = o * n_studies + s;
            let start = (unit * n_subjects) as u64;
            let own = variability.draw(n_subjects, seed, design, start)?;
            let points: Vec<Vec<f64>> = own
                .iter()
                .map(|row| {
                    let factors: Vec<f64> = factors_of
                        .iter()
                        .map(|&(own, between)| {
                            own.map_or(1.0, |j| row[j])
                                * between.map_or(1.0, |j| study_factors[unit][j])
                        })
                        .collect();
                    analyses.subject_point(vector, &factors, subjects)
                })
                .collect();
            let rows = source.residuals(Of::Subjects, &points)?;
            let mut predictions: Vec<Vec<f64>> = widths
                .iter()
                .map(|&width| vec![f64::NAN; width * n_subjects])
                .collect();
            for (i, rows) in rows.iter().enumerate() {
                if rows.failed {
                    failed += 1;
                    continue;
                }
                for (value, row) in rows.values.iter().zip(&subjects.rows) {
                    let width = widths[row.mapping];
                    if width != 0 {
                        predictions[row.mapping][i * width + row.measurement] =
                            if row.log { libm::exp(*value) } else { *value };
                    }
                }
            }
            units.push(UnitPredictions { predictions });
        }
    }
    // the typical subject, every factor one
    let ones = vec![1.0; subjects.targets.len()];
    let typical = source
        .residuals(
            Of::Subjects,
            &[analyses.subject_point(&parameters[0], &ones, subjects)],
        )?
        .remove(0);
    if typical.failed {
        return Err(analyses.failed_evaluation("predictions of the typical subject", "parameters"));
    }
    let typical = analyses.predictions_by(&typical.values, &subjects.rows);
    let columns: Vec<String> = qs.iter().map(|q| quantile_column(*q)).collect();
    let mut rows: Vec<Vec<Value>> = Vec::new();
    let mut inside_of: Vec<(usize, Option<bool>)> = Vec::new();
    for &k in &chosen {
        let mapping = &document.mappings[k];
        let dv = &mapping.data.y;
        let n = dv.len();
        let sizes: Vec<usize> = (0..n)
            .map(|i| {
                let count = mapping.data.count.as_ref().map_or(f64::NAN, |c| c[i]);
                if count.is_finite() && count >= 1.0 {
                    count as usize
                } else {
                    1
                }
            })
            .collect();
        let geometric = mapping.data.log_sd.is_some();
        let statistic = if geometric { "gmean" } else { "mean" };
        let mut bands = vec![vec![f64::NAN; qs.len()]; n];
        let mut n_values = vec![0_usize; n];
        let mut unique = sizes.clone();
        unique.sort_unstable();
        unique.dedup();
        for &size in &unique {
            let points: Vec<usize> = (0..n).filter(|&i| sizes[i] == size).collect();
            let mut pooled: Vec<f64> = Vec::new();
            let mut pooled_rows = 0;
            for (u, unit) in units.iter().enumerate() {
                let finite: Vec<&[f64]> = unit.predictions[k]
                    .chunks_exact(n)
                    .filter(|row| points.iter().all(|&j| row[j].is_finite()))
                    .collect();
                if finite.is_empty() {
                    continue;
                }
                let values: Vec<f64> = finite
                    .iter()
                    .flat_map(|row| points.iter().map(|&j| row[j]))
                    .collect();
                let (statistics, groups) = sbmlsim_stats::variability::group_means(
                    &values,
                    finite.len(),
                    points.len(),
                    size,
                    options.groups,
                    geometric,
                    seed_sequence_u64(&[seed, k as u64, size as u64, u as u64]),
                )
                .map_err(stats)?;
                pooled.extend(statistics);
                pooled_rows += groups;
            }
            if pooled_rows == 0 {
                continue;
            }
            let width = points.len();
            for (c, &j) in points.iter().enumerate() {
                n_values[j] = (0..pooled_rows)
                    .filter(|&r| pooled[r * width + c].is_finite())
                    .count();
            }
            let band = sbmlsim_stats::variability::bands(&pooled, pooled_rows, width, &qs)
                .map_err(stats)?;
            for (c, &j) in points.iter().enumerate() {
                bands[j] = band[c * qs.len()..(c + 1) * qs.len()].to_vec();
            }
        }
        for j in 0..n {
            let banded = bands[j].iter().all(|b| b.is_finite());
            let inside = banded.then(|| bands[j][0] <= dv[j] && dv[j] <= bands[j][qs.len() - 1]);
            let x = mapping.data.x.as_ref().map_or(f64::NAN, |x| x[j]);
            let mut row = vec![
                json!(k),
                json!(mapping.experiment),
                json!(mapping.mapping),
                json!(super::metrics::kind_name(mapping.kind)),
                number(x),
                number(dv[j]),
                json!(sizes[j]),
                json!(if sizes[j] == 1 {
                    "individual"
                } else {
                    statistic
                }),
                number(typical[k][j]),
                json!(n_values[j]),
            ];
            row.extend(bands[j].iter().map(|b| number(*b)));
            row.push(inside.map_or(Value::Null, Value::Bool));
            rows.push(row);
            inside_of.push((k, inside));
        }
    }
    let banded: Vec<bool> = inside_of.iter().filter_map(|(_, i)| *i).collect();
    let coverage = (!banded.is_empty())
        .then(|| banded.iter().filter(|i| **i).count() as f64 / banded.len() as f64);
    let mut by_mapping: Vec<Vec<Value>> = Vec::new();
    let mut seen: Vec<(String, String)> = Vec::new();
    for &k in &chosen {
        let mapping = &document.mappings[k];
        let key = (mapping.experiment.clone(), mapping.mapping.clone());
        if seen.contains(&key) {
            continue;
        }
        let of: Vec<bool> = inside_of
            .iter()
            .filter(|(m, _)| {
                let other = &document.mappings[*m];
                other.experiment == key.0 && other.mapping == key.1
            })
            .filter_map(|(_, i)| *i)
            .collect();
        seen.push(key.clone());
        if of.is_empty() {
            continue;
        }
        let share = of.iter().filter(|i| **i).count() as f64 / of.len() as f64;
        by_mapping.push(vec![
            json!(key.0),
            json!(key.1),
            json!(of.len()),
            number(share),
        ]);
    }
    let mut point_columns: Vec<String> = [
        "index",
        "experiment",
        "mapping",
        "kind",
        "x",
        "DV",
        "N",
        "statistic",
        "PRED",
        "n",
    ]
    .iter()
    .map(|c| (*c).to_string())
    .collect();
    point_columns.extend(columns);
    point_columns.push("inside".to_string());
    Ok(PredictiveCheck {
        quantiles: qs,
        n_subjects,
        n_vectors,
        n_studies,
        groups: options.groups,
        seed,
        targets: subjects.targets.clone(),
        failed,
        points: Table {
            columns: point_columns,
            rows,
        },
        coverage,
        coverage_by_mapping: Table {
            columns: ["experiment", "mapping", "n", "coverage"]
                .iter()
                .map(|c| (*c).to_string())
                .collect(),
            rows: by_mapping,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::quantile_column;

    #[test]
    fn a_column_of_a_quantile_is_the_one_of_python() {
        assert_eq!(quantile_column(0.05), "q5");
        assert_eq!(quantile_column(0.5), "q50");
        assert_eq!(quantile_column(0.95), "q95");
        assert_eq!(quantile_column(0.025), "q2.5");
        assert_eq!(quantile_column(0.975), "q97.5");
    }
}
