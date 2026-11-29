//! The problem of a document on the batch of the engine: one handle of everything a host which
//! keeps its own optimizer or its own reports reads of a fit, natively (the python class
//! `sbmlsim_core.fitproblem.DocumentProblem`).
//!
//! A [`DocumentProblem`] is built once from a document and its models: the requests of the
//! document ([`crate::build`]), the analyses prepared on them ([`Analyses`]) and the problems of
//! the engine of every request, resolved on their first use ([`Engines`]). It answers
//!
//! - the residual vector of the problem at points of its search space, the scale rows of a
//!   likelihood and the rows of the priors in their places ([`DocumentProblem::residuals`]), its
//!   cost and the constant of the cost ([`DocumentProblem::offset`]);
//! - the jacobian of the residuals of the data, of the forward sensitivities where the problem
//!   has them and else of the central differences ([`DocumentProblem::jacobian`]), why it has no
//!   sensitivities ([`DocumentProblem::refused_jacobian`]), and the jacobian an optimizer steps
//!   with ([`DocumentProblem::optimizer_jacobian`]);
//! - the evaluation of every evaluated mapping, its predictions and its residuals
//!   ([`DocumentProblem::evaluate`]), and the curve of every evaluated mapping over the output
//!   of the simulation of its group, the curves of a report ([`DocumentProblem::curves`]);
//! - the predictions of a subject whose inputs are the ones of the simulations times factors
//!   ([`DocumentProblem::subject_predictions`]);
//! - the analyses of the document and its fit, on the same problems ([`DocumentProblem::analyses`],
//!   [`DocumentProblem::fit`]).
//!
//! The points of one call are one batch of the engine, so every answer is the same whatever the
//! number of threads. What the handle cannot answer is refused naming it.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use sbmlsim_abi::SimulationRequest;
use sbmlsim_fit::{FitRequest, Observe, OnRun, Reduction, Stop, fit_reporting_models_hosted};
use sbmlsim_sampling::datum::Datum;
use sbmlsim_scan::Ordered;
use serde::Serialize;

use crate::analyses::{
    Analyses, AnalysisAnswer, AnalysisRequest, JacobianOf, Miss, Of, ParameterSet, Rows, Source,
    Variability, constant_rows, jacobian_of, mapping_offset, run_analyses,
};
use crate::derive::DocumentDerive;
use crate::document::{FitProblem, Objective, Observation};
use crate::native::{DocumentFit, DocumentFitError, Engines, LoadedModels};
use crate::{FitOptions, FitProblemError, ModelInput, Options, build_with};

/// The jacobian of the residuals of the data at a point and where it comes from.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DataJacobian {
    /// Row major, a column per parameter in the search space of the problem.
    pub values: Vec<f64>,
    /// The rows, the residuals of the data (without the rows of the priors).
    pub rows: usize,
    /// `sensitivities` or `central_differences`.
    pub jacobian_of: &'static str,
    /// The relative step of the central differences, zero for the sensitivities.
    pub step: f64,
}

/// The evaluation of an evaluated mapping at a point, sbmlsim's complete data of a mapping.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MappingEvaluation {
    /// The mapping, its position in the mappings of the document.
    pub mapping: usize,
    /// The predictions at its data with the baseline subtracted where the residuals are the
    /// ones to the baseline (sbmlsim's `y_obsip`).
    pub predictions: Vec<f64>,
    /// The predictions as they are simulated (sbmlsim's `predictions`).
    pub simulated: Vec<f64>,
    /// The residuals of its data, through the weights, the noise and the loss (sbmlsim's
    /// `residuals_weighted`).
    pub weighted: Vec<f64>,
    /// The residuals of the scale of its noise of a likelihood, `None` for least squares.
    pub scale: Option<Vec<f64>>,
    /// Half the offsets of those scale rows, which its cost subtracts, zero for least squares.
    pub offset: f64,
}

