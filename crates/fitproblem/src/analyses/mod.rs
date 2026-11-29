//! The analyses of a fit of a document at a parameter set, sbmlsim 0.57's `fit.fisher`,
//! `fit.posterior`, `fit.metrics`, `fit.identifiability` and `fit.variability` run end to end
//! in the engine:
//!
//! - [`fisher_information`]: the Fisher information `J'J` of the jacobian of the residuals of
//!   the data in the space the optimizer searches, the forward sensitivities of the engine or
//!   the central differences of the step of the tolerance of the integrator, with its
//!   decomposition, as `fisher_information(...).to_dict()`;
//! - [`posterior_laplace`]: the Laplace approximation of the posterior at the parameter set,
//!   `posterior_laplace(...).to_dict()`;
//! - [`fit_metrics`]: the tables `datapoints`, `mappings` and `summary` of `FitMetrics`, of
//!   the training, validation and outlier data;
//! - [`profile_likelihood`]: the adaptive walk of the profile likelihood of parameters, the
//!   other parameters fitted again at every point by the trust region of a fit, with the
//!   confidence intervals and the classification of sbmlsim;
//! - [`predictive_check`]: the subjects of a variability, the virtual groups of the data and
//!   the bands and the coverage of a visual predictive check.
//!
//! Every analysis reads the engine through a [`Source`]: the residuals of points of the requests
//! of the document ([`Of`]) and the jacobian of the forward sensitivities of the cost. A native
//! host evaluates them on the batch of the engine ([`crate::native`]); a page, whose engine runs
//! on the workers of JavaScript, answers them ask/tell, and an analysis which misses an
//! evaluation ([`Miss::Pending`]) is run again once the host told it, with the same arithmetic:
//! an analysis is a function of the evaluations it is given and of nothing else, so its answer
//! is the same for every number of threads and on every target.
//!
//! The points of the analyses are the points of the search space of the problem, the values of
//! the parameters on their scales, as sbmlsim's `OptimizationProblem.to_scale` gives them; the
//! source is given the points of the search space of the engine, which differ from them by the
//! factor of a parameter into the unit of its target ([`Analyses::engine_point`]).

mod asking;
mod fisher;
mod metrics;
mod posterior;
mod predictive;
mod profile;
mod run;
mod seeds;

pub use asking::{AnalysisAsk, AnalysisAsking, Told};
pub use fisher::{FisherInformation, FisherOptions, JacobianOf, fisher_information};
pub use metrics::{FitMetrics, Table, fit_metrics};
pub use posterior::{ParameterPosterior, PosteriorOptions, posterior_laplace};
pub use predictive::{
    PredictiveCheck, PredictiveOptions, Variability, predictive_check, quantile_column,
};
pub use profile::{
    Identifiability, IdentifiabilityResult, ParameterProfile, ProfileSettings, profile_likelihood,
};
pub use run::{AnalysisAnswer, AnalysisRequest, PredictiveRequest, ProfileRequest, run_analyses};
pub use seeds::seed_sequence_u64;

use sbmlsim_fit::{FitError, FitRequest, NoiseKind, Scale};
use sbmlsim_scan::Ordered;
use serde::{Deserialize, Serialize};

use crate::FitProblemError;
use crate::build::{Built, MappingRows, Planned};
use crate::document::{FitProblem, Kind, Objective};

/// The requests of a document an analysis evaluates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Of {
    /// The request of the cost, whose curves are the training data and whose last rows are the
    /// priors of a posterior.
    Cost,
    /// The request of the evaluation, whose curves are every evaluated mapping.
    Evaluation,
    /// The predictions of every evaluated mapping at its data, one row per measurement, the
    /// baseline of a curve subtracted where the residuals are the ones to the baseline, as the
    /// metrics of sbmlsim read them (`y_obsip`).
    Predictions,
    /// The predictions as they are simulated, the baseline of no curve subtracted, as the
    /// predictions of the subjects of a predictive check are (`OptimizationProblem.predictions`).
    Simulated,
    /// The predictions of the subjects of a variability, [`Of::Simulated`] with a parameter
    /// more of every target of a factor which no parameter of the fit and no simulation sets
    /// ([`Analyses::with_variability`]).
    Subjects,
}

