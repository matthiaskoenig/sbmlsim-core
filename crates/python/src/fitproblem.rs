//! The planner of the requests `fit/1` of a document `fitproblem/1` (`sbmlsim-fitproblem`),
//! which `sbmlsim_core.fitproblem` wraps.
//!
//! The document arrives as the JSON text of the dict of the caller, so its mappings keep the
//! order of the caller. A model is given by its id as its SBML, which is compiled here, or as
//! its SBML and its compiled model (a `CompiledModel`, a `LoadedModel` or the description
//! `model/2` as a dict). The requests reach python as dicts whose numbers are floats and whose
//! numbers which are not finite are the texts JSON writes them as (`"inf"`, `"-inf"`, `"NaN"`,
//! the codecs of the contract), which `sbmlsim_core.fitproblem.build` gives as floats; the
//! models of the fit reach python as objects which compile into the `CompiledModel` the engine
//! loads, so a host never writes SBML.

use std::sync::Arc;

use pyo3::exceptions::{PyRuntimeError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList, PyString, PyTuple};
use sbmlsim_abi::ModelDescription;
use sbmlsim_fitproblem::{FitModel, FitProblem, FitProblemError, ModelInput, Planned};

use crate::compile::CompiledModel;
use crate::errors::fitproblem_error;
use crate::runtime::{LoadedModel, ModelSource, Runtime};

/// The model of a fit: the model of the document with the observables a request reads
/// written in.
#[pyclass(frozen, module = "sbmlsim_core", name = "FitModel")]
pub(crate) struct FitModelPy {
    model: FitModel,
}

#[pymethods]
impl FitModelPy {
    /// The id of the model in the document, which the conditions name it by.
    #[getter]
    fn id(&self) -> String {
        self.model.id.clone()
    }