/// The curve of an evaluated mapping over the output of the simulation of its group.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MappingCurve {
    /// The mapping, its position in the mappings of the document.
    pub mapping: usize,
    /// The x of the curve: the time of every row of the output of a timecourse (shifted as the
    /// data), the values of the dimension at every point of a curve over a dimension, `NaN` of
    /// a value per simulation; empty where the curve is refused.
    pub x: Vec<f64>,
    /// The y at every x, the prediction as it is simulated.
    pub y: Vec<f64>,
    /// Why the mapping has no curve, `None` for one which has; a host draws its predictions at
    /// its data instead.
    pub refused: Option<String>,
}

/// The curve of a mapping over the points of a dimension: the mapping, the values of the
/// dimension and the predictions there.
type DimensionCurve = (usize, Vec<f64>, Vec<f64>);

/// The problem of a document on the batch of the engine, see the module.
pub struct DocumentProblem {
    analyses: Analyses,
    inputs: Vec<ModelInput>,
    cost: LoadedModels,
    evaluation: Option<LoadedModels>,
    threads: Option<usize>,
    observe: Option<Arc<Observe>>,
    derive: Option<Arc<DocumentDerive>>,
    engines: Mutex<Engines>,
    /// The problem of the predictions at every point of a curve over a dimension, resolved on
    /// the first curves.
    probe: Mutex<Option<Result<sbmlsim_fit::Problem, FitProblemError>>>,
}

impl std::fmt::Debug for DocumentProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DocumentProblem")
            .field("id", &self.analyses.document().id)
            .finish_non_exhaustive()
    }
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The error of a miss of the batch, which tells every evaluation.
fn failed(miss: Miss) -> FitProblemError {
    match miss {
        Miss::Failed(error) => error,
        Miss::Pending => {
            FitProblemError::analysis("the engine of the batch left an evaluation of it untold")
        }
    }
}

impl DocumentProblem {
    /// The problem of a document against its models (`models`, as [`crate::build`] reads them)
    /// with the loaded models of the fit of its request of the cost and of its request of the
    /// evaluation (`None` where the evaluation is no request), the threads of the batch and the
    /// functions of the host: the one of the observables of the host (`Custom`) and the one of
    /// the derived values of its groups (`derived`, the hybridizations of sbmlsim).
    ///
    /// The problem of the cost is resolved here, so a problem the engine does not fit is
    /// refused when it is built and not at its first evaluation: its gaps, and a document which
    /// derives values of the host without a function which derives them.
    ///
    /// # Errors
    ///
    /// The errors of [`crate::build`] (a document which cannot be planned, its gaps) and of the
    /// problem of the cost.
    pub fn new(
        document: &FitProblem,
        models: &[ModelInput],
        cost: LoadedModels,
        evaluation: Option<LoadedModels>,
        threads: Option<usize>,
        observe: Option<Arc<Observe>>,
        derive: Option<Arc<DocumentDerive>>,
    ) -> Result<DocumentProblem, FitProblemError> {
        let built = crate::build(document, models)?;
        let analyses = Analyses::new(document, &built)?;
        let mut engines = Self::engines_of(
            &analyses,
            &cost,
            evaluation.as_ref(),
            threads,
            observe.clone(),
            derive.clone(),
        );
        engines.problem(Of::Cost).map_err(failed)?;
        Ok(DocumentProblem {
            analyses,
            inputs: models.to_vec(),
            cost,
            evaluation,
            threads,
            observe,
            derive,
            engines: Mutex::new(engines),
            probe: Mutex::new(None),
        })
    }

    fn engines_of(
        analyses: &Analyses,
        cost: &LoadedModels,
        evaluation: Option<&LoadedModels>,
        threads: Option<usize>,
        observe: Option<Arc<Observe>>,
        derive: Option<Arc<DocumentDerive>>,
    ) -> Engines {
        let engines = Engines::new(
            analyses,
            cost.clone(),
            evaluation.cloned(),
            threads,
            observe,
        );
        match derive {
            Some(derive) => engines.with_derive(derive),
            None => engines,
        }
    }

    /// The analyses the problem answers from.
    #[must_use]
    pub fn prepared(&self) -> &Analyses {
        &self.analyses
    }

    /// The document.
    #[must_use]
    pub fn document(&self) -> &FitProblem {
        self.analyses.document()
    }

    /// The length of the residual vector of the problem.
    #[must_use]
    pub fn n_residuals(&self) -> usize {
        self.analyses.length()
    }