/// What a source misses: an evaluation the host has not given yet, which runs the analysis
/// again once it is told, or an error which ends the analysis.
#[derive(Debug)]
pub enum Miss {
    /// An evaluation the host has not told yet.
    Pending,
    /// An error of the engine or of the analysis.
    Failed(FitProblemError),
}

impl From<FitProblemError> for Miss {
    fn from(error: FitProblemError) -> Miss {
        Miss::Failed(error)
    }
}

impl From<FitError> for Miss {
    fn from(error: FitError) -> Miss {
        Miss::Failed(FitProblemError::analysis(error.to_string()))
    }
}

/// What an analysis reads of the engine.
pub trait Source {
    /// The residuals of the request `of` at points of the search space of the engine, the
    /// rows of the request in their order, one vector per point in the order of the points:
    /// the points of one call are independent, so a host evaluates them together.
    ///
    /// # Errors
    ///
    /// [`Miss::Pending`] for points the host has not told, an error of the engine otherwise.
    fn residuals(&mut self, of: Of, points: &[Vec<f64>]) -> Result<Vec<Vec<f64>>, Miss>;

    /// The jacobian of the forward sensitivities of the request of the cost at a point of the
    /// search space of the engine, row major, its rows the ones of the request.
    ///
    /// # Errors
    ///
    /// [`Miss::Failed`] where the engine has no sensitivities of the problem (a curve whose
    /// derivative it does not carry, a condition which carries none, a host whose tables carry
    /// none), whose message names why; [`Miss::Pending`] as [`Source::residuals`].
    fn sensitivities(&mut self, point: &[f64]) -> Result<Vec<f64>, Miss>;

    /// The seconds since the analysis began, which a timeout of a profile reads; `None` for a
    /// host without a clock, which refuses a timeout.
    fn seconds(&self) -> Option<f64> {
        None
    }
}

/// A parameter set: the values of the parameters of a document in their units, by their ids,
/// and its id, sbmlsim's `ParameterSet`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParameterSet {
    /// The id of the set, e.g. the best run of a fit.
    pub sid: String,
    /// The value of every parameter of the document, in its unit; a value of another id is no
    /// value of the problem.
    pub values: Ordered<f64>,
}

/// A row of the residual vector of the predictions: its mapping, its measurement and whether
/// the column of the curve is the logarithm of the prediction.
#[derive(Clone, Copy, Debug)]
struct PredictionRow {
    mapping: usize,
    measurement: usize,
    log: bool,
}

/// A document prepared for its analyses: its requests, the layout of their residuals and the
/// constants of its cost.
#[derive(Clone, Debug)]
pub struct Analyses {
    document: FitProblem,
    cost: Planned,
    evaluation: Result<Planned, FitProblemError>,
    /// The requests of the predictions, with the baseline subtracted and without.
    predictions: Result<(FitRequest, FitRequest), FitProblemError>,
    /// The mapping and the measurement of every row of a request of the predictions.
    prediction_rows: Vec<PredictionRow>,
    factors: Vec<f64>,
    /// Half the offsets of the scale rows of the likelihood of the training data, the constant
    /// of the cost of a likelihood.
    likelihood_offset: f64,
    /// The constant of the cost of the priors of a posterior, sbmlsim's `JointPrior.offset`.
    prior_offset: f64,
    /// The length of the residual vector of the problem.
    length: usize,
    /// The subjects of a variability, see [`Analyses::with_variability`].
    subjects: Option<predictive::Subjects>,
    /// The rows of the residual vector which are no rows of the request of the cost: the
    /// residuals of the scale of a noise the fit does not move, constants of the data, which
    /// the request does not send, by their positions.
    constants: Vec<(usize, f64)>,
}