    /// The constant helper parameters the model of the fit adds, id to value, in their order.
    #[getter]
    fn constants<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let out = PyDict::new(py);
        for (id, value) in &self.model.entities.constants {
            out.set_item(id, value)?;
        }
        Ok(out)
    }

    /// The helper parameters of an assignment rule the model of the fit adds, in their order.
    #[getter]
    fn rules(&self) -> Vec<String> {
        self.model
            .entities
            .rules
            .iter()
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// The observables of an assignment rule the model of the fit adds, in their order.
    #[getter]
    fn observables(&self) -> Vec<String> {
        self.model
            .entities
            .observables
            .iter()
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// Compiles the model of the fit, with the default options of `compile_sbml`, without the
    /// analytic parameter Jacobian where `parameter_jacobian` is false (a model of a request
    /// whose forward sensitivities are never asked for); raises `FitProblemError` for a model
    /// the compiler refuses.
    #[pyo3(signature = (*, parameter_jacobian=true))]
    fn compile(&self, py: Python<'_>, parameter_jacobian: bool) -> PyResult<CompiledModel> {
        py.detach(|| {
            CompiledModel::from_document(
                self.model.document.clone(),
                sbmlsim_compiler::CompileOptions {
                    parameter_jacobian,
                    ..Default::default()
                },
            )
        })
        .map_err(|e| fitproblem_error(FitProblemError::model(e.to_string())))
    }

    /// Compile the edited model directly with the specified runtime's backend.
    #[pyo3(signature=(runtime, *, parameter_jacobian=true))]
    fn load(
        &self,
        py: Python<'_>,
        runtime: &Runtime,
        parameter_jacobian: bool,
    ) -> PyResult<LoadedModel> {
        runtime.load_source(
            py,
            ModelSource::Document(&self.model.document),
            Vec::new(),
            parameter_jacobian,
        )
    }

    fn __repr__(&self) -> String {
        format!(
            "FitModel(id={:?}, constants={}, rules={}, observables={})",
            self.model.id,
            self.model.entities.constants.len(),
            self.model.entities.rules.len(),
            self.model.entities.observables.len()
        )
    }
}

/// The options of a fit of the JSON text of a dict.
fn fit_options(text: &str) -> PyResult<sbmlsim_fitproblem::FitOptions> {
    serde_json::from_str(text).map_err(|error| {
        fitproblem_error(FitProblemError::new(
            sbmlsim_fitproblem::ErrorKind::Document,
            format!("The options of the fit are none of a fit of a document: {error}"),
        ))
    })
}

/// Checks the options of a fit (the JSON text of a dict) without a document, see
/// `sbmlsim_fitproblem::check_fit_options`.
///
/// Raises `FitProblemError` for an argument of scipy the fit does not take, naming it, and
/// for a size, runs or a time the fit refuses.
#[pyfunction]
#[pyo3(signature = (options))]
pub(crate) fn fitproblem_check_options(options: &str) -> PyResult<()> {
    let options = fit_options(options)?;
    sbmlsim_fitproblem::check_fit_options(&options).map_err(fitproblem_error)
}

/// The start values of `size` runs of a document, `create_samples` of sbmlsim: the rows, one
/// per run, of the values of the parameters in their units.
///
/// Raises `FitProblemError` for a sampling sbmlsim refuses.
#[pyfunction]
#[pyo3(signature = (document, size, sampling, seed, min_bound))]
pub(crate) fn fitproblem_starts(
    document: &str,
    size: usize,
    sampling: &str,
    seed: u64,
    min_bound: f64,
) -> PyResult<Vec<Vec<f64>>> {
    let document = document_of(document)?;
    let sampling: sbmlsim_fitproblem::Sampling =
        serde_json::from_value(serde_json::Value::String(sampling.to_string())).map_err(|_| {
            fitproblem_error(FitProblemError::new(
                sbmlsim_fitproblem::ErrorKind::Document,
                format!(
                    "The sampling '{sampling}' is none of LOGUNIFORM, UNIFORM, \
                         LOGUNIFORM_LHS, UNIFORM_LHS and START."
                ),
            ))
        })?;
    sbmlsim_fitproblem::create_samples(
        &sbmlsim_fitproblem::start_parameters(&document),
        size,
        sampling,
        seed,
        min_bound,
    )
    .map_err(fitproblem_error)
}

/// The document of the JSON text of a dict.
fn document_of(document: &str) -> PyResult<FitProblem> {
    FitProblem::from_json(document).map_err(fitproblem_error)
}

/// The description of a compiled or loaded model, or of a description as a dict.
fn description_of(model: &Bound<'_, PyAny>, id: &str) -> PyResult<ModelDescription> {
    if let Ok(compiled) = model.cast::<CompiledModel>() {
        return Ok(compiled.get().model_description().clone());
    }
    if let Ok(loaded) = model.cast::<LoadedModel>() {
        return Ok(loaded.get().model.description().clone());
    }
    pythonize::depythonize(model).map_err(|error| {
        PyTypeError::new_err(format!(
            "the model '{id}' is no CompiledModel, LoadedModel or description of model/2: \
             {error}"
        ))
    })
}

/// The models of a document: id to its SBML, or to the pair of its SBML and its compiled model.
fn models_of(py: Python<'_>, models: &Bound<'_, PyDict>) -> PyResult<Vec<ModelInput>> {
    let mut inputs = Vec::new();
    for (id, model) in models.iter() {
        let id: String = id
            .extract()
            .map_err(|_| PyTypeError::new_err("the keys of the models are their ids"))?;
        if let Ok(sbml) = model.cast::<PyString>() {
            let sbml = sbml.to_str()?.to_string();
            // the description plans the document, its module is never loaded
            let compiled = py.detach(|| sbmlsim_c::generate(&sbml)).map_err(|err| {
                fitproblem_error(FitProblemError::model(format!(
                    "The model '{id}' does not compile: {err}"
                )))
            })?;
            inputs.push(ModelInput {
                id,
                sbml,
                description: compiled.description,
            });
            continue;
        }
        let pair = model.cast::<PyTuple>().map_err(|_| {
            PyTypeError::new_err(format!(
                "the model '{id}' is its SBML or the pair of its SBML and its compiled model"
            ))
        })?;
        if pair.len() != 2 {
            return Err(PyTypeError::new_err(format!(
                "the model '{id}' is the pair of its SBML and its compiled model"
            )));
        }
        let sbml: String = pair.get_item(0)?.extract()?;
        let description = description_of(&pair.get_item(1)?, &id)?;
        inputs.push(ModelInput {
            id,
            sbml,
            description,
        });
    }
    Ok(inputs)
}

/// A request of a document as a dict.
fn planned_dict<'py>(py: Python<'py>, planned: Planned) -> PyResult<Bound<'py, PyDict>> {
    let out = PyDict::new(py);
    out.set_item(
        "request",
        pythonize::pythonize(py, &planned.request)
            .map_err(|error| PyRuntimeError::new_err(format!("the request: {error}")))?,
    )?;
    out.set_item("rows", planned.rows)?;
    let mappings = PyList::empty(py);
    for rows in &planned.mappings {
        let entry = PyDict::new(py);
        entry.set_item("mapping", rows.mapping)?;
        entry.set_item("start", rows.start)?;
        entry.set_item("measurements", rows.measurements)?;
        mappings.append(entry)?;
    }
    out.set_item("mappings", mappings)?;
    out.set_item("priors", planned.priors)?;
    let models = PyDict::new(py);
    for model in planned.models {
        let id = model.id.clone();
        models.set_item(id, Py::new(py, FitModelPy { model })?)?;
    }
    out.set_item("models", models)?;
    Ok(out)
}