    /// The number of the rows of the priors, the last ones of the residual vector.
    #[must_use]
    pub fn prior_rows(&self) -> usize {
        self.analyses.prior_rows()
    }

    /// The constant of the cost: half the offsets of the scale rows of a likelihood and the
    /// constant of the priors of a posterior, sbmlsim's `_cost_offset`.
    #[must_use]
    pub fn offset(&self) -> f64 {
        self.analyses.offset()
    }

    /// The residual vectors of points of the search space of the problem (sbmlsim's
    /// `OptimizationProblem.residuals`), one batch of the engine, each with whether an
    /// integration of a condition of it failed (its rows of that condition are then the
    /// residuals of a failure).
    ///
    /// # Errors
    ///
    /// An error of the engine or of the functions of the host.
    pub fn residuals(&self, xs: &[Vec<f64>]) -> Result<Vec<Rows>, FitProblemError> {
        let mut engines = locked(&self.engines);
        self.analyses
            .residual_vectors(&mut *engines, xs)
            .map_err(failed)
    }

    /// The cost of points, half the sum of the squares of their residuals less the constant of
    /// the cost (sbmlsim's `cost_least_square`), infinite for a point whose evaluation failed.
    ///
    /// # Errors
    ///
    /// As [`DocumentProblem::residuals`].
    pub fn cost(&self, xs: &[Vec<f64>]) -> Result<Vec<f64>, FitProblemError> {
        Ok(self
            .residuals(xs)?
            .iter()
            .map(|rows| {
                if rows.failed {
                    f64::INFINITY
                } else {
                    self.analyses.cost_of(&rows.values)
                }
            })
            .collect())
    }

    /// The residuals of the data at a point without the rows of the priors, their cost (less
    /// the offset of a likelihood), the number of the data points and whether the evaluation
    /// failed, sbmlsim's `fisher.data_residuals`.
    ///
    /// # Errors
    ///
    /// As [`DocumentProblem::residuals`].
    pub fn data_residuals(&self, x: &[f64]) -> Result<(Vec<f64>, f64, u64, bool), FitProblemError> {
        let mut engines = locked(&self.engines);
        self.analyses
            .data_residuals(&mut *engines, x)
            .map_err(failed)
    }

    /// The jacobian of the residuals of the data at a point of the search space of the problem,
    /// sbmlsim's `_jacobian_of`: of the forward sensitivities where the problem has them
    /// (`JacobianOf::Auto` without a step), else of the central differences of the residuals
    /// at the relative `step` (the cube root of the relative tolerance without one).
    ///
    /// # Errors
    ///
    /// The sensitivities asked for (`JacobianOf::Sensitivities`) of a problem which has none,
    /// naming why, a failed simulation of a point of the differences, and the errors of the
    /// engine.
    pub fn jacobian(
        &self,
        x: &[f64],
        step: Option<f64>,
        of: JacobianOf,
    ) -> Result<DataJacobian, FitProblemError> {
        let rows = self.analyses.length() - self.analyses.prior_rows();
        let mut engines = locked(&self.engines);
        let jacobian =
            jacobian_of(&self.analyses, &mut *engines, x, rows, step, of).map_err(failed)?;
        Ok(DataJacobian {
            values: jacobian.values,
            rows: jacobian.rows,
            jacobian_of: if jacobian.sensitivities {
                "sensitivities"
            } else {
                "central_differences"
            },
            step: jacobian.step,
        })
    }

    /// Why the problem has no jacobian of the forward sensitivities, `None` for a problem which
    /// has one: a curve whose derivative the engine does not carry, a condition which carries
    /// none, a curve of the host or a value the host derives.
    #[must_use]
    pub fn refused_jacobian(&self) -> Option<String> {
        locked(&self.engines).refused_sensitivities()
    }