impl Analyses {
    /// The analyses of a document of its requests (`build`).
    ///
    /// # Errors
    ///
    /// None today: an evaluation which is no request is kept as the error of the analyses
    /// which read it (the metrics, the predictive check).
    pub fn new(document: &FitProblem, built: &Built) -> Result<Analyses, FitProblemError> {
        let predictions = match &built.evaluation {
            Ok(evaluation) => {
                let (subtracted, rows) = predictions_request(evaluation, true);
                let (simulated, _) = predictions_request(evaluation, false);
                (Ok((subtracted, simulated)), rows)
            }
            Err(error) => (Err(error.clone()), Vec::new()),
        };
        let likelihood_offset = if document.settings.objective == Objective::LeastSquares {
            0.0
        } else {
            likelihood_offset(document)
        };
        let prior_offset = if document.settings.objective == Objective::Posterior {
            prior_offset(document, &built.cost.request)?
        } else {
            0.0
        };
        let (length, constants) = constant_rows(document, &built.cost);
        Ok(Analyses {
            subjects: None,
            length,
            constants,
            document: document.clone(),
            cost: built.cost.clone(),
            evaluation: built.evaluation.clone(),
            predictions: predictions.0,
            prediction_rows: predictions.1,
            factors: crate::build::factors_of(document),
            likelihood_offset,
            prior_offset,
        })
    }

    /// The document.
    #[must_use]
    pub fn document(&self) -> &FitProblem {
        &self.document
    }

    /// The request a source evaluates for `of`.
    ///
    /// # Errors
    ///
    /// The error of an evaluation which is no request of the engine, for every request but the
    /// one of the cost.
    pub fn request(&self, of: Of) -> Result<&FitRequest, FitProblemError> {
        match of {
            Of::Cost => Ok(&self.cost.request),
            Of::Evaluation => self
                .evaluation
                .as_ref()
                .map(|planned| &planned.request)
                .map_err(Clone::clone),
            Of::Predictions => self
                .predictions
                .as_ref()
                .map(|(subtracted, _)| subtracted)
                .map_err(Clone::clone),
            Of::Simulated => self
                .predictions
                .as_ref()
                .map(|(_, simulated)| simulated)
                .map_err(Clone::clone),
            Of::Subjects => self.subjects.as_ref().map(|s| &s.request).ok_or_else(|| {
                FitProblemError::analysis(
                    "the analyses of the document were prepared for no variability",
                )
            }),
        }
    }

    /// The analyses prepared for the subjects of a variability, which a predictive check of it
    /// reads ([`Of::Subjects`]); the models are the ones the document was built against.
    ///
    /// # Errors
    ///
    /// The evaluation which is no request, a variability sbmlsim refuses, and a factor of a
    /// target the predictive check does not scale (kind `unsupported`, naming it): a target
    /// which a simulation of the document sets, one of no value of its model and one of several
    /// models of other values.
    pub fn with_variability(
        &self,
        models: &[crate::ModelInput],
        variability: &Variability,
    ) -> Result<Analyses, FitProblemError> {
        let simulated = self.request(Of::Simulated)?;
        let subjects = predictive::subjects_of(&self.document, models, simulated, variability)?;
        let mut analyses = self.clone();
        analyses.subjects = Some(subjects);
        Ok(analyses)
    }

    /// The subjects of the variability the analyses were prepared for.
    pub(crate) fn subjects(&self) -> Option<&predictive::Subjects> {
        self.subjects.as_ref()
    }

