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

use pyo3::exceptions::{PyRuntimeError, PyTypeError};
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList, PyString, PyTuple};
use sbmlsim_abi::ModelDescription;
use sbmlsim_fitproblem::{FitModel, FitProblem, FitProblemError, ModelInput, Planned};

use crate::compile::CompiledModel;
use crate::errors::fitproblem_error;
use crate::runtime::LoadedModel;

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

    /// Compiles the model of the fit, with the default options of `compile_sbml`; raises
    /// `FitProblemError` for a model the compiler refuses.
    fn compile(&self, py: Python<'_>) -> PyResult<CompiledModel> {
        let compiled = py
            .detach(|| self.model.compile())
            .map_err(fitproblem_error)?;
        Ok(CompiledModel::of(compiled))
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
            let compiled = py
                .detach(|| {
                    sbmlsim_compiler::compile(&sbml, &sbmlsim_compiler::CompileOptions::default())
                })
                .map_err(|err| {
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
/// model by its id). `fit`, the JSON text of the options of a fit of the document
/// (`sbmlsim_fitproblem::FitOptions`), gives the request of the cost the optimizer and the
/// starts of that fit.
///
/// Raises `FitProblemError` for a document which cannot be planned, the gaps of a problem the
/// engine does not fit among them, and for options of a fit it does not run.
#[pyfunction]
#[pyo3(signature = (document, models, fit=None))]
pub(crate) fn fitproblem_build<'py>(
    py: Python<'py>,
    document: &str,
    models: &Bound<'py, PyDict>,
    fit: Option<&str>,
) -> PyResult<Bound<'py, PyDict>> {
    let document = document_of(document)?;
    let models = models_of(py, models)?;
    let options = sbmlsim_fitproblem::Options {
        fit: fit.map(fit_options).transpose()?,
    };
    let built = py
        .detach(|| sbmlsim_fitproblem::build_with(&document, &models, &options))
        .map_err(fitproblem_error)?;
    let out = PyDict::new(py);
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
/// Returns the answer as its JSON text (`NaN` is `null`, an infinity `"inf"`/`"-inf"`), empty
/// for a check. Raises `FitProblemError` for a document which cannot be planned and for what
/// the analyses refuse (of the kinds `analysis` and `unsupported`).
#[pyfunction]
#[pyo3(signature = (document, models, cost, evaluation, request, *, fitted=None, check=false, threads=None, observe=None))]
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
) -> PyResult<String> {
    use sbmlsim_fitproblem::analyses::{
        Analyses, AnalysisRequest, JacobianOf, Miss, ParameterSet, run_analyses,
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
    let answer = py.detach(|| -> Result<String, FitProblemError> {
        let built = sbmlsim_fitproblem::build(&document, &inputs)?;
        let mut analyses = Analyses::new(&document, &built)?;
        if let Some(predictive) = &request.predictive_check {
            analyses = analyses.with_variability(&inputs, &predictive.variability)?;
        }
        let mut engines = Engines::new(&analyses, cost, evaluation, threads, observe);
        if check {
            request.check(&analyses)?;
            let required = request
                .fisher
                .as_ref()
                .is_some_and(|f| f.jacobian == JacobianOf::Sensitivities);
            if required && let Some(refused) = engines.refused_sensitivities() {
                return Err(FitProblemError::unsupported(format!(
                    "'{}': the jacobian of the Fisher information cannot come from the engine: \
                     {refused}.",
                    document.id
                )));
            }
            return Ok(String::new());
        }
        let factors = sbmlsim_fitproblem::analyses::factors(&document);
        let set = fitted.map(|values| ParameterSet {
            sid: "fit".to_string(),
            values: sbmlsim_scan::Ordered(
                document
                    .parameters
                    .iter()
                    .zip(values.iter().zip(&factors))
                    .map(|(p, (value, factor))| (p.id.clone(), value / factor))
                    .collect(),
            ),
        });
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