/// Builds the requests `fit/1` of a document `fitproblem/1`, given as its JSON text, against
/// its models by their ids (each its SBML, or the pair of its SBML and its `CompiledModel`,
/// `LoadedModel` or description `model/2`): a dict of `cost` (the request of the training
/// data) and `evaluation` (the request of every evaluated mapping, `None` where a validation or
/// outlier mapping is no curve of a request, `evaluation_error` then the `kind` and `message`
/// of why, else `None`), each a dict of `request`,
/// `rows` (the position in the residual vector of every row of the request), `mappings` (the
/// `mapping`, `start` and `measurements` of every mapping of the residual vector), `priors`
/// (the number of the rows of the priors, the last ones) and `models` (the `FitModel` of every
/// model by its id); `draws` of the dict is the ids of the draws of distrib of every model
/// which draws, by its id. `fit`, the JSON text of the options of a fit of the document
/// (`sbmlsim_fitproblem::FitOptions`), gives the request of the cost the optimizer and the
/// starts of that fit. `seed` (an integer of [0, 2^64)) is the seed of the draws of distrib of
/// the models: every condition draws from the child seed of its index; none without it, which
/// a model with draws refuses when it is simulated.
///
/// Raises `FitProblemError` for a document which cannot be planned, the gaps of a problem the
/// engine does not fit among them, and for options of a fit it does not run.
#[pyfunction]
#[pyo3(signature = (document, models, fit=None, seed=None))]
pub(crate) fn fitproblem_build<'py>(
    py: Python<'py>,
    document: &str,
    models: &Bound<'py, PyDict>,
    fit: Option<&str>,
    seed: Option<Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyDict>> {
    let document = document_of(document)?;
    let models = models_of(py, models)?;
    let options = sbmlsim_fitproblem::Options {
        fit: fit.map(fit_options).transpose()?,
        seed: seed.as_ref().map(crate::sensitivity::seed_of).transpose()?,
    };
    let built = py
        .detach(|| sbmlsim_fitproblem::build_with(&document, &models, &options))
        .map_err(fitproblem_error)?;
    let out = PyDict::new(py);
    out.set_item("draws", built.draws)?;
    out.set_item("cost", planned_dict(py, built.cost)?)?;
    match built.evaluation {
        Ok(evaluation) => {
            out.set_item("evaluation", planned_dict(py, evaluation)?)?;
            out.set_item("evaluation_error", py.None())?;
        }
        Err(error) => {
            out.set_item("evaluation", py.None())?;
            let failure = PyDict::new(py);
            failure.set_item("kind", error.kind.name())?;
            failure.set_item("message", error.message)?;
            out.set_item("evaluation_error", failure)?;
        }
    }
    Ok(out)
}

/// The plan every group of a document simulates (before the values of the parameters and of a
/// point), the fields of `plan/1`, and the end of a group which outputs the times of its data,
/// as the JSON text of a list of `{"plan", "end"}`.
///
/// Raises `FitProblemError` for a document which does not fit its models.
#[pyfunction]
pub(crate) fn fitproblem_plans(
    py: Python<'_>,
    document: &str,
    models: &Bound<'_, PyDict>,
) -> PyResult<String> {
    let document = document_of(document)?;
    let models = models_of(py, models)?;
    let plans = py
        .detach(|| sbmlsim_fitproblem::plans(&document, &models))
        .map_err(fitproblem_error)?;
    serde_json::to_string(&plans)
        .map_err(|error| PyRuntimeError::new_err(format!("the plans as JSON: {error}")))
}