    /// The jacobian an optimizer of the problem steps with at a point of its search space, in
    /// the places of the whole residual vector (`n_residuals * parameters`, row major): the
    /// forward sensitivities or the forward differences of the problem of the cost of the
    /// engine (`Problem::optimizer_jacobian`), which is also the jacobian of a problem which
    /// has no jacobian of the engine; a row which the request does not send (the scale of a
    /// noise the fit does not move) is zero.
    ///
    /// # Errors
    ///
    /// The errors of the engine.
    pub fn optimizer_jacobian(&self, x: &[f64]) -> Result<Vec<f64>, FitProblemError> {
        let point = self.analyses.engine_point(x);
        let k = x.len();
        let mut engines = locked(&self.engines);
        let problem = engines.problem(Of::Cost).map_err(failed)?;
        let jacobian = problem
            .optimizer_jacobian(&point)
            .map_err(|e| FitProblemError::analysis(e.to_string()))?;
        let columns = self.analyses.column_factors();
        let mut placed = vec![0.0; self.analyses.length() * k];
        for (row, &at) in self.analyses.cost().rows.iter().enumerate() {
            for c in 0..k {
                placed[at * k + c] = jacobian[row * k + c] * columns[c];
            }
        }
        Ok(placed)
    }

    /// The evaluation of every evaluated mapping at a point of the search space of the problem
    /// (sbmlsim's complete data of `residuals`), in the order of the mappings.
    ///
    /// # Errors
    ///
    /// The evaluation which is no request (the reason of the build), a failed simulation, whose
    /// complete data cannot be evaluated, and the errors of the engine.
    pub fn evaluate(&self, x: &[f64]) -> Result<Vec<MappingEvaluation>, FitProblemError> {
        let evaluation = self.analyses.evaluation()?;
        let document = self.analyses.document();
        let likelihood = document.settings.objective != Objective::LeastSquares;
        let point = self.analyses.engine_point(x);
        let mut engines = locked(&self.engines);
        let of = |engines: &mut Engines, of: Of| -> Result<Rows, FitProblemError> {
            let rows = engines
                .residuals(of, std::slice::from_ref(&point))
                .map_err(failed)?
                .remove(0);
            if rows.failed {
                return Err(FitProblemError::analysis(format!(
                    "'{}': the simulations at the point {x:?} failed (an integration of a \
                     condition failed), so the complete data of a failed simulation cannot be \
                     evaluated.",
                    document.id
                )));
            }
            Ok(rows)
        };
        let rows = of(&mut engines, Of::Evaluation)?.values;
        let (length, constants) = constant_rows(document, evaluation);
        let mut placed = vec![0.0; length];
        for (row, &at) in evaluation.rows.iter().enumerate() {
            placed[at] = rows[row];
        }
        for (at, value) in constants {
            placed[at] = value;
        }
        let predictions = self
            .analyses
            .predictions_of(&of(&mut engines, Of::Predictions)?.values);
        let simulated = self
            .analyses
            .predictions_of(&of(&mut engines, Of::Simulated)?.values);
        Ok(evaluation
            .mappings
            .iter()
            .map(|block| {
                let n = block.measurements;
                let data = &placed[block.start..block.start + n];
                MappingEvaluation {
                    mapping: block.mapping,
                    predictions: predictions[block.mapping].clone(),
                    simulated: simulated[block.mapping].clone(),
                    weighted: data.to_vec(),
                    scale: likelihood
                        .then(|| placed[block.start + n..block.start + 2 * n].to_vec()),
                    offset: if likelihood {
                        mapping_offset(document, block.mapping)
                    } else {
                        0.0
                    },
                }
            })
            .collect())
    }