    /// The point of the search space of the engine of a subject of the request of the subjects,
    /// which searches every parameter on the linear scale: the values of the targets of the
    /// parameters times the factors of the subject, and then the value of the model of every
    /// other target times its factor.
    pub(crate) fn subject_point(
        &self,
        values: &[f64],
        factors: &[f64],
        subjects: &predictive::Subjects,
    ) -> Vec<f64> {
        // the value of the target of a parameter, `x * factor` of its unit, then times the
        // factor of the subject, as sbmlsim's `evaluated_plan` and `Plan.scaled` compute it
        let mut point: Vec<f64> = values
            .iter()
            .zip(&self.factors)
            .map(|(value, unit)| value * unit)
            .collect();
        for (of, factor) in subjects.of.iter().zip(factors) {
            match of {
                predictive::SubjectTarget::Parameters(parameters) => {
                    for &p in parameters {
                        point[p] *= factor;
                    }
                }
                predictive::SubjectTarget::Value(value) => point.push(value * factor),
            }
        }
        point
    }

    /// The predictions of every mapping of the rows of a request of the predictions.
    pub(crate) fn predictions_of(&self, rows: &[f64]) -> Vec<Vec<f64>> {
        let mut predictions: Vec<Vec<f64>> = self
            .document
            .mappings
            .iter()
            .map(|m| vec![f64::NAN; m.data.y.len()])
            .collect();
        for (value, row) in rows.iter().zip(&self.prediction_rows) {
            predictions[row.mapping][row.measurement] =
                if row.log { libm::exp(*value) } else { *value };
        }
        predictions
    }

    /// The evaluated mappings, in their order.
    pub(crate) fn evaluated(&self) -> Result<Vec<usize>, FitProblemError> {
        let evaluation = self.evaluation.as_ref().map_err(Clone::clone)?;
        Ok(evaluation.mappings.iter().map(|b| b.mapping).collect())
    }

    /// The planned request of the cost, with its models.
    #[must_use]
    pub fn cost(&self) -> &Planned {
        &self.cost
    }

    /// The planned request of the evaluation, with its models, which the requests of the
    /// predictions share.
    ///
    /// # Errors
    ///
    /// Why the evaluated data is no request of the engine.
    pub fn evaluation(&self) -> Result<&Planned, FitProblemError> {
        self.evaluation.as_ref().map_err(Clone::clone)
    }

    /// The values of a parameter set in the order of the parameters of the document.
    ///
    /// # Errors
    ///
    /// A parameter the set has no value of.
    pub fn values_of(&self, set: &ParameterSet) -> Result<Vec<f64>, FitProblemError> {
        self.document
            .parameters
            .iter()
            .map(|p| {
                set.values.get(&p.id).copied().ok_or_else(|| {
                    FitProblemError::analysis(format!(
                        "'{}': the parameter set '{}' has no value of the parameter '{}'.",
                        self.document.id, set.sid, p.id
                    ))
                })
            })
            .collect()
    }

    /// The point of the search space of the problem of values of the parameters, sbmlsim's
    /// `to_scale`.
    #[must_use]
    pub fn to_scale(&self, values: &[f64]) -> Vec<f64> {
        self.document
            .parameters
            .iter()
            .zip(values)
            .map(|(p, &v)| to_scale(p.scale, v))
            .collect()
    }

    /// The values of the parameters of a point of the search space of the problem, sbmlsim's
    /// `from_scale`.
    #[must_use]
    pub fn from_scale(&self, x: &[f64]) -> Vec<f64> {
        self.document
            .parameters
            .iter()
            .zip(x)
            .map(|(p, &x)| from_scale(p.scale, x))
            .collect()
    }

    /// The bounds of the parameters in the search space of the problem.
    #[must_use]
    pub fn scaled_bounds(&self) -> (Vec<f64>, Vec<f64>) {
        let parameters = &self.document.parameters;
        (
            parameters
                .iter()
                .map(|p| to_scale(p.scale, p.lower))
                .collect(),
            parameters
                .iter()
                .map(|p| to_scale(p.scale, p.upper))
                .collect(),
        )
    }