/// The analyses of a document at a parameter set on the batch of the engine, the request of
/// `sbmlsim_fitproblem::analyses::AnalysisRequest` as its JSON text: `cost` and `evaluation` are
/// the loaded models of the fit of the request of the cost and of the evaluation (none where the
/// evaluation is no request), by their ids; `fitted` is the values of the parameters of a fit in
/// the units of the model (the `value` of every parameter of its answer), the parameter set
/// `fit` of a request which gives none. With `check`, nothing runs: what the analyses refuse is
/// refused, and a Fisher information which requires the sensitivities of a problem which has
/// none, which a fit asks before its first start.
///
/// `draw_seed` (an integer of [0, 2^64)) is the seed of the draws of distrib of the models; a
/// document of models with draws without it raises `FitProblemError` naming it.
///
/// Returns the answer as its JSON text (`NaN` is `null`, an infinity `"inf"`/`"-inf"`), empty
/// for a check. Raises `FitProblemError` for a document which cannot be planned and for what
/// the analyses refuse (of the kinds `analysis` and `unsupported`).
#[pyfunction]
#[pyo3(signature = (document, models, cost, evaluation, request, *, fitted=None, check=false, threads=None, observe=None, derive=None, draw_seed=None))]
#[allow(clippy::too_many_arguments)]
pub(crate) fn fitproblem_analyses(
    py: Python<'_>,
    document: &str,
    models: &Bound<'_, PyDict>,
    cost: &Bound<'_, PyDict>,
    evaluation: Option<&Bound<'_, PyDict>>,
    request: &str,
    fitted: Option<Vec<f64>>,
    check: bool,
    threads: Option<usize>,
    observe: Option<Bound<'_, PyAny>>,
    derive: Option<Bound<'_, PyAny>>,
    draw_seed: Option<Bound<'_, PyAny>>,
) -> PyResult<String> {
    use sbmlsim_fitproblem::analyses::{
        Analyses, AnalysisRequest, Miss, ParameterSet, run_analyses,
    };
    use sbmlsim_fitproblem::native::Engines;
    let document = document_of(document)?;
    let inputs = models_of(py, models)?;
    let request: AnalysisRequest = serde_json::from_str(request).map_err(|error| {
        fitproblem_error(FitProblemError::analysis(format!(
            "The request of the analyses: {error}"
        )))
    })?;
    let cost = crate::runtime::models_of(cost)?;
    let evaluation = evaluation.map(crate::runtime::models_of).transpose()?;
    let observe = observe.map(crate::runtime::host_of);
    let derive = derive.map(document_derive_of);
    let draw_seed = draw_seed
        .as_ref()
        .map(crate::sensitivity::seed_of)
        .transpose()?;
    let answer = py.detach(|| -> Result<String, FitProblemError> {
        let options = sbmlsim_fitproblem::Options {
            fit: None,
            seed: draw_seed,
        };
        let built = sbmlsim_fitproblem::build_with(&document, &inputs, &options)?;
        built.check_draw_seed(draw_seed, "draw_seed")?;
        let mut analyses = Analyses::new(&document, &built)?;
        if let Some(predictive) = &request.predictive_check {
            analyses = analyses.with_variability(
                &inputs,
                &predictive.variability,
                predictive.options.indices.as_deref(),
            )?;
        }
        let mut engines = Engines::new(&analyses, cost, evaluation, threads, observe);
        if let Some(derive) = derive {
            engines = engines.with_derive(derive);
        }
        if check {
            request.check_with(&analyses, || engines.refused_sensitivities())?;
            return Ok(String::new());
        }
        let set = fitted.map(|values| ParameterSet::of_fitted(&document, &values));
        let answer = run_analyses(&analyses, &mut engines, &request, set.as_ref()).map_err(
            |miss| match miss {
                Miss::Failed(error) => error,
                Miss::Pending => FitProblemError::analysis(
                    "the engine of the batch left an evaluation of the analyses untold",
                ),
            },
        )?;
        serde_json::to_string(&answer)
            .map_err(|error| FitProblemError::analysis(format!("the answer as JSON: {error}")))
    });
    answer.map_err(fitproblem_error)
}