    /// The curve of every evaluated mapping at a point of the search space of the problem over
    /// the output of the simulation of its group, from the conditions and the values its
    /// residuals read (the values of the parameters, the derived values of the conditions and of
    /// the host, the pins and the fixed values), the curves of a report, in the order of the
    /// mappings:
    ///
    /// - a timecourse which reads a column of its condition: the column over every finite time
    ///   of the own output of the simulation of its group (the times of its data and the end at
    ///   its last output time are the ones of the residuals alone), the time shifted as the
    ///   data;
    /// - a curve over a dimension of a scan: its prediction at every point of the dimension;
    /// - a value per simulation: its prediction, at the x `NaN`;
    /// - an observable model with placeholders, whose values are the ones of its measurements:
    ///   its predictions at its data;
    /// - every other curve (a timecourse of reductions, of an observable of the host) is
    ///   refused, naming why, and a host draws its predictions at the data instead.
    ///
    /// # Errors
    ///
    /// As [`DocumentProblem::evaluate`].
    pub fn curves(&self, x: &[f64]) -> Result<Vec<MappingCurve>, FitProblemError> {
        let evaluated = self.evaluate(x)?;
        let evaluation = self.analyses.evaluation()?;
        let document = self.analyses.document();
        let point = self.analyses.engine_point(x);
        let request = &evaluation.request;
        // the curves of every mapping, in the order of the request
        let mut of_mapping: Vec<Vec<usize>> = vec![Vec::new(); document.mappings.len()];
        let mut offset = 0;
        for (c, curve) in request.curves.iter().enumerate() {
            let at = evaluation.rows[offset];
            if let Some(block) = evaluation
                .mappings
                .iter()
                .find(|b| b.start <= at && at < b.start + b.measurements)
            {
                of_mapping[block.mapping].push(c);
            }
            offset += curve.values.len() * if curve.likelihood.is_some() { 2 } else { 1 };
        }
        let mut curves: Vec<MappingCurve> = Vec::with_capacity(evaluated.len());
        // the simulations of the timecourses, one per condition
        let mut wanted: Vec<usize> = Vec::new();
        let mut kinds: Vec<Drawn> = Vec::with_capacity(evaluated.len());
        for mapping in &evaluated {
            let k = mapping.mapping;
            let m = &document.mappings[k];
            let drawn = match m.observation {
                Observation::Scalar => Drawn::Scalar,
                Observation::Dimension => Drawn::Dimension,
                Observation::Timecourse => {
                    let placeholders = m
                        .observable_model
                        .as_ref()
                        .is_some_and(|model| !model.placeholders.is_empty());
                    let first = of_mapping[k].first().map(|&c| &request.curves[c]);
                    match first {
                        _ if placeholders => Drawn::AtData,
                        None => Drawn::Refused("the mapping is no curve of the evaluation".into()),
                        Some(curve) => match timecourse_of(curve) {
                            Ok(()) => {
                                let condition = request
                                    .conditions
                                    .iter()
                                    .position(|c| c.id == curve.condition)
                                    .expect("a condition of every curve");
                                if !wanted.contains(&condition) {
                                    wanted.push(condition);
                                }
                                Drawn::Column {
                                    condition,
                                    column: curve.column.clone(),
                                    log: is_log(document, k),
                                }
                            }
                            Err(reason) => Drawn::Refused(reason),
                        },
                    }
                }
            };
            kinds.push(drawn);
        }
        let tables = self.simulate_curves(&point, &wanted)?;
        let dimension = if kinds.iter().any(|d| matches!(d, Drawn::Dimension)) {
            self.dimension_points(&point)?
        } else {
            Vec::new()
        };
        for (mapping, drawn) in evaluated.iter().zip(kinds) {
            let k = mapping.mapping;
            let m = &document.mappings[k];
            let curve = match drawn {
                Drawn::Scalar => MappingCurve {
                    mapping: k,
                    x: vec![f64::NAN],
                    y: mapping.simulated.iter().take(1).copied().collect(),
                    refused: None,
                },
                Drawn::AtData => MappingCurve {
                    mapping: k,
                    x: m.data.x.clone().unwrap_or_default(),
                    y: mapping.simulated.clone(),
                    refused: None,
                },
                Drawn::Dimension => {
                    let (x, y) = dimension
                        .iter()
                        .find(|(at, ..)| *at == k)
                        .map(|(_, x, y)| (x.clone(), y.clone()))
                        .unwrap_or_default();
                    MappingCurve {
                        mapping: k,
                        x,
                        y,
                        refused: None,
                    }
                }
                Drawn::Column {
                    condition,
                    column,
                    log,
                } => {
                    let at = wanted.iter().position(|&c| c == condition).expect("wanted");
                    match &tables[at] {
                        None => MappingCurve {
                            mapping: k,
                            x: Vec::new(),
                            y: Vec::new(),
                            refused: Some(
                                "the simulation of the own output of its group failed".into(),
                            ),
                        },
                        Some((table, shift)) => column_curve(k, table, &column, log, *shift),
                    }
                }
                Drawn::Refused(reason) => MappingCurve {
                    mapping: k,
                    x: Vec::new(),
                    y: Vec::new(),
                    refused: Some(reason),
                },
            };
            curves.push(curve);
        }
        Ok(curves)
    }