    /// The point of the search space of the engine of a point of the problem: the engine
    /// searches the entity of the model on the scale of the parameter, the value of the
    /// parameter times its factor into the unit of its target.
    #[must_use]
    pub fn engine_point(&self, x: &[f64]) -> Vec<f64> {
        self.document
            .parameters
            .iter()
            .zip(x)
            .zip(&self.factors)
            .map(|((p, &x), &factor)| {
                if factor == 1.0 {
                    x
                } else {
                    to_scale(p.scale, from_scale(p.scale, x) * factor)
                }
            })
            .collect()
    }

    /// The derivative of the point of the engine in the point of the problem, per parameter:
    /// the factor of a parameter searched on the linear scale, one on a logarithmic scale.
    fn column_factors(&self) -> Vec<f64> {
        self.document
            .parameters
            .iter()
            .zip(&self.factors)
            .map(|(p, &factor)| if p.scale == Scale::Lin { factor } else { 1.0 })
            .collect()
    }

    /// The residual vectors of the problem of points of its search space, as one call of the
    /// source: the rows of the curves of the training data in the order of the mappings and
    /// then the rows of the priors, sbmlsim's `OptimizationProblem.residuals`.
    pub(crate) fn residual_vectors(
        &self,
        source: &mut dyn Source,
        xs: &[Vec<f64>],
    ) -> Result<Vec<Vec<f64>>, Miss> {
        let points: Vec<Vec<f64>> = xs.iter().map(|x| self.engine_point(x)).collect();
        let rows = source.residuals(Of::Cost, &points)?;
        rows.iter().map(|rows| self.placed(rows)).collect()
    }

    /// The rows of the request of the cost in the places of the residual vector.
    fn placed(&self, rows: &[f64]) -> Result<Vec<f64>, Miss> {
        if rows.len() != self.cost.rows.len() {
            return Err(Miss::Failed(FitProblemError::analysis(format!(
                "'{}': the source answered {} rows of the {} of the request of the cost",
                self.document.id,
                rows.len(),
                self.cost.rows.len()
            ))));
        }
        let mut placed = vec![0.0; self.length];
        for (row, &at) in self.cost.rows.iter().enumerate() {
            placed[at] = rows[row];
        }
        for &(at, value) in &self.constants {
            placed[at] = value;
        }
        Ok(placed)
    }

    /// The number of the rows of the priors, the last ones of the residual vector.
    fn prior_rows(&self) -> usize {
        self.cost.priors
    }

    /// The constant of the cost, the offsets of a likelihood and of the priors.
    fn offset(&self) -> f64 {
        self.likelihood_offset + self.prior_offset
    }

    /// The cost of a residual vector, half the sum of its squares less the constant of the
    /// cost, sbmlsim's `cost_least_square`.
    pub(crate) fn cost_of(&self, residuals: &[f64]) -> f64 {
        0.5 * sbmlsim_stats::numpy::numpy_sum(residuals.len(), |i| residuals[i] * residuals[i])
            - self.offset()
    }

    /// The residuals of the data at a point of the problem, without the ones of the priors,
    /// the cost of the data (half their sum of squares less the offset of a likelihood) and
    /// the number of the data points, sbmlsim's `fisher.data_residuals`.
    pub(crate) fn data_residuals(
        &self,
        source: &mut dyn Source,
        x: &[f64],
    ) -> Result<(Vec<f64>, f64, u64), Miss> {
        let mut residuals = self
            .residual_vectors(source, std::slice::from_ref(&x.to_vec()))?
            .remove(0);
        residuals.truncate(residuals.len() - self.prior_rows());
        let cost = 0.5
            * sbmlsim_stats::numpy::numpy_sum(residuals.len(), |i| residuals[i] * residuals[i])
            - self.likelihood_offset;
        let mut n = residuals.len() as u64;
        if self.document.settings.objective != Objective::LeastSquares {
            n /= 2;
        }
        Ok((residuals, cost, n))
    }