/// The function of the host which derives the values of the groups of a document from a
/// callable of python, `derive(question)`: the question of the document,
/// `{"points": [{"index", "group", "condition", "targets", "values"}, ...]}` (`values` by the id
/// of an entity, an external parameter by its own id), answered by
/// `{"values": [[value of every target] of every point], "errors": [{"index", "message"}]}`.
fn document_derive_of(derive: Bound<'_, PyAny>) -> Arc<sbmlsim_fitproblem::derive::DocumentDerive> {
    let derive: Py<PyAny> = derive.unbind();
    Arc::new(
        move |question: &sbmlsim_fitproblem::derive::DeriveQuestion| -> Result<sbmlsim_abi::HostDerived, String> {
            Python::attach(|py| crate::runtime::derived_answer(py, &derive, question))
        },
    )
}

/// The problem of a document on the batch of the engine, built once: the residual vector, the
/// cost, the jacobians, the evaluation and the curves of its mappings, the predictions of a
/// subject, its analyses and its fit (since 0.48.0), see `sbmlsim_core.fitproblem`.
#[pyclass(frozen, module = "sbmlsim_core", name = "DocumentProblem")]
pub(crate) struct DocumentProblemPy {
    problem: sbmlsim_fitproblem::DocumentProblem,
}

/// The constructor of a `DocumentProblem`: a document (its JSON text), its models (as
/// `fitproblem_build` reads them), the loaded models of the fit of its request of the cost and of
/// its request of the evaluation (none where the evaluation is no request), the threads and the
/// functions of the host. Raises `FitProblemError` for a document which cannot be planned or
/// fitted, a document whose groups derive values without `derive`. `draw_seed` (an integer of
/// [0, 2^64)) is the seed of the draws of distrib of the models; a document of models with
/// draws without it raises `FitProblemError` naming it.
#[pyfunction]
#[pyo3(signature = (document, models, cost, evaluation, *, threads=None, observe=None, derive=None, draw_seed=None))]
#[allow(clippy::too_many_arguments)]
pub(crate) fn fitproblem_document_problem(
    py: Python<'_>,
    document: &str,
    models: &Bound<'_, PyDict>,
    cost: &Bound<'_, PyDict>,
    evaluation: Option<&Bound<'_, PyDict>>,
    threads: Option<usize>,
    observe: Option<Bound<'_, PyAny>>,
    derive: Option<Bound<'_, PyAny>>,
    draw_seed: Option<Bound<'_, PyAny>>,
) -> PyResult<DocumentProblemPy> {
    let draw_seed = draw_seed
        .as_ref()
        .map(crate::sensitivity::seed_of)
        .transpose()?;
    let document = document_of(document)?;
    let inputs = models_of(py, models)?;
    let cost = crate::runtime::models_of(cost)?;
    let evaluation = evaluation.map(crate::runtime::models_of).transpose()?;
    let observe = observe.map(crate::runtime::host_of);
    let derive = derive.map(document_derive_of);
    let problem = py
        .detach(|| {
            sbmlsim_fitproblem::DocumentProblem::new(
                &document, &inputs, cost, evaluation, threads, observe, derive, draw_seed,
            )
        })
        .map_err(fitproblem_error)?;
    Ok(DocumentProblemPy { problem })
}

impl DocumentProblemPy {
    fn point(&self, x: Vec<f64>) -> PyResult<Vec<f64>> {
        let wanted = self.problem.document().parameters.len();
        if x.len() != wanted {
            return Err(PyValueError::new_err(format!(
                "the problem has {wanted} parameters and the point has {} values",
                x.len()
            )));
        }
        if let Some(value) = x.iter().find(|value| !value.is_finite()) {
            return Err(PyValueError::new_err(format!(
                "the point of the search space has the value {value}, which is not finite"
            )));
        }
        Ok(x)
    }