    /// The tables of the own output of the conditions `wanted` at a point of the engine, with
    /// the time shift of every one, `None` for one whose simulation failed.
    fn simulate_curves(
        &self,
        point: &[f64],
        wanted: &[usize],
    ) -> Result<Vec<Option<(sbmlsim_abi::SimulationResult, f64)>>, FitProblemError> {
        if wanted.is_empty() {
            return Ok(Vec::new());
        }
        let evaluation = self.analyses.evaluation()?;
        let mut engines = locked(&self.engines);
        let problem = engines.problem(Of::Evaluation).map_err(failed)?;
        let values = problem
            .condition_values(point)
            .map_err(|e| FitProblemError::analysis(e.to_string()))?;
        let mut requests: Vec<(usize, SimulationRequest)> = Vec::new();
        let mut asked: Vec<Option<usize>> = Vec::with_capacity(wanted.len());
        for &condition in wanted {
            let Some((varying, values)) = &values[condition] else {
                asked.push(None);
                continue;
            };
            let curve = &evaluation.curves[condition];
            let base = curve
                .request
                .as_ref()
                .unwrap_or(&evaluation.request.conditions[condition].request);
            asked.push(Some(requests.len()));
            requests.push((condition, sbmlsim_fit::with_values(base, varying, values)));
        }
        let tables = problem
            .simulate_conditions(&requests)
            .map_err(|e| FitProblemError::analysis(e.to_string()))?;
        Ok(wanted
            .iter()
            .zip(asked)
            .map(|(&condition, at)| {
                let table = at.and_then(|at| tables[at].clone())?;
                Some((table, evaluation.curves[condition].time_shift))
            })
            .collect())
    }

    /// The predictions of every curve over a dimension at every point of its dimension at a
    /// point of the engine: per such mapping its position, the values of the dimension and its
    /// predictions there, as simulated.
    fn dimension_points(&self, point: &[f64]) -> Result<Vec<DimensionCurve>, FitProblemError> {
        let simulated = self.analyses.request(Of::Simulated)?.clone();
        let evaluation = self.analyses.evaluation()?;
        let document = self.analyses.document();
        // the curves over a dimension compare zeros at the values of their points, so their
        // residuals are their predictions at every point
        let mut probe = simulated.clone();
        let mut layout: Vec<(usize, usize, bool)> = Vec::new();
        let mut offset = 0;
        for (curve, original) in probe.curves.iter_mut().zip(&simulated.curves) {
            let at = evaluation.rows[offset];
            let block = evaluation
                .mappings
                .iter()
                .find(|b| b.start <= at && at < b.start + b.measurements)
                .expect("a mapping of every row");
            offset += original.values.len() * if original.likelihood.is_some() { 2 } else { 1 };
            let n = match &mut curve.dimension {
                Some(dimension) => {
                    dimension.x = dimension.values.clone();
                    dimension.values.len()
                }
                None => curve.values.len(),
            };
            curve.values = vec![0.0; n];
            curve.noise = Some(vec![1.0; n]);
            if let Some(after) = &mut curve.after_change {
                after.resize(n, false);
            }
            layout.push((
                block.mapping,
                n,
                original.dimension.is_some() && is_log(document, block.mapping),
            ));
        }
        let mut guard = locked(&self.probe);
        if guard.is_none() {
            *guard = Some(self.problem_of(&probe));
        }
        let problem = match guard.as_ref().expect("resolved above") {
            Ok(problem) => problem,
            Err(error) => return Err(error.clone()),
        };
        let (rows, failed) = problem
            .residuals_failed(std::slice::from_ref(&point.to_vec()))
            .map_err(|e| FitProblemError::analysis(e.to_string()))?
            .remove(0);
        if failed {
            return Err(FitProblemError::analysis(format!(
                "'{}': the simulations of the points of a dimension failed, so its curve cannot \
                 be evaluated.",
                document.id
            )));
        }
        let mut out = Vec::new();
        let mut at = 0;
        for ((mapping, n, log), curve) in layout.into_iter().zip(&simulated.curves) {
            if let Some(dimension) = &curve.dimension {
                let y: Vec<f64> = rows[at..at + n]
                    .iter()
                    .map(|v| if log { libm::exp(*v) } else { *v })
                    .collect();
                out.push((mapping, dimension.values.clone(), y));
            }
            at += n;
        }
        Ok(out)
    }