    /// The jacobian of the forward sensitivities of the residuals of the data at a point of the
    /// problem, row major, one column per parameter in the search space of the problem.
    pub(crate) fn sensitivity_jacobian(
        &self,
        source: &mut dyn Source,
        x: &[f64],
    ) -> Result<Vec<f64>, Miss> {
        let k = self.document.parameters.len();
        let rows = self.cost.rows.len();
        let jacobian = source.sensitivities(&self.engine_point(x))?;
        let data = self.length - self.prior_rows();
        if jacobian.len() != rows * k {
            return Err(Miss::Failed(FitProblemError::analysis(format!(
                "'{}': the engine answered a jacobian of {} values for {rows} rows and {k} \
                 parameters",
                self.document.id,
                jacobian.len()
            ))));
        }
        let columns = self.column_factors();
        let mut placed = vec![0.0; data * k];
        for (row, &at) in self.cost.rows.iter().enumerate() {
            if at >= data {
                continue;
            }
            for c in 0..k {
                placed[at * k + c] = jacobian[row * k + c] * columns[c];
            }
        }
        Ok(placed)
    }

    /// The evaluation of every evaluated mapping at a point of the problem: per mapping the
    /// residuals of its data, as sbmlsim's `residuals_weighted` of the complete data, and its
    /// predictions at its data of the request `of` ([`Of::Predictions`] or
    /// [`Of::Simulated`]).
    pub(crate) fn evaluate(
        &self,
        source: &mut dyn Source,
        x: &[f64],
        of: Of,
        residuals: bool,
    ) -> Result<Evaluated, Miss> {
        let evaluation = self
            .evaluation
            .as_ref()
            .map_err(|e| Miss::Failed(e.clone()))?;
        self.request(of)?;
        let point = self.engine_point(x);
        let mappings = &self.document.mappings;
        let mut weighted: Vec<Vec<f64>> = mappings.iter().map(|_| Vec::new()).collect();
        if residuals {
            let rows = source
                .residuals(Of::Evaluation, std::slice::from_ref(&point))?
                .remove(0);
            if rows.len() != evaluation.rows.len() {
                return Err(Miss::Failed(FitProblemError::analysis(format!(
                    "'{}': the source answered {} rows of the {} of the request of the \
                     evaluation",
                    self.document.id,
                    rows.len(),
                    evaluation.rows.len()
                ))));
            }
            let length = evaluation.rows.iter().max().map_or(0, |at| at + 1);
            let mut placed = vec![0.0; length];
            for (row, &at) in evaluation.rows.iter().enumerate() {
                placed[at] = rows[row];
            }
            for block in &evaluation.mappings {
                weighted[block.mapping] =
                    placed[block.start..block.start + block.measurements].to_vec();
            }
        }
        let rows = source
            .residuals(of, std::slice::from_ref(&point))?
            .remove(0);
        let predictions = self.predictions_of(&rows);
        Ok(Evaluated {
            weighted,
            predictions,
            evaluated: evaluation.mappings.iter().map(|b| b.mapping).collect(),
        })
    }

    /// The units of the parameters, the resolved unit of a parameter and else its unit.
    pub(crate) fn units(&self) -> Vec<String> {
        self.document
            .parameters
            .iter()
            .map(|p| {
                p.resolved_unit
                    .clone()
                    .or_else(|| p.unit.clone())
                    .unwrap_or_default()
            })
            .collect()
    }

    /// The names of the scales of the parameters, sbmlsim's `ParameterScaleType`.
    pub(crate) fn scale_names(&self) -> Vec<String> {
        self.document
            .parameters
            .iter()
            .map(|p| scale_name(p.scale).to_string())
            .collect()
    }
}

/// The factor of every parameter of a document into the unit of its target, which turns the
/// values of the parameters of a fit in the units of the model into their units.
#[must_use]
pub fn factors(document: &FitProblem) -> Vec<f64> {
    crate::build::factors_of(document)
}

