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
use sbmlsim_fit::{FitRequest, Observe, OnRun, Reduction, Stop, fit_reporting_runs};
use sbmlsim_sampling::datum::Datum;
use sbmlsim_scan::Ordered;
use serde::Serialize;

use crate::analyses::{
    Analyses, AnalysisAnswer, AnalysisRequest, JacobianOf, Miss, Of, ParameterSet, PredictionRow,
    Rows, Source, Variability, constant_rows, jacobian_of, mapping_offset, predictions_request,
    run_analyses,
};
use crate::derive::DocumentDerive;
use crate::document::{FitProblem, Objective, Observation};
use crate::native::{DocumentFit, DocumentFitError, Engines, LoadedModels};
use crate::{CurveOutput, FitOptions, FitProblemError, ModelInput};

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
    /// The problems of the subjects by their targets and mappings, prepared on their first use.
    subjects: Mutex<Vec<SubjectKey>>,
    /// The problem of the predictions of the training data and its layout, of a document whose
    /// evaluation is no request, resolved on the first curves.
    cost_predictions: Mutex<Option<Result<CostPredictions, FitProblemError>>>,
}

/// The problem of the predictions of the request of the cost and the mapping and measurement of
/// every row.
type CostPredictions = (sbmlsim_fit::Problem, Vec<PredictionRow>);