    /// The problem of the engine of another request of the evaluation of the document, on the
    /// models of the evaluation and with the functions of the host.
    fn problem_of(&self, request: &FitRequest) -> Result<sbmlsim_fit::Problem, FitProblemError> {
        let models = self.evaluation.clone().unwrap_or_default();
        let derive = locked(&self.engines).derive_for(request);
        sbmlsim_fit::problem_of_models_hosted(
            request,
            models,
            self.threads,
            self.observe.clone(),
            derive,
        )
        .map_err(|e| FitProblemError::analysis(e.to_string()))
    }

    /// The predictions of a subject of the mappings `indices` (every evaluated mapping without):
    /// the values of the parameters (in their units) and the factors of the values of targets,
    /// the inputs of the subject relative to the ones of the simulations (sbmlsim's
    /// `predictions(..., factors=)`), as simulated: per mapping of the document its predictions
    /// at its data, `NaN` of a mapping which is not predicted, and whether the simulation of
    /// the subject failed.
    ///
    /// # Errors
    ///
    /// A factor of a target the predictive check does not scale (one a simulation of the
    /// document sets, of no value of its model, of several models of other values), and the
    /// errors of the engine.
    pub fn subject_predictions(
        &self,
        values: &[f64],
        factors: &[(String, f64)],
        indices: Option<&[usize]>,
    ) -> Result<(Vec<Vec<f64>>, bool), FitProblemError> {
        let datum: Datum =
            serde_json::from_value(serde_json::json!({"type": "LogNormal", "cv": 0.1}))
                .map_err(|e| FitProblemError::analysis(format!("a factor of a subject: {e}")))?;
        let variability = Variability {
            factors: Ordered(
                factors
                    .iter()
                    .map(|(target, _)| (target.clone(), datum.clone()))
                    .collect(),
            ),
            covariance: Vec::new(),
            between: None,
        };
        let analyses = self
            .analyses
            .with_variability(&self.inputs, &variability, indices)?;
        let subjects = analyses.subjects().expect("prepared for the variability");
        let ordered: Vec<f64> = subjects
            .targets
            .iter()
            .map(|target| {
                factors
                    .iter()
                    .find(|(t, _)| t == target)
                    .map_or(1.0, |(_, factor)| *factor)
            })
            .collect();
        let point = analyses.subject_point(values, &ordered, subjects);
        let mut engines = Self::engines_of(
            &analyses,
            &self.cost,
            self.evaluation.as_ref(),
            self.threads,
            self.observe.clone(),
            self.derive.clone(),
        );
        let rows = engines
            .residuals(Of::Subjects, std::slice::from_ref(&point))
            .map_err(failed)?
            .remove(0);
        Ok((
            analyses.predictions_by(&rows.values, &subjects.rows),
            rows.failed,
        ))
    }

    /// The analyses of a request of the analyses on the problems of the handle, at its parameter
    /// set or at the values `fitted` of the parameters (in their units, the parameter set
    /// `fit`), see [`run_analyses`].
    ///
    /// # Errors
    ///
    /// What the analyses refuse and their errors.
    pub fn analyses(
        &self,
        request: &AnalysisRequest,
        fitted: Option<&[f64]>,
    ) -> Result<AnalysisAnswer, FitProblemError> {
        let set = fitted.map(|values| ParameterSet::of_fitted(self.document(), values));
        let mut analyses = self.analyses.clone();
        if let Some(predictive) = &request.predictive_check {
            analyses = analyses.with_variability(
                &self.inputs,
                &predictive.variability,
                predictive.options.indices.as_deref(),
            )?;
            let mut engines = Self::engines_of(
                &analyses,
                &self.cost,
                self.evaluation.as_ref(),
                self.threads,
                self.observe.clone(),
                self.derive.clone(),
            );
            return run_analyses(&analyses, &mut engines, request, set.as_ref()).map_err(failed);
        }
        let mut engines = locked(&self.engines);
        run_analyses(&analyses, &mut *engines, request, set.as_ref()).map_err(failed)
    }