    fn matrix<'py>(
        py: Python<'py>,
        values: Vec<f64>,
        rows: usize,
        columns: usize,
    ) -> PyResult<Bound<'py, numpy::PyArray2<f64>>> {
        let array =
            numpy::ndarray::Array2::from_shape_vec((rows, columns), values).map_err(|error| {
                PyRuntimeError::new_err(format!("the jacobian has no shape: {error}"))
            })?;
        Ok(numpy::PyArray2::from_owned_array(py, array))
    }
}

#[pymethods]
impl DocumentProblemPy {
    /// The ids of the parameters, in the order of a point.
    #[getter]
    fn parameters(&self) -> Vec<String> {
        self.problem
            .document()
            .parameters
            .iter()
            .map(|p| p.id.clone())
            .collect()
    }

    /// The length of the residual vector of the problem.
    #[getter]
    fn n_residuals(&self) -> usize {
        self.problem.n_residuals()
    }

    /// The number of the rows of the priors, the last ones of the residual vector.
    #[getter]
    fn prior_rows(&self) -> usize {
        self.problem.prior_rows()
    }

    /// The constant of the cost (sbmlsim's `_cost_offset`).
    #[getter]
    fn offset(&self) -> f64 {
        self.problem.offset()
    }

    /// Why the problem has no jacobian of the forward sensitivities, `None` for one which has.
    #[getter]
    fn refused_jacobian(&self, py: Python<'_>) -> Option<String> {
        py.detach(|| self.problem.refused_jacobian())
    }