/// The targets and the mappings of the subjects of a problem of them.
type SubjectKey = ((Vec<String>, Option<Vec<usize>>), Arc<SubjectSource>);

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
    /// `draw_seed` is the seed of the draws of distrib of the models ([`crate::Options::seed`]):
    /// every condition draws from the child seed of its index, the same at every evaluation and
    /// in every fit of the handle, whatever the seed of the starts of a fit.
    ///
    /// The problem of the cost is resolved here, so a problem the engine does not fit is
    /// refused when it is built and not at its first evaluation: its gaps, and a document which
    /// derives values of the host without a function which derives them.
    ///
    /// # Errors
    ///
    /// The errors of [`crate::build`] (a document which cannot be planned, its gaps), a
    /// document of models with draws of distrib without `draw_seed`
    /// ([`crate::Built::check_draw_seed`]) and the errors of the problem of the cost.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        document: &FitProblem,
        models: &[ModelInput],
        cost: LoadedModels,
        evaluation: Option<LoadedModels>,
        threads: Option<usize>,
        observe: Option<Arc<Observe>>,
        derive: Option<Arc<DocumentDerive>>,
        draw_seed: Option<u64>,
    ) -> Result<DocumentProblem, FitProblemError> {
        let options = crate::Options {
            fit: None,
            seed: draw_seed,
        };
        let built = crate::build_with(document, models, &options)?;
        built.check_draw_seed(draw_seed, "draw_seed")?;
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
            subjects: Mutex::new(Vec::new()),
            cost_predictions: Mutex::new(None),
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

    /// The IPRED columns of the metrics for draws in parameter units. Every
    /// draw uses the same mapping and measurement order as the metrics table.
    /// A failed draw has only NaNs and its failure flag set.
    ///
    /// # Errors
    ///
    /// Invalid parameter count or an error building or running the evaluation.
    pub fn draw_predictions(&self, draws: &[Vec<f64>]) -> Result<Vec<Rows>, FitProblemError> {
        let doc = self.document();
        let mut offsets = vec![None; doc.mappings.len()];
        let mut width = 0;
        for mapping in self.analyses.evaluated()? {
            offsets[mapping] = Some(width);
            width += doc.mappings[mapping].data.y.len();
        }
        let positions: Vec<_> = self
            .analyses
            .prediction_rows
            .iter()
            .enumerate()
            .filter_map(|(i, row)| Some((i, offsets[row.mapping]? + row.measurement, row.log)))
            .collect();
        let mut out = Vec::with_capacity(draws.len());
        let mut engines = locked(&self.engines);
        // Bound the number of simultaneous trajectories for large fit problems.
        for batch in draws.chunks(16) {
            let mut points = Vec::with_capacity(batch.len());
            for values in batch {
                if values.len() != doc.parameters.len() {
                    return Err(FitProblemError::analysis(format!(
                        "'{}': expected {} parameters per draw, got {}",
                        doc.id,
                        doc.parameters.len(),
                        values.len()
                    )));
                }
                points.push(self.analyses.engine_point(&self.analyses.to_scale(values)));
            }
            // A failure of either request also fails a full metrics evaluation.
            let failures: Vec<_> = engines
                .residuals(Of::Evaluation, &points)
                .map_err(failed)?
                .into_iter()
                .map(|r| r.failed)
                .collect();
            let predictions = engines
                .residuals(Of::Predictions, &points)
                .map_err(failed)?;
            for (row, invalid) in predictions.into_iter().zip(failures) {
                let failed = invalid || row.failed;
                let mut values = vec![f64::NAN; width];
                if !failed {
                    for &(i, target, log) in &positions {
                        let value = row.values[i];
                        values[target] = if log { libm::exp(value) } else { value };
                    }
                }
                out.push(Rows { values, failed });
            }
        }
        Ok(out)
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
    /// - a timecourse of a formula of reductions (`A / max(A)`): the formula at every finite
    ///   row of that output, over the time or over the column of the x it is read over
    ///   (`at.over`);
    /// - a timecourse of an observable of the host (`Custom`): the answer of the host over the
    ///   finite times of that output, one question of every such curve;
    /// - a curve over a dimension of a scan: its prediction at every point of the dimension;
    /// - a value per simulation: its prediction, at the x `NaN`;
    /// - an observable model with placeholders, whose values are the ones of its measurements:
    ///   its predictions at its data.
    ///
    /// A mapping whose curve cannot be drawn is refused on its own, naming why (`refused`): a
    /// simulation of its condition or a function of the host which failed, an own output which
    /// reaches what the model of the fit does not carry, and every mapping of an evaluation which
    /// is no request but the ones of the training data, whose curves are the ones of the request
    /// of the cost.
    ///
    /// # Errors
    ///
    /// The errors of the engine and of the functions of the host as a whole.
    pub fn curves(&self, x: &[f64]) -> Result<Vec<MappingCurve>, FitProblemError> {
        let document = self.analyses.document();
        let point = self.analyses.engine_point(x);
        // the request whose conditions the curves simulate: the evaluation, else the cost of
        // the training data, the other mappings refused with the reason of the evaluation
        let (planned, of, absent) = match self.analyses.evaluation() {
            Ok(planned) => (planned, Of::Evaluation, None),
            Err(error) => (self.analyses.cost(), Of::Cost, Some(error.message)),
        };
        let request = &planned.request;
        let mut of_mapping: Vec<Vec<usize>> = vec![Vec::new(); document.mappings.len()];
        let mut offset = 0;
        for (c, curve) in request.curves.iter().enumerate() {
            let at = planned.rows[offset];
            if let Some(block) = planned
                .mappings
                .iter()
                .find(|b| b.start <= at && at < b.start + b.measurements)
            {
                of_mapping[block.mapping].push(c);
            }
            offset += curve.values.len() * if curve.likelihood.is_some() { 2 } else { 1 };
        }
        let mut wanted: Vec<usize> = Vec::new();
        let mut kinds: Vec<Drawn> = Vec::with_capacity(document.mappings.len());
        for (k, m) in document.mappings.iter().enumerate() {
            if of_mapping[k].is_empty() {
                kinds.push(Drawn::Refused(match &absent {
                    Some(reason) => format!("the evaluation is no request: {reason}"),
                    None => "the mapping is no curve of the evaluation".to_string(),
                }));
                continue;
            }
            let drawn = match m.observation {
                Observation::Scalar => Drawn::Scalar,
                Observation::Dimension if absent.is_none() => Drawn::Dimension,
                Observation::Timecourse
                    if m.observable_model
                        .as_ref()
                        .is_some_and(|model| !model.placeholders.is_empty()) =>
                {
                    Drawn::AtData
                }
                Observation::Timecourse => {
                    let curve = &request.curves[of_mapping[k][0]];
                    let condition = request
                        .conditions
                        .iter()
                        .position(|c| c.id == curve.condition)
                        .expect("a condition of every curve");
                    let drawn = match &curve.reduction {
                        _ if curve.dimension.is_some() => Drawn::Refused(
                            "a timecourse over the points of a dimension".to_string(),
                        ),
                        None | Some(Reduction::At { .. }) => Drawn::Column {
                            condition,
                            column: curve.column.clone(),
                            log: crate::noise::is_log(document, k),
                        },
                        Some(Reduction::Formula(formula)) if formula.at.is_some() => {
                            Drawn::Formula {
                                condition,
                                formula: formula.clone(),
                            }
                        }
                        Some(Reduction::Host(host)) if host.at.is_some() => Drawn::Host {
                            condition,
                            host: host.clone(),
                        },
                        Some(_) => Drawn::Refused(
                            "a timecourse of a reduction which is one value of its simulation"
                                .to_string(),
                        ),
                    };
                    if let Drawn::Column { condition, .. }
                    | Drawn::Formula { condition, .. }
                    | Drawn::Host { condition, .. } = &drawn
                        && !wanted.contains(condition)
                    {
                        wanted.push(*condition);
                    }
                    drawn
                }
                _ => Drawn::Refused(format!(
                    "its prediction is no request: {}",
                    absent.clone().unwrap_or_default()
                )),
            };
            kinds.push(drawn);
        }
        let tables = self.simulate_curves(planned, of, &point, &wanted)?;
        let table_of = |condition: usize| {
            let at = wanted
                .iter()
                .position(|&c| c == condition)
                .expect("a wanted condition");
            &tables[at]
        };
        // the predictions of the values per simulation and at the data, one batch
        let simulated: Result<Vec<Vec<f64>>, String> = if kinds
            .iter()
            .any(|d| matches!(d, Drawn::Scalar | Drawn::AtData | Drawn::Dimension))
        {
            self.simulated_predictions(&point, absent.is_some())?
        } else {
            Ok(Vec::new())
        };
        let dimension = if kinds.iter().any(|d| matches!(d, Drawn::Dimension)) {
            self.dimension_points(&point)?
        } else {
            Ok(Vec::new())
        };
        let hosted = self.host_curves(&kinds, &table_of)?;
        let mut curves: Vec<MappingCurve> = Vec::with_capacity(kinds.len());
        for (k, drawn) in kinds.into_iter().enumerate() {
            let m = &document.mappings[k];
            let drawn_of = |x: Vec<f64>, y: Vec<f64>| MappingCurve {
                mapping: k,
                x,
                y,
                refused: None,
            };
            let curve = match drawn {
                Drawn::Scalar => match &simulated {
                    Ok(predictions) => drawn_of(
                        vec![f64::NAN],
                        predictions[k].iter().take(1).copied().collect(),
                    ),
                    Err(reason) => refused(k, reason.clone()),
                },
                Drawn::AtData => match &simulated {
                    Ok(predictions) => {
                        drawn_of(m.data.x.clone().unwrap_or_default(), predictions[k].clone())
                    }
                    Err(reason) => refused(k, reason.clone()),
                },
                Drawn::Dimension => match &dimension {
                    Ok(points) => match points.iter().find(|(at, ..)| *at == k) {
                        Some((_, x, y)) => drawn_of(x.clone(), y.clone()),
                        // data at the points of the dimension, a curve per point: the
                        // predictions at the values of the dimension of the data
                        None => match &simulated {
                            Ok(predictions) => drawn_of(
                                m.data.x.clone().unwrap_or_default(),
                                predictions[k].clone(),
                            ),
                            Err(reason) => refused(k, reason.clone()),
                        },
                    },
                    Err(reason) => refused(k, reason.clone()),
                },
                Drawn::Column {
                    condition,
                    column,
                    log,
                } => match table_of(condition) {
                    Err(reason) => refused(k, reason.clone()),
                    Ok((table, shift)) => column_curve(k, table, &column, log, *shift),
                },
                Drawn::Formula { condition, formula } => match table_of(condition) {
                    Err(reason) => refused(k, reason.clone()),
                    Ok((table, _)) => match formula.curve(table) {
                        Ok((x, y)) => drawn_of(x, y),
                        Err(reason) => refused(k, format!("its formula {reason}")),
                    },
                },
                Drawn::Host { .. } => match hosted.iter().find(|(at, _)| *at == k) {
                    Some((_, Ok((x, y)))) => drawn_of(x.clone(), y.clone()),
                    Some((_, Err(reason))) => refused(k, reason.clone()),
                    None => refused(k, "the host was not asked".into()),
                },
                Drawn::Refused(reason) => refused(k, reason),
            };
            curves.push(curve);
        }
        Ok(curves)
    }

    /// The predictions as simulated of every mapping at a point of the engine, from the
    /// predictions of the evaluation, or of the cost of the training data where the evaluation
    /// is no request (`of_cost`), `NaN` of a mapping it has not; or why there are none (a failed
    /// integration).
    fn simulated_predictions(
        &self,
        point: &[f64],
        of_cost: bool,
    ) -> Result<Result<Vec<Vec<f64>>, String>, FitProblemError> {
        let failure = "an integration of a condition of the evaluation failed".to_string();
        if !of_cost {
            let rows = locked(&self.engines)
                .residuals(Of::Simulated, std::slice::from_ref(&point.to_vec()))
                .map_err(failed)?
                .remove(0);
            return Ok(if rows.failed {
                Err(failure)
            } else {
                Ok(self.analyses.predictions_of(&rows.values))
            });
        }
        let mut guard = locked(&self.cost_predictions);
        if guard.is_none() {
            let (request, layout) =
                predictions_request(self.document(), self.analyses.cost(), false);
            let problem = sbmlsim_fit::problem_of_models_hosted(
                &request,
                self.cost.clone(),
                self.threads,
                self.observe.clone(),
                locked(&self.engines).derive_for(&request),
            )
            .map_err(|e| FitProblemError::analysis(e.to_string()));
            *guard = Some(problem.map(|problem| (problem, layout)));
        }
        let (problem, layout) = match guard.as_ref().expect("resolved above") {
            Ok(resolved) => resolved,
            Err(error) => return Err(error.clone()),
        };
        let (rows, failed) = problem
            .residuals_failed(std::slice::from_ref(&point.to_vec()))
            .map_err(|e| FitProblemError::analysis(e.to_string()))?
            .remove(0);
        Ok(if failed {
            Err(failure)
        } else {
            Ok(self.analyses.predictions_by(&rows, layout))
        })
    }

    /// The tables of the own output of the conditions `wanted` of the request `of` at a point
    /// of the engine, with the time shift of every one, or why a condition has none: its own
    /// output reaches what the model of the fit does not carry, the host failed to derive its
    /// values or its integration failed.
    fn simulate_curves(
        &self,
        planned: &crate::Planned,
        of: Of,
        point: &[f64],
        wanted: &[usize],
    ) -> Result<Vec<CurveTable>, FitProblemError> {
        if wanted.is_empty() {
            return Ok(Vec::new());
        }
        let mut engines = locked(&self.engines);
        let problem = engines.problem(of).map_err(failed)?;
        let values = problem
            .condition_values(point)
            .map_err(|e| FitProblemError::analysis(e.to_string()))?;
        let mut requests: Vec<(usize, SimulationRequest)> = Vec::new();
        let mut asked: Vec<Result<usize, String>> = Vec::with_capacity(wanted.len());
        for &condition in wanted {
            let Some((varying, values)) = &values[condition] else {
                asked.push(Err(
                    "the host failed to derive the values of its condition".to_string()
                ));
                continue;
            };
            let base = match &planned.curves[condition].output {
                CurveOutput::Own => &planned.request.conditions[condition].request,
                CurveOutput::Request(request) => request,
                CurveOutput::Refused(reason) => {
                    asked.push(Err(reason.clone()));
                    continue;
                }
            };
            asked.push(Ok(requests.len()));
            requests.push((condition, sbmlsim_fit::with_values(base, varying, values)));
        }
        let tables = problem
            .simulate_conditions(&requests)
            .map_err(|e| FitProblemError::analysis(e.to_string()))?;
        Ok(wanted
            .iter()
            .zip(asked)
            .map(|(&condition, at)| {
                let at = at?;
                let table = tables[at].clone().ok_or_else(|| {
                    "the simulation of the own output of its group failed".to_string()
                })?;
                Ok((table, planned.curves[condition].time_shift))
            })
            .collect())
    }

    /// The curves of the timecourses of the host (`Custom`) of the mappings `kinds`, one question
    /// of the host of every one over the finite times of the own output of its condition: per
    /// such mapping its position and its curve, or why it has none (no function of the host, an
    /// error of the host on it, an answer of another length).
    fn host_curves<'t>(
        &self,
        kinds: &[Drawn],
        table_of: &dyn Fn(usize) -> &'t CurveTable,
    ) -> Result<Vec<HostDrawing>, FitProblemError> {
        let mut out = Vec::new();
        let mut points: Vec<sbmlsim_abi::HostPoint> = Vec::new();
        let mut observables: Vec<String> = Vec::new();
        let mut asked: Vec<(usize, &sbmlsim_fit::HostReduction, Vec<f64>)> = Vec::new();
        for (k, drawn) in kinds.iter().enumerate() {
            let Drawn::Host { condition, host } = drawn else {
                continue;
            };
            let (table, _) = match table_of(*condition) {
                Ok(table) => table,
                Err(reason) => {
                    out.push((k, Err(reason.clone())));
                    continue;
                }
            };
            if self.observe.is_none() {
                out.push((
                    k,
                    Err("no function of the host answers its observable".into()),
                ));
                continue;
            }
            let width = table.columns.len();
            let rows: Vec<usize> = (0..table.n_rows)
                .filter(|&row| table.values[row * width].is_finite())
                .collect();
            let mut columns = std::collections::BTreeMap::new();
            let mut missing = None;
            for (symbol, column) in host.symbols.iter().zip(&host.columns) {
                match table.columns.iter().position(|c| c == column) {
                    Some(at) => {
                        columns.insert(
                            symbol.clone(),
                            rows.iter().map(|&r| table.values[r * width + at]).collect(),
                        );
                    }
                    None => missing = Some(column.clone()),
                }
            }
            if let Some(column) = missing {
                out.push((k, Err(format!("its condition has no column '{column}'"))));
                continue;
            }
            let time: Vec<f64> = rows
                .iter()
                .map(|&r| table.values[r * width] + host.time_shift)
                .collect();
            if !observables.contains(&host.observable) {
                observables.push(host.observable.clone());
            }
            points.push(sbmlsim_abi::HostPoint {
                index: k,
                time: time.clone(),
                columns,
            });
            asked.push((k, host, time));
        }
        if asked.is_empty() {
            return Ok(out);
        }
        let observe = self.observe.as_ref().expect("checked above");
        let question = sbmlsim_abi::HostObservables {
            observables,
            points,
            scalars: Vec::new(),
        };
        let answer = observe(&question).map_err(|message| {
            FitProblemError::analysis(format!("the host of the curves failed: {message}"))
        })?;
        for (at, (k, host, time)) in asked.into_iter().enumerate() {
            let failed = answer
                .errors
                .iter()
                .find(|e| e.index == k && e.observable == host.observable);
            let curve = match failed {
                Some(error) => Err(format!("the host failed on it: {}", error.message)),
                None => match answer.values.get(&host.observable).and_then(|v| v.get(at)) {
                    Some(values) if values.len() == time.len() => Ok((
                        time,
                        values
                            .iter()
                            .map(|v| {
                                if host.factor == 1.0 {
                                    *v
                                } else {
                                    v * host.factor
                                }
                            })
                            .collect(),
                    )),
                    _ => Err("the host answered no value per time of its output".to_string()),
                },
            };
            out.push((k, curve));
        }
        Ok(out)
    }

    /// The predictions of every curve over a dimension at every point of its dimension at a
    /// point of the engine: per such mapping its position, the values of the dimension and its
    /// predictions there, as simulated; or why they cannot be predicted (a failed simulation of
    /// a point).
    fn dimension_points(
        &self,
        point: &[f64],
    ) -> Result<Result<Vec<DimensionCurve>, String>, FitProblemError> {
        let simulated = self.analyses.request(Of::Simulated)?.clone();
        let evaluation = self.analyses.evaluation()?;
        let document = self.analyses.document();
        // the curves over a dimension compare zeros at the values of their points, so their
        // residuals are their predictions at every point; the rows of the evaluation are the
        // ones of its own curves, two per measurement of a likelihood
        let mut probe = simulated.clone();
        let mut layout: Vec<(usize, usize, bool)> = Vec::new();
        let mut offset = 0;
        for (curve, original) in probe.curves.iter_mut().zip(&evaluation.request.curves) {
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
            // the values of the curve are the predictions, whatever the sign of its residuals
            curve.negated = false;
            if let Some(after) = &mut curve.after_change {
                after.resize(n, false);
            }
            layout.push((
                block.mapping,
                n,
                original.dimension.is_some() && crate::noise::is_log(document, block.mapping),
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
            return Ok(Err(
                "the simulation of a point of its dimension failed".to_string()
            ));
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
        Ok(Ok(out))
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

    /// The predictions of subjects of the mappings `indices` (every evaluated mapping without),
    /// one batch of the engine: per subject the values of the parameters (in their units) and
    /// the factors of the values of `targets`, in their order, the inputs of the subject
    /// relative to the ones of the simulations (sbmlsim's `predictions(..., factors=)`), as
    /// simulated: per subject and mapping of the document its predictions at its data, `NaN` of
    /// a mapping which is not predicted, and whether the simulation of the subject failed.
    ///
    /// The problems of the subjects of a set of targets and mappings are prepared once and kept
    /// on the handle ([`DocumentProblem::subject_problems`]).
    ///
    /// # Errors
    ///
    /// A subject of another number of values or factors, a factor of a target the predictive
    /// check does not scale (one a simulation of the document sets, of no value of its model, of
    /// several models of other values), and the errors of the engine.
    pub fn subject_predictions(
        &self,
        subjects: &[(Vec<f64>, Vec<f64>)],
        targets: &[String],
        indices: Option<&[usize]>,
    ) -> Result<Vec<SubjectPredictions>, FitProblemError> {
        let k = self.document().parameters.len();
        if let Some((values, factors)) = subjects
            .iter()
            .find(|(values, factors)| values.len() != k || factors.len() != targets.len())
        {
            return Err(FitProblemError::analysis(format!(
                "'{}': a subject of {} values of the {k} parameters and {} factors of the {} \
                 targets",
                self.document().id,
                values.len(),
                factors.len(),
                targets.len()
            )));
        }
        let source = self.subject_source(targets, indices)?;
        let prepared = source
            .analyses
            .subjects()
            .expect("prepared for the variability");
        let points: Vec<Vec<f64>> = subjects
            .iter()
            .map(|(values, factors)| {
                let ordered: Vec<f64> = prepared
                    .targets
                    .iter()
                    .map(|target| {
                        targets
                            .iter()
                            .position(|t| t == target)
                            .map_or(1.0, |at| factors[at])
                    })
                    .collect();
                source.analyses.subject_point(values, &ordered, prepared)
            })
            .collect();
        let rows = locked(&source.engines)
            .residuals(Of::Subjects, &points)
            .map_err(failed)?;
        Ok(rows
            .iter()
            .map(|rows| {
                (
                    source.analyses.predictions_by(&rows.values, &prepared.rows),
                    rows.failed,
                )
            })
            .collect())
    }

    /// The predictions of the mappings `indices` at a point of the search space of the problem
    /// (`x`, as [`DocumentProblem::evaluate`] reads it), simulating the conditions their curves
    /// read and no other, as sbmlsim simulates no group of no chosen mapping: per mapping of the
    /// document its predictions as simulated (no baseline subtracted), `NaN` of one not
    /// predicted, and whether the simulation failed. The value of every parameter is the one
    /// of the evaluation at `x` (its scale undone as the fit undoes it), so the predictions are
    /// the ones of [`DocumentProblem::evaluate`] by their bits.
    ///
    /// # Errors
    ///
    /// A point of another number of values, an index which is no evaluated mapping, and the
    /// errors of the engine.
    pub fn predictions(
        &self,
        x: &[f64],
        indices: &[usize],
    ) -> Result<SubjectPredictions, FitProblemError> {
        let document = self.document();
        if x.len() != document.parameters.len() {
            return Err(FitProblemError::analysis(format!(
                "'{}': a point of {} values of the {} parameters",
                document.id,
                x.len(),
                document.parameters.len()
            )));
        }
        let source = self.subject_source(&[], Some(indices))?;
        let prepared = source
            .analyses
            .subjects()
            .expect("prepared for the variability");
        // the request of the subjects searches every parameter on the linear scale: the value
        // the evaluation sets is the one of its point in the scale of the parameter
        let point: Vec<f64> = document
            .parameters
            .iter()
            .zip(self.analyses.engine_point(x))
            .map(|(parameter, at)| parameter.scale.to_model(at))
            .collect();
        let mut rows = locked(&source.engines)
            .residuals(Of::Subjects, &[point])
            .map_err(failed)?;
        let rows = rows.remove(0);
        Ok((
            source.analyses.predictions_by(&rows.values, &prepared.rows),
            rows.failed,
        ))
    }

    /// The number of the sets of targets and mappings whose subjects the handle prepared, see
    /// [`DocumentProblem::subject_predictions`].
    #[must_use]
    pub fn subject_problems(&self) -> usize {
        locked(&self.subjects).len()
    }

    /// The analyses and the problems of the subjects of a set of targets and mappings, prepared
    /// on their first use and kept.
    fn subject_source(
        &self,
        targets: &[String],
        indices: Option<&[usize]>,
    ) -> Result<Arc<SubjectSource>, FitProblemError> {
        let key = (targets.to_vec(), indices.map(<[usize]>::to_vec));
        let mut cached = locked(&self.subjects);
        if let Some((_, source)) = cached.iter().find(|(at, _)| *at == key) {
            return Ok(Arc::clone(source));
        }
        // the distribution of a factor is no part of a subject, which gives its factors
        let datum: Datum =
            serde_json::from_value(serde_json::json!({"type": "LogNormal", "cv": 0.1}))
                .map_err(|e| FitProblemError::analysis(format!("a factor of a subject: {e}")))?;
        let variability = Variability {
            factors: Ordered(
                targets
                    .iter()
                    .map(|target| (target.clone(), datum.clone()))
                    .collect(),
            ),
            covariance: Vec::new(),
            between: None,
        };
        let analyses = self
            .analyses
            .with_separate_subjects(&self.inputs, &variability, indices)?;
        let mut engines = Self::engines_of(
            &analyses,
            &self.cost,
            self.evaluation.as_ref(),
            self.threads,
            self.observe.clone(),
            self.derive.clone(),
        );
        engines.problem(Of::Subjects).map_err(failed)?;
        let source = Arc::new(SubjectSource {
            analyses,
            engines: Mutex::new(engines),
        });
        cached.push((key, Arc::clone(&source)));
        Ok(source)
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
        self.analyses_stopping(request, fitted, None)
    }

    /// [`DocumentProblem::analyses`] with the flag of the host, whose stop ends a sampling of
    /// the posterior after its batch with the samples of the iterations it completed.
    ///
    /// # Errors
    ///
    /// As [`DocumentProblem::analyses`].
    pub fn analyses_stopping(
        &self,
        request: &AnalysisRequest,
        fitted: Option<&[f64]>,
        stop: Option<&sbmlsim_fit::Stop>,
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
            engines.stopping(stop.cloned());
            return run_analyses(&analyses, &mut engines, request, set.as_ref()).map_err(failed);
        }
        let mut engines = locked(&self.engines);
        engines.stopping(stop.cloned());
        let answer = run_analyses(&analyses, &mut *engines, request, set.as_ref());
        engines.stopping(None);
        answer.map_err(failed)
    }

    /// Fits the document from the starts of `options` on the problem of the cost of the handle,
    /// which is prepared once ([`DocumentProblem::new`]): the optimizer and the starts of the fit
    /// ([`crate::fit_run`]) on that problem, `sbmlsim_fit::fit_reporting_runs` (a run of
    /// [`FitOptions::indices`] keeps its index, its start and its stream, and `on_run` is
    /// called with that index), and the
    /// analyses of `identifiability` at the best run, see [`crate::native::fit_document`]: what
    /// they refuse is refused before a start runs.
    ///
    /// The fit holds the engines of the handle until it ends, so an evaluation of the handle
    /// from another thread (the `on_run` of a host which evaluates the optimum of a run) waits
    /// until the fit ended; a host which evaluates while a fit runs evaluates on a second
    /// handle of the same document.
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
        let run = crate::fit_run(self.document(), options).map_err(DocumentFitError::Analyses)?;
        let mut request = self.analyses.cost().request.clone();
        request.optimizer = run.optimizer;
        request.starts = run.starts;
        let fit = {
            let mut engines = locked(&self.engines);
            if let Some(analyses) = identifiability {
                analyses
                    .check_with(&self.analyses, || engines.refused_sensitivities())
                    .map_err(DocumentFitError::Analyses)?;
            }
            let problem = engines
                .problem(Of::Cost)
                .map_err(|miss| DocumentFitError::Analyses(failed(miss)))?;
            fit_reporting_runs(problem, &request, &run.runs, stop, on_run)
                .map_err(DocumentFitError::Fit)?
        };
        let identifiability = match identifiability {
            None => None,
            // a fit whose every run failed has no optimum to analyse
            Some(_) if fit.status == sbmlsim_fit::FAILED_RUN => {
                return Err(DocumentFitError::Analyses(FitProblemError::analysis(
                    format!(
                        "The analyses of the optimum of the fit: every run of the fit failed, {}",
                        fit.runs
                            .first()
                            .and_then(|run| run.message.as_deref())
                            .unwrap_or(sbmlsim_fit::FAILED_RUN)
                    ),
                )));
            }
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

/// The analyses and the problems of the subjects of a set of targets and mappings, see
/// [`DocumentProblem::subject_predictions`].
struct SubjectSource {
    analyses: Analyses,
    engines: Mutex<Engines>,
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
    Formula {
        condition: usize,
        formula: Box<sbmlsim_fit::FormulaReduction>,
    },
    Host {
        condition: usize,
        host: Box<sbmlsim_fit::HostReduction>,
    },
    Refused(String),
}

/// The x and the y of a curve.
type Drawing = (Vec<f64>, Vec<f64>);

/// The curve of a timecourse of the host of a mapping, or why it has none.
type HostDrawing = (usize, Result<Drawing, String>);

/// The predictions of a subject per mapping and whether its simulation failed.
pub type SubjectPredictions = (Vec<Vec<f64>>, bool);

/// The table of the own output of a condition with its time shift, or why it has none.
type CurveTable = Result<(sbmlsim_abi::SimulationResult, f64), String>;

/// A mapping without a curve, and why.
fn refused(mapping: usize, reason: String) -> MappingCurve {
    MappingCurve {
        mapping,
        x: Vec::new(),
        y: Vec::new(),
        refused: Some(reason),
    }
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