/// The evaluation of the mappings at a point, see [`Analyses::evaluate`].
#[derive(Clone, Debug)]
pub(crate) struct Evaluated {
    /// Per mapping the residuals of its data, empty for a mapping which is not evaluated.
    pub weighted: Vec<Vec<f64>>,
    /// Per mapping its predictions at its data.
    pub predictions: Vec<Vec<f64>>,
    /// The evaluated mappings, in their order.
    pub evaluated: Vec<usize>,
}

/// The name of a scale, sbmlsim's `ParameterScaleType`.
pub(crate) fn scale_name(scale: Scale) -> &'static str {
    match scale {
        Scale::Lin => "LINEAR",
        Scale::Log => "LOG",
        Scale::Log10 => "LOG10",
    }
}

/// A value on a scale, numpy's `log` and `log10` of it.
pub(crate) fn to_scale(scale: Scale, value: f64) -> f64 {
    match scale {
        Scale::Lin => value,
        Scale::Log => libm::log(value),
        Scale::Log10 => libm::log10(value),
    }
}

/// The value of a point on a scale, numpy's `exp` and `10 ** x` of it.
pub(crate) fn from_scale(scale: Scale, x: f64) -> f64 {
    match scale {
        Scale::Lin => x,
        Scale::Log => libm::exp(x),
        Scale::Log10 => libm::pow(10.0, x),
    }
}

/// A text as python writes it in a list, its `repr`.
pub(crate) fn repr(text: &str) -> String {
    if text.contains('\'') && !text.contains('"') {
        format!("\"{text}\"")
    } else {
        format!("'{}'", text.replace('\'', "\\'"))
    }
}

/// The request of the predictions of the request of the evaluation: every curve compares its
/// column with zero, of the noise and the weight one, without a likelihood, a loss and priors,
/// so its residuals are what it reads at its data; the baseline subtracted with `baseline`
/// where the curve subtracts it. A curve of a log kind reads the logarithm of the prediction,
/// which [`PredictionRow::log`] marks.
fn predictions_request(evaluation: &Planned, baseline: bool) -> (FitRequest, Vec<PredictionRow>) {
    let mut request = evaluation.request.clone();
    request.priors = Vec::new();
    request.prior_correlation = None;
    request.loss = None;
    request.identifiability = None;
    let mut rows = Vec::new();
    let mut offset = 0;
    for curve in &mut request.curves {
        let n = curve.values.len();
        let log = curve.likelihood.as_ref().is_some_and(|l| {
            matches!(l.distribution, NoiseKind::LogNormal | NoiseKind::LogLaplace)
        });
        let width = if curve.likelihood.is_some() { 2 * n } else { n };
        for j in 0..n {
            let at = evaluation.rows[offset + j];
            let block = mapping_of(&evaluation.mappings, at);
            rows.push(PredictionRow {
                mapping: block.mapping,
                measurement: at - block.start,
                log,
            });
        }
        offset += width;
        curve.values = vec![0.0; n];
        curve.noise = Some(vec![1.0; n]);
        curve.weight = 1.0;
        curve.likelihood = None;
        curve.baseline = baseline && curve.baseline;
    }
    (request, rows)
}