    /// The residual vector of the problem at a point of its search space and whether its
    /// evaluation failed.
    fn residuals<'py>(
        &self,
        py: Python<'py>,
        x: Vec<f64>,
    ) -> PyResult<(Bound<'py, numpy::PyArray1<f64>>, bool)> {
        Ok(self.residuals_many(py, vec![x])?.remove(0))
    }

    /// The residual vectors of points, one batch of the engine, each with whether its
    /// evaluation failed.
    fn residuals_many<'py>(
        &self,
        py: Python<'py>,
        xs: Vec<Vec<f64>>,
    ) -> PyResult<Vec<(Bound<'py, numpy::PyArray1<f64>>, bool)>> {
        let xs = xs
            .into_iter()
            .map(|x| self.point(x))
            .collect::<PyResult<Vec<_>>>()?;
        let rows = py
            .detach(|| self.problem.residuals(&xs))
            .map_err(fitproblem_error)?;
        Ok(rows
            .into_iter()
            .map(|rows| (numpy::PyArray1::from_vec(py, rows.values), rows.failed))
            .collect())
    }

    /// The cost of a point, infinite for a failed evaluation.
    fn cost(&self, py: Python<'_>, x: Vec<f64>) -> PyResult<f64> {
        let x = self.point(x)?;
        Ok(py
            .detach(|| self.problem.cost(std::slice::from_ref(&x)))
            .map_err(fitproblem_error)?[0])
    }

    /// The costs of points, one batch of the engine.
    fn cost_many(&self, py: Python<'_>, xs: Vec<Vec<f64>>) -> PyResult<Vec<f64>> {
        let xs = xs
            .into_iter()
            .map(|x| self.point(x))
            .collect::<PyResult<Vec<_>>>()?;
        py.detach(|| self.problem.cost(&xs))
            .map_err(fitproblem_error)
    }

    /// The residuals of the data without the rows of the priors, their cost, the number of the
    /// data points and whether the evaluation failed.
    fn data_residuals<'py>(
        &self,
        py: Python<'py>,
        x: Vec<f64>,
    ) -> PyResult<(Bound<'py, numpy::PyArray1<f64>>, f64, u64, bool)> {
        let x = self.point(x)?;
        let (residuals, cost, n, failed) = py
            .detach(|| self.problem.data_residuals(&x))
            .map_err(fitproblem_error)?;
        Ok((numpy::PyArray1::from_vec(py, residuals), cost, n, failed))
    }

    /// The jacobian of the residuals of the data at a point, `{"values", "jacobian_of",
    /// "step"}`: of the sensitivities where the problem has them (`of="auto"` without a step),
    /// else of the central differences at `step` (`of` `"auto"`, `"sensitivities"` or
    /// `"central_differences"`).
    #[pyo3(signature = (x, *, step=None, of="auto"))]
    fn jacobian<'py>(
        &self,
        py: Python<'py>,
        x: Vec<f64>,
        step: Option<f64>,
        of: &str,
    ) -> PyResult<Bound<'py, PyDict>> {
        let x = self.point(x)?;
        let of: sbmlsim_fitproblem::analyses::JacobianOf =
            serde_json::from_value(serde_json::Value::String(of.to_string())).map_err(|_| {
                PyValueError::new_err(format!(
                    "the jacobian of '{of}' is none of auto, sensitivities and \
                     central_differences"
                ))
            })?;
        let k = x.len();
        let jacobian = py
            .detach(|| self.problem.jacobian(&x, step, of))
            .map_err(fitproblem_error)?;
        let out = PyDict::new(py);
        out.set_item(
            "values",
            Self::matrix(py, jacobian.values, jacobian.rows, k)?,
        )?;
        out.set_item("jacobian_of", jacobian.jacobian_of)?;
        out.set_item("step", jacobian.step)?;
        Ok(out)
    }

    /// The jacobian an optimizer steps with at a point, `(n_residuals, parameters)`.
    fn optimizer_jacobian<'py>(
        &self,
        py: Python<'py>,
        x: Vec<f64>,
    ) -> PyResult<Bound<'py, numpy::PyArray2<f64>>> {
        let x = self.point(x)?;
        let k = x.len();
        let values = py
            .detach(|| self.problem.optimizer_jacobian(&x))
            .map_err(fitproblem_error)?;
        Self::matrix(py, values, self.problem.n_residuals(), k)
    }

    /// The evaluation of every evaluated mapping at a point, one dict per mapping: `mapping`,
    /// `predictions`, `simulated`, `weighted`, `scale` (`None` for least squares) and
    /// `offset`.
    fn evaluate<'py>(&self, py: Python<'py>, x: Vec<f64>) -> PyResult<Bound<'py, PyAny>> {
        let x = self.point(x)?;
        let evaluated = py
            .detach(|| self.problem.evaluate(&x))
            .map_err(fitproblem_error)?;
        pythonize::pythonize(py, &evaluated)
            .map_err(|error| PyRuntimeError::new_err(format!("the evaluation: {error}")))
    }

    /// The curve of a report of every evaluated mapping at a point, one dict per mapping:
    /// `mapping`, `x`, `y` and `refused` (why it has none, else `None`).
    fn curves<'py>(&self, py: Python<'py>, x: Vec<f64>) -> PyResult<Bound<'py, PyAny>> {
        let x = self.point(x)?;
        let curves = py
            .detach(|| self.problem.curves(&x))
            .map_err(fitproblem_error)?;
        pythonize::pythonize(py, &curves)
            .map_err(|error| PyRuntimeError::new_err(format!("the curves: {error}")))
    }

    /// One row of IPRED per draw in parameter units, and the failure flags.
    fn draw_predictions<'py>(
        &self,
        py: Python<'py>,
        draws: Vec<Vec<f64>>,
    ) -> PyResult<(Bound<'py, numpy::PyArray2<f64>>, Vec<bool>)> {
        let rows = py
            .detach(|| self.problem.draw_predictions(&draws))
            .map_err(fitproblem_error)?;
        let width = rows.first().map_or(0, |r| r.values.len());
        let failed = rows.iter().map(|row| row.failed).collect();
        let values = rows.into_iter().flat_map(|row| row.values).collect();
        Ok((Self::matrix(py, values, draws.len(), width)?, failed))
    }

    /// The predictions of subjects, one batch of the engine: per subject the values of the
    /// parameters in their units and the factors of `targets` in their order, of the mappings
    /// `indices` (every evaluated mapping without); per subject and mapping of the document its
    /// predictions, `NaN` of one not predicted, and whether its simulation failed. The problems
    /// of a set of targets and mappings are prepared once and kept on the handle.
    #[pyo3(signature = (subjects, targets, *, indices=None))]
    fn subject_predictions(
        &self,
        py: Python<'_>,
        subjects: Vec<(Vec<f64>, Vec<f64>)>,
        targets: Vec<String>,
        indices: Option<Vec<usize>>,
    ) -> PyResult<Vec<(Vec<Vec<f64>>, bool)>> {
        py.detach(|| {
            self.problem
                .subject_predictions(&subjects, &targets, indices.as_deref())
        })
        .map_err(fitproblem_error)
    }

    /// The predictions of the mappings `indices` at a point of the search space, simulating the
    /// conditions their curves read and no other: per mapping of the document its predictions as
    /// simulated (`NaN` of one not predicted) and whether the simulation failed; the bits of the
    /// predictions of `evaluate`.
    fn predictions(
        &self,
        py: Python<'_>,
        x: Vec<f64>,
        indices: Vec<usize>,
    ) -> PyResult<(Vec<Vec<f64>>, bool)> {
        let x = self.point(x)?;
        py.detach(|| self.problem.predictions(&x, &indices))
            .map_err(fitproblem_error)
    }

    /// The number of the sets of targets and mappings whose subjects the handle prepared.
    #[getter]
    fn subject_problems(&self) -> usize {
        self.problem.subject_problems()
    }

    /// The analyses of a request (its JSON text) on the problems of the handle, at its
    /// parameter set or at the values `fitted`; the answer as its JSON text.
    #[pyo3(signature = (request, *, fitted=None))]
    fn analyses(
        &self,
        py: Python<'_>,
        request: &str,
        fitted: Option<Vec<f64>>,
    ) -> PyResult<String> {
        let request: sbmlsim_fitproblem::analyses::AnalysisRequest = serde_json::from_str(request)
            .map_err(|error| {
                fitproblem_error(FitProblemError::analysis(format!(
                    "The request of the analyses: {error}"
                )))
            })?;
        // on a thread of its own, so an interrupt of python stops a sampling of the posterior
        // after its batch
        let problem = &self.problem;
        let answer = crate::runtime::reported(py, None, |stop, _| {
            problem.analyses_stopping(&request, fitted.as_deref(), Some(stop))
        })?
        .map_err(fitproblem_error)?;
        serde_json::to_string(&answer)
            .map_err(|error| PyRuntimeError::new_err(format!("the answer as JSON: {error}")))
    }

    /// Fits the document with the options of a fit (their JSON text, as `fitproblem_build`
    /// reads them) on the problems of the handle, `on_run(index, run)` called with every run
    /// which finished and the analyses of `identifiability` (a JSON text) at the best run; the
    /// answer as `LoadedModel.fit` gives it, with `identifiability` the JSON text of the answer
    /// of the analyses where they ran. The fit holds the engines of the handle until it ends,
    /// so an `on_run` which evaluates on the handle waits until then, see
    /// `DocumentProblem.fit`.
    #[pyo3(signature = (options, *, on_run=None, identifiability=None))]
    fn fit<'py>(
        &self,
        py: Python<'py>,
        options: &str,
        on_run: Option<Bound<'py, PyAny>>,
        identifiability: Option<&str>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let options = fit_options(options)?;
        let identifiability: Option<sbmlsim_fitproblem::analyses::AnalysisRequest> =
            identifiability
                .map(|text| {
                    serde_json::from_str(text).map_err(|error| {
                        fitproblem_error(FitProblemError::analysis(format!(
                            "The request of the analyses: {error}"
                        )))
                    })
                })
                .transpose()?;
        let problem = &self.problem;
        let fit = crate::runtime::reported(py, on_run.as_ref(), |stop, report| {
            problem.fit(&options, stop, report, identifiability.as_ref())
        })?
        .map_err(|error| match error {
            sbmlsim_fitproblem::native::DocumentFitError::Analyses(error) => {
                fitproblem_error(error)
            }
            sbmlsim_fitproblem::native::DocumentFitError::Fit(error) => {
                crate::errors::fit_error(error)
            }
        })?;
        let answer = pythonize::pythonize(py, &fit.fit)
            .map_err(|error| PyRuntimeError::new_err(format!("the answer: {error}")))?;
        if let Some(analyses) = &fit.identifiability {
            let text = serde_json::to_string(analyses)
                .map_err(|error| PyRuntimeError::new_err(format!("the analyses: {error}")))?;
            answer.set_item("identifiability", text)?;
        }
        Ok(answer)
    }

    fn __repr__(&self) -> String {
        format!(
            "DocumentProblem(id={:?}, parameters={}, residuals={})",
            self.problem.document().id,
            self.problem.document().parameters.len(),
            self.problem.n_residuals()
        )
    }
}