    /// Fits the document from the starts of `options` (its request of the cost built with the
    /// optimizer and the starts of the fit, [`build_with`]) on the models of the handle, with its
    /// functions of the host, and runs the analyses of `identifiability` at the best run, see
    /// [`crate::native::fit_document`]: what they refuse is refused before a start runs.
    ///
    /// # Errors
    ///
    /// The refusals and the errors of the analyses and the error of the fit of the engine.
    pub fn fit(
        &self,
        options: &FitOptions,
        stop: &Stop,
        on_run: Option<OnRun<'_>>,
        identifiability: Option<&AnalysisRequest>,
    ) -> Result<DocumentFit, DocumentFitError> {
        let built = build_with(
            self.document(),
            &self.inputs,
            &Options {
                fit: Some(options.clone()),
            },
        )
        .map_err(DocumentFitError::Analyses)?;
        let request = built.cost.request;
        if let Some(analyses) = identifiability {
            let mut engines = locked(&self.engines);
            analyses
                .check_with(&self.analyses, || engines.refused_sensitivities())
                .map_err(DocumentFitError::Analyses)?;
        }
        let derive = locked(&self.engines).derive_for(&request);
        let fit = fit_reporting_models_hosted(
            &request,
            self.cost.clone(),
            self.threads,
            stop,
            on_run,
            self.observe.clone(),
            derive,
        )
        .map_err(DocumentFitError::Fit)?;
        let identifiability = match identifiability {
            None => None,
            Some(request) => {
                let values: Vec<f64> = fit.parameters.iter().map(|p| p.value).collect();
                Some(
                    self.analyses(request, Some(&values))
                        .map_err(DocumentFitError::Analyses)?,
                )
            }
        };
        Ok(DocumentFit {
            fit,
            identifiability,
        })
    }
}

/// What the curve of a mapping draws, see [`DocumentProblem::curves`].
enum Drawn {
    Scalar,
    Dimension,
    AtData,
    Column {
        condition: usize,
        column: String,
        log: bool,
    },
    Refused(String),
}

/// Whether the curve of a timecourse is a column of its condition, which its curve reads over
/// the output of the condition, or why it is not.
fn timecourse_of(curve: &sbmlsim_fit::CurveRequest) -> Result<(), String> {
    if curve.dimension.is_some() {
        return Err("a timecourse over the points of a dimension".to_string());
    }
    match &curve.reduction {
        None | Some(Reduction::At { .. }) => Ok(()),
        Some(Reduction::Host(_)) => Err(
            "a timecourse of an observable of the host, whose values the host answers at the \
             data alone"
                .to_string(),
        ),
        Some(_) => Err(
            "a timecourse of reductions of the output of its simulation, which is no column of \
             it"
            .to_string(),
        ),
    }
}

/// Whether a mapping reads the logarithm of its prediction, the column of a log kind of a
/// likelihood.
fn is_log(document: &FitProblem, k: usize) -> bool {
    crate::noise::is_log(document, k)
}

/// The curve of a column of a table over its finite times, the time shifted by `shift`, the
/// exponential of a logarithmic column.
fn column_curve(
    mapping: usize,
    table: &sbmlsim_abi::SimulationResult,
    column: &str,
    log: bool,
    shift: f64,
) -> MappingCurve {
    let width = table.columns.len();
    let Some(at) = table.columns.iter().position(|c| c == column) else {
        return MappingCurve {
            mapping,
            x: Vec::new(),
            y: Vec::new(),
            refused: Some(format!("the output of its group has no column '{column}'")),
        };
    };
    let mut x = Vec::with_capacity(table.n_rows);
    let mut y = Vec::with_capacity(table.n_rows);
    for row in 0..table.n_rows {
        let time = table.values[row * width];
        if !time.is_finite() {
            continue;
        }
        let value = table.values[row * width + at];
        x.push(time + shift);
        y.push(if log { libm::exp(value) } else { value });
    }
    MappingCurve {
        mapping,
        x,
        y,
        refused: None,
    }
}