/// The length of the residual vector of the problem and its rows which the request of the cost
/// does not send: the residual of the scale of a noise the fit does not move, `sqrt(max(2 t + c,
/// 0))` of sbmlsim's `likelihood_residuals` with the scale `s` of the noise of the curve of its
/// measurement, `t = ln(s) (+ ln(m) of a log kind) + ln(2 pi) / 2` and the offset `c` of the
/// measurement.
fn constant_rows(document: &FitProblem, cost: &Planned) -> (usize, Vec<(usize, f64)>) {
    let likelihood = document.settings.objective != Objective::LeastSquares;
    let data: usize = cost
        .mappings
        .iter()
        .map(|b| b.measurements * if likelihood { 2 } else { 1 })
        .sum();
    let length = data + cost.priors;
    if !likelihood {
        return (length, Vec::new());
    }
    // the curve and the measurement of every row of the data of the request, by its position
    let mut noise_at: Vec<Option<f64>> = vec![None; length];
    let mut offset = 0;
    for curve in &cost.request.curves {
        let n = curve.values.len();
        for j in 0..n {
            let at = cost.rows[offset + j];
            noise_at[at] = curve.noise.as_ref().map(|noise| noise[j]);
        }
        offset += if curve.likelihood.is_some() { 2 * n } else { n };
    }
    let sent: std::collections::HashSet<usize> = cost.rows.iter().copied().collect();
    let mut constants = Vec::new();
    for block in &cost.mappings {
        let mapping = &document.mappings[block.mapping];
        let kind = mapping.noise.distribution;
        let log = matches!(kind, NoiseKind::LogNormal | NoiseKind::LogLaplace);
        for i in 0..block.measurements {
            let at = block.start + block.measurements + i;
            if sent.contains(&at) {
                continue;
            }
            let Some(s) = noise_at[block.start + i] else {
                continue;
            };
            let m = mapping.data.y[i];
            let mut term = libm::log(s);
            if log {
                term += libm::log(m);
            }
            term += match kind {
                NoiseKind::Normal | NoiseKind::LogNormal => sbmlsim_fit::LN_2PI_HALF,
                NoiseKind::Laplace | NoiseKind::LogLaplace => sbmlsim_fit::LN_2,
            };
            let mut c = sbmlsim_fit::LIKELIHOOD_OFFSET;
            if log {
                let log_m = libm::log(m);
                if log_m.is_finite() {
                    c += (-2.0 * log_m).max(0.0);
                }
            }
            constants.push((at, libm::sqrt((2.0 * term + c).max(0.0))));
        }
    }
    (length, constants)
}

/// The block of the mapping of a position of the data of a residual vector.
fn mapping_of(mappings: &[MappingRows], at: usize) -> &MappingRows {
    mappings
        .iter()
        .find(|b| b.start <= at && at < b.start + b.measurements)
        .expect("a row of the data of a curve is in the block of its mapping")
}

/// Half the offsets of the scale rows of the likelihood of the training data, sbmlsim's
/// `likelihood_offsets` summed as `_likelihood_terms` sums them.
fn likelihood_offset(document: &FitProblem) -> f64 {
    let mut total = 0.0;
    for mapping in &document.mappings {
        if mapping.kind != Kind::Training {
            continue;
        }
        let log = matches!(
            mapping.noise.distribution,
            NoiseKind::LogNormal | NoiseKind::LogLaplace
        );
        let y = &mapping.data.y;
        let offsets: Vec<f64> = y
            .iter()
            .map(|&m| {
                let mut offset = sbmlsim_fit::LIKELIHOOD_OFFSET;
                if log {
                    let log_m = libm::log(m);
                    if log_m.is_finite() {
                        offset += (-2.0 * log_m).max(0.0);
                    }
                }
                offset
            })
            .collect();
        total += 0.5 * sbmlsim_stats::numpy::numpy_sum(offsets.len(), |i| offsets[i]);
    }
    total
}

/// The constant of the cost of the priors, sbmlsim's `JointPrior.offset`: half the offset of
/// the row of every independent prior and, of the correlated ones, half the offsets of their
/// logarithmic rows less the normalization of their multivariate normal.
fn prior_offset(document: &FitProblem, request: &FitRequest) -> Result<f64, FitProblemError> {
    let mut offset = 0.0;
    for prior in &request.priors {
        offset += 0.5 * prior.offset;
    }
    if let Some(correlation) = &request.prior_correlation {
        let offsets = &correlation.offsets;
        offset += 0.5 * sbmlsim_stats::numpy::numpy_sum(offsets.len(), |i| offsets[i])
            - crate::priors::correlated_constant(document)?;
    }
    Ok(offset)
}
