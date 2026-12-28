//! The PEtab v2 problems of `sbmlsim-petab` as objects of python, `sbmlsim_core.petab`.
//!
//! A problem is read, compiled and evaluated in Rust: the files are read by the reader of the
//! crate (from a directory, or from bytes a caller gives), the math of its tables is the math
//! of the compiler, every simulation runs on the native engine and the GIL is held for none of
//! it.

use std::collections::HashMap;

use numpy::{PyArray1, PyArray2};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyDict, PyTuple};
use sbmlsim_abi::{IntegratorSettings, Tolerance};
use sbmlsim_petab::{
    DataAtChange, Evaluation, Executor, ExtensionPolicy, Options, PetabError, PetabProblem, Plan,
};

use crate::errors::{CompileError, SbmlsimCoreError, UnsupportedError};
use crate::runtime::Runtime;

fn petab_error(error: PetabError) -> PyErr {
    match error {
        PetabError::Compile { .. } => CompileError::new_err(error.to_string()),
        PetabError::Unsupported(_) => UnsupportedError::new_err(error.to_string()),
        PetabError::Engine(_) => SbmlsimCoreError::new_err(error.to_string()),
        _ => PyValueError::new_err(error.to_string()),
    }
}

/// The options of a plan from the keywords of python.
fn options(
    relative_tolerance: Option<f64>,
    absolute_tolerance: Option<f64>,
    data_at_change: Option<&str>,
    extension: &str,
) -> PyResult<Options> {
    let mut options = Options::default();
    if relative_tolerance.is_some() || absolute_tolerance.is_some() {
        let mut settings = IntegratorSettings {
            relative_tolerance: 1e-8,
            ..IntegratorSettings::default()
        };
        if let Some(relative) = relative_tolerance {
            settings.relative_tolerance = relative;
        }
        if let Some(absolute) = absolute_tolerance {
            settings.absolute_tolerance = Tolerance::Scalar(absolute);
        }
        options.integrator = Some(settings);
    }
    options.data_at_change = match data_at_change {
        None => None,
        Some("after") => Some(DataAtChange::After),
        Some("before") => Some(DataAtChange::Before),
        Some(other) => {
            return Err(PyValueError::new_err(format!(
                "data_at_change is 'after' or 'before', not '{other}'"
            )));
        }
    };
    options.extension = match extension {
        "read" => ExtensionPolicy::Read,
        "ignore" => ExtensionPolicy::Ignore,
        other => {
            return Err(PyValueError::new_err(format!(
                "extension is 'read' or 'ignore', not '{other}'"
            )));
        }
    };
    Ok(options)
}

/// A PEtab v2 problem, compiled and loaded into the native engine.
#[pyclass(frozen, module = "sbmlsim_core", name = "PetabProblem")]
pub(crate) struct PetabProblemPy {
    executor: Executor,
    networks: Vec<sbmlsim_petab::sciml::Summary>,
    simulation_metadata: PyOnceLock<Py<PyDict>>,
}

impl PetabProblemPy {
    fn plan(&self) -> &Plan {
        self.executor.plan()
    }

    /// The values of the estimated parameters, their nominal values without.
    fn point(&self, x: Option<Vec<f64>>) -> PyResult<Vec<f64>> {
        let wanted = self.plan().estimated().len();
        match x {
            None => Ok(self.plan().nominal()),
            Some(x) if x.len() == wanted => Ok(x),
            Some(x) => Err(PyValueError::new_err(format!(
                "the problem estimates {wanted} parameters and the point has {} values",
                x.len()
            ))),
        }
    }

    /// The problem of a plan, its models loaded into `runtime`, the embedded runtime of the
    /// crate (with its default deadline) without one.
    fn of(
        problem: &PetabProblem,
        options: &Options,
        runtime: Option<&sbmlsim_host::NativeRuntime>,
    ) -> PyResult<Self> {
        let plan = Plan::new(problem, options).map_err(petab_error)?;
        let executor = match runtime {
            Some(runtime) => Executor::with_native_runtime(plan, runtime),
            None => Executor::new(plan),
        }
        .map_err(petab_error)?;
        Ok(PetabProblemPy {
            executor,
            networks: problem.networks.iter().map(|n| n.summary.clone()).collect(),
            simulation_metadata: PyOnceLock::new(),
        })
    }
}

fn evaluation_dict<'py>(
    py: Python<'py>,
    plan: &Plan,
    evaluation: Evaluation,
    simulation_table: bool,
) -> PyResult<Bound<'py, PyDict>> {
    let out = PyDict::new(py);
    out.set_item("llh", evaluation.llh)?;
    out.set_item("chi2", evaluation.chi2)?;
    out.set_item("log_prior", evaluation.log_prior)?;
    out.set_item("unnorm_log_posterior", evaluation.unnorm_log_posterior())?;
    let priors = PyDict::new(py);
    for (id, value) in &evaluation.log_priors {
        priors.set_item(id, value)?;
    }
    out.set_item("log_priors", priors)?;
    if simulation_table {
        out.set_item("simulation_table", plan.simulation_table(&evaluation))?;
    }
    out.set_item("simulated", PyArray1::from_vec(py, evaluation.simulated))?;
    out.set_item("sigma", PyArray1::from_vec(py, evaluation.sigma))?;
    out.set_item(
        "log_likelihoods",
        PyArray1::from_vec(py, evaluation.log_likelihoods),
    )?;
    out.set_item("failures", evaluation.failures)?;
    Ok(out)
}

#[pymethods]
impl PetabProblemPy {
    /// The backend, the code which runs the functions and the metadata of the library of the C
    /// target of each edited PEtab model.
    #[getter]
    fn model_provenance<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let out = PyDict::new(py);
        for (planned, loaded) in self.plan().models.iter().zip(self.executor.loaded_models()) {
            let item = PyDict::new(py);
            item.set_item("backend", loaded.backend())?;
            item.set_item("native_code", loaded.native_code())?;
            item.set_item(
                "native_c",
                pythonize::pythonize(py, &loaded.native_c_provenance())?,
            )?;
            out.set_item(&planned.id, item)?;
        }
        Ok(out)
    }

    /// Reads a problem from its YAML file, with the files it names next to it.
    ///
    /// `relative_tolerance` and `absolute_tolerance` are the ones of the integrator (the ones
    /// of the extension `sbmlsim` of the problem, else `1e-8` and `1e-12`),
    /// `data_at_change` the state a measurement at a change reads (`"after"`, PEtab's, unless
    /// the extension says otherwise) and `extension` whether the extension `sbmlsim` is read
    /// (`"read"`) or ignored (`"ignore"`). `runtime` is the `Runtime` the models of the problem
    /// are loaded into, so its deadline and its memory bound apply to every simulation of the
    /// problem (since 0.54.1); without one they are loaded into a runtime of the default
    /// deadline of 30 s. `parameter_jacobian` compiles the models with the analytic parameter
    /// Jacobian, which the forward sensitivities of `fit_problem(jacobian="sensitivities")`
    /// integrate instead of a difference quotient of `df/dp`: faster and exact for them, at
    /// the cost of a longer compilation. `seed` (an integer of [0, 2^64)) is the seed of the
    /// draws of distrib of the models: every simulation of the plan draws from the child seed
    /// of its index, at every evaluation the same; none without it, which a model with draws
    /// refuses.
    #[staticmethod]
    #[allow(clippy::too_many_arguments)]
    #[pyo3(signature = (yaml, *, relative_tolerance=None, absolute_tolerance=None, data_at_change=None, extension="read", runtime=None, parameter_jacobian=false, seed=None))]
    fn from_yaml(
        py: Python<'_>,
        yaml: std::path::PathBuf,
        relative_tolerance: Option<f64>,
        absolute_tolerance: Option<f64>,
        data_at_change: Option<&str>,
        extension: &str,
        runtime: Option<PyRef<'_, Runtime>>,
        parameter_jacobian: bool,
        seed: Option<Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let mut options = options(
            relative_tolerance,
            absolute_tolerance,
            data_at_change,
            extension,
        )?;
        options.parameter_jacobian = parameter_jacobian;
        options.seed = seed.as_ref().map(crate::sensitivity::seed_of).transpose()?;
        let runtime = runtime.as_deref().map(Runtime::host);
        py.detach(|| {
            let problem = PetabProblem::from_path(yaml).map_err(petab_error)?;
            PetabProblemPy::of(&problem, &options, runtime)
        })
    }

    /// Reads a problem from the contents of its files, by their names: the YAML file `yaml`
    /// and every file it names, as `bytes`. The keywords are the ones of `from_yaml`.
    #[staticmethod]
    #[pyo3(signature = (files, yaml, *, relative_tolerance=None, absolute_tolerance=None, data_at_change=None, extension="read", runtime=None, parameter_jacobian=false, seed=None))]
    #[allow(clippy::too_many_arguments)]
    fn from_files(
        py: Python<'_>,
        files: HashMap<String, Vec<u8>>,
        yaml: &str,
        relative_tolerance: Option<f64>,
        absolute_tolerance: Option<f64>,
        data_at_change: Option<&str>,
        extension: &str,
        runtime: Option<PyRef<'_, Runtime>>,
        parameter_jacobian: bool,
        seed: Option<Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let mut options = options(
            relative_tolerance,
            absolute_tolerance,
            data_at_change,
            extension,
        )?;
        options.parameter_jacobian = parameter_jacobian;
        options.seed = seed.as_ref().map(crate::sensitivity::seed_of).transpose()?;
        let runtime = runtime.as_deref().map(Runtime::host);
        py.detach(|| {
            let problem = PetabProblem::read(yaml, &files).map_err(petab_error)?;
            PetabProblemPy::of(&problem, &options, runtime)
        })
    }

    /// All fitted and frozen network weights as one PEtab SciML HDF5 file.
    #[pyo3(signature = (x=None))]
    fn network_arrays<'py>(
        &self,
        py: Python<'py>,
        x: Option<Vec<f64>>,
    ) -> PyResult<Bound<'py, pyo3::types::PyBytes>> {
        let values = self.point(x)?;
        let bytes = py
            .detach(|| self.plan().network_arrays(&values))
            .map_err(petab_error)?;
        Ok(pyo3::types::PyBytes::new(py, &bytes))
    }

    /// Summary of each network, without copying its weight arrays into Python.
    #[getter]
    fn networks<'py>(&self, py: Python<'py>) -> PyResult<Vec<Bound<'py, PyDict>>> {
        self.networks
            .iter()
            .map(|n| {
                let item = PyDict::new(py);
                item.set_item("id", &n.id)?;
                item.set_item("pattern", &n.pattern)?;
                item.set_item("inputs", &n.inputs)?;
                item.set_item("outputs", &n.outputs)?;
                item.set_item("layers", &n.layers)?;
                item.set_item("parameters", n.parameters)?;
                item.set_item("estimated", n.estimated)?;
                Ok(item)
            })
            .collect()
    }

    /// The ids of the estimated parameters, in the order of a point.
    #[getter]
    fn parameters(&self) -> Vec<String> {
        self.plan()
            .estimated()
            .into_iter()
            .map(|k| self.plan().parameters[k].id.clone())
            .collect()
    }

    /// The nominal values of the estimated parameters, where PEtab evaluates a problem.
    #[getter]
    fn nominal(&self) -> Vec<f64> {
        self.plan().nominal()
    }

    /// The bounds of the estimated parameters, as `(lower, upper)`.
    #[getter]
    fn bounds(&self) -> (Vec<f64>, Vec<f64>) {
        self.plan()
            .estimated()
            .into_iter()
            .map(|k| {
                (
                    self.plan().parameters[k].lower,
                    self.plan().parameters[k].upper,
                )
            })
            .unzip()
    }

    /// Columns shared by every simulation table, in measurement order.
    #[getter]
    fn simulation_metadata<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let metadata = self
            .simulation_metadata
            .get_or_try_init(py, || -> PyResult<_> {
                let plan = self.plan();
                let rows = &plan.measurements;
                let columns = PyDict::new(py);
                if plan.models.len() > 1 {
                    columns.set_item(
                        "modelId",
                        PyTuple::new(
                            py,
                            rows.iter()
                                .map(|m| &plan.models[plan.simulations[m.simulation].model].id),
                        )?,
                    )?;
                }
                columns.set_item(
                    "observableId",
                    PyTuple::new(py, rows.iter().map(|m| &m.observable))?,
                )?;
                columns.set_item(
                    "experimentId",
                    PyTuple::new(
                        py,
                        rows.iter().map(|m| m.experiment.as_deref().unwrap_or("")),
                    )?,
                )?;
                columns.set_item("time", PyTuple::new(py, rows.iter().map(|m| m.time))?)?;
                Ok(columns.unbind())
            })?;
        metadata.bind(py).copy()
    }

    /// The number of measurements.
    #[getter]
    fn n_measurements(&self) -> usize {
        self.plan().measurements.len()
    }

    /// The number of simulations of an evaluation, one per experiment of a model.
    #[getter]
    fn n_simulations(&self) -> usize {
        self.plan().simulations.len()
    }

    /// The requests of `simulation/1` of every simulation at a point, the nominal values
    /// without, as dicts.
    #[pyo3(signature = (x=None))]
    fn requests<'py>(&self, py: Python<'py>, x: Option<Vec<f64>>) -> PyResult<Bound<'py, PyAny>> {
        let x = self.point(x)?;
        pythonize::pythonize(py, &self.plan().requests(&x))
            .map_err(|error| PyValueError::new_err(error.to_string()))
    }

    /// Evaluates the problem at a point, the nominal values without: a dict of `llh`, `chi2`,
    /// `log_prior`, `log_priors` (by parameter), `unnorm_log_posterior`, `simulated` and
    /// `sigma` (one per measurement, in the order of the measurement table),
    /// `simulation_table` (the TSV of PEtab) and `failures` (the simulations which failed,
    /// with their messages). Pass `simulation_table=False` to omit the TSV.
    ///
    /// With `sensitivities=True` the simulations integrate their forward sensitivities, and
    /// `simulated_sensitivities` are the derivatives of `simulated` in the estimated parameters
    /// (an array of one row per measurement and one column per estimated parameter, on their
    /// linear scale, as `x`), exact to the tolerances of the integration: `NaN` in a row whose
    /// simulation failed or refused the sensitivities (a model of algebraic rules or delays),
    /// which `failures` then names. A simulation whose sensitivities fail to integrate, or are
    /// not finite, where its simulation succeeds takes the central differences of its simulated
    /// values instead, as the jacobian of a fit does; `fallbacks` counts those simulations.
    #[pyo3(signature = (x=None, *, simulation_table=true, sensitivities=false))]
    fn evaluate<'py>(
        &self,
        py: Python<'py>,
        x: Option<Vec<f64>>,
        simulation_table: bool,
        sensitivities: bool,
    ) -> PyResult<Bound<'py, PyDict>> {
        let x = self.point(x)?;
        if !sensitivities {
            let evaluation = py.detach(|| self.executor.evaluate(&x));
            return evaluation_dict(py, self.plan(), evaluation, simulation_table);
        }
        let evaluated = py
            .detach(|| self.executor.evaluate_sensitivities(&x))
            .map_err(petab_error)?;
        let out = evaluation_dict(py, self.plan(), evaluated.evaluation, simulation_table)?;
        out.set_item("fallbacks", evaluated.fallbacks.len())?;
        let rows = self.plan().measurements.len();
        let array = numpy::ndarray::Array2::from_shape_vec((rows, x.len()), evaluated.derivatives)
            .map_err(|error| PyValueError::new_err(error.to_string()))?;
        out.set_item(
            "simulated_sensitivities",
            PyArray2::from_owned_array(py, array),
        )?;
        Ok(out)
    }

    /// The log-likelihood of PEtab at a point, the nominal values without.
    #[pyo3(signature = (x=None))]
    fn llh(&self, py: Python<'_>, x: Option<Vec<f64>>) -> PyResult<f64> {
        let x = self.point(x)?;
        Ok(py.detach(|| self.executor.evaluate(&x)).llh)
    }

    /// The problem of the fit of the engine, a `FitProblem` whose cost is the negative log
    /// posterior of PEtab plus `cost_offset`, for an optimizer which stays in python.
    ///
    /// `jacobian` is where its jacobian comes from: `"auto"`, what is fastest for the model
    /// (the finite differences today), `"sensitivities"`, the forward sensitivities of every
    /// experiment, accurate to the tolerances of the integrator (a problem whose experiments
    /// do not carry them refuses its jacobian, `FitProblem.refused_jacobian`), or
    /// `"difference_quotient"`, the forward differences over a relative step of `1e-3`, or
    /// `"central_differences"`, the central differences over the same step, twice the
    /// simulations of the forward ones for derivatives exact to the square of the step.
    /// `hierarchical` gives the problem of the hierarchical fit (see `fit`), whose parameters
    /// are the estimated ones which are no inner parameter.
    #[pyo3(signature = (*, threads=None, jacobian="auto", hierarchical=false))]
    fn fit_problem(
        &self,
        py: Python<'_>,
        threads: Option<usize>,
        jacobian: &str,
        hierarchical: bool,
    ) -> PyResult<crate::fit::FitProblem> {
        let choice = match jacobian {
            "auto" => sbmlsim_fit::JacobianChoice::Auto,
            "sensitivities" => sbmlsim_fit::JacobianChoice::Sensitivities,
            "difference_quotient" => sbmlsim_fit::JacobianChoice::DifferenceQuotient,
            "central_differences" => sbmlsim_fit::JacobianChoice::CentralDifferences,
            other => {
                return Err(PyValueError::new_err(format!(
                    "jacobian: {other:?} is none of \"auto\", \"sensitivities\", \
                     \"difference_quotient\" and \"central_differences\""
                )));
            }
        };
        let threads = threads.unwrap_or_else(default_threads);
        let problem = py
            .detach(|| {
                let start = self.plan().nominal();
                if hierarchical {
                    return self.executor.hierarchical_problem(&start, choice, threads);
                }
                let mut definition = self.executor.definition(&start)?;
                definition.jacobian = choice;
                self.executor.problem_of(definition, threads)
            })
            .map_err(petab_error)?;
        Ok(crate::fit::FitProblem::new(problem))
    }

    /// What the cost of `fit_problem` carries on top of PEtab's objective.
    #[getter]
    fn cost_offset(&self) -> PyResult<f64> {
        self.executor.cost_offset().map_err(petab_error)
    }

    /// Fits the estimated parameters with an optimizer of the engine, from their nominal
    /// values or from several starts; `settings` is the `optimizer` of a request of `fit/1`
    /// (`{"algorithm": "trust_region", "max_iterations": 100}` by default), whose
    /// `gradient_tolerance`, `step_tolerance` and `cost_tolerance` are the relative tolerance
    /// of the integrator, at least `1e-8`, where it gives none.
    ///
    /// `starts` is the points the fits start from (the values of the estimated parameters) or
    /// their number: the nominal values and `starts - 1` points of `draw_starts` with `seed` and
    /// `sampling` (`"uniform"` in the space of the fit, or `"prior"` from the priors of the
    /// parameters); the nominal values alone without. The runs run next to each other on
    /// `threads` threads, the run `k` the run `k` of an evolution, as the start `k` of a fit of
    /// a page.
    ///
    /// Gives a dict of the best run, the one of the lowest objective: the values `x`, PEtab's
    /// `objective` (the negative log posterior, the negative log-likelihood of a problem
    /// without priors), the `cost` of the engine, the `status` of the optimizer, the
    /// `polish_status` of the polish of an evolution (`None` without one), its counts, its
    /// `start`, its `trace` (the cost at the start and after every iteration) and its `error`
    /// (`None`), with the `seconds` of the whole fit and every run as `runs`, in the order of
    /// the starts. A run which failed stays at its start, of an infinite objective, the status
    /// `Failed`, an empty trace and its `error`; a fit whose every run failed raises.
    ///
    /// `hierarchical` fits hierarchically: the offsets, scalings and sigmas the problem marks
    /// (the column `parameterType` of its parameter table) are solved in closed form at every
    /// evaluation and the optimizer searches the other estimated parameters; `x` holds every
    /// estimated parameter still, the inner ones at their optimum, whose ids the answer gives
    /// as `inner_parameters` (empty without).
    // the keywords of python, one argument each
    #[allow(clippy::too_many_arguments)]
    #[pyo3(signature = (settings=None, *, starts=None, seed=0, sampling="uniform", threads=None, hierarchical=false))]
    fn fit<'py>(
        &self,
        py: Python<'py>,
        settings: Option<&Bound<'_, PyAny>>,
        starts: Option<&Bound<'_, PyAny>>,
        seed: u64,
        sampling: &str,
        threads: Option<usize>,
        hierarchical: bool,
    ) -> PyResult<Bound<'py, PyDict>> {
        let settings: sbmlsim_fit::Settings = match settings {
            None => sbmlsim_fit::Settings::default(),
            Some(settings) => serde_path_to_error::deserialize(
                &mut pythonize::Depythonizer::from_object(settings),
            )
            .map_err(|error| {
                PyValueError::new_err(format!("settings: {}: {}", error.path(), error.inner()))
            })?,
        };
        let sampling = start_sampling(sampling)?;
        let starts = match starts {
            None => vec![self.plan().nominal()],
            Some(starts) => match starts.extract::<usize>() {
                Ok(count) => self
                    .plan()
                    .fit_starts(count, seed, sampling)
                    .map_err(petab_error)?,
                Err(_) => {
                    let points: Vec<Vec<f64>> = starts.extract().map_err(|_| {
                        PyValueError::new_err("starts is a number of starts or a list of points")
                    })?;
                    if points.is_empty() {
                        return Err(PyValueError::new_err("a fit has at least one start"));
                    }
                    points
                        .into_iter()
                        .map(|point| self.point(Some(point)))
                        .collect::<PyResult<_>>()?
                }
            },
        };
        let threads = threads.unwrap_or_else(default_threads);
        let answer = py
            .detach(|| {
                self.executor
                    .fit_runs(&starts, &settings, threads, hierarchical)
            })
            .map_err(petab_error)?;
        fit_dict(py, &answer)
    }

    /// `count` points drawn with `seed`, the values of the estimated parameters: with
    /// `sampling` `"uniform"` every parameter uniformly in the space of the fit (`log10` of a
    /// parameter of positive bounds), with `"prior"` every parameter with a prior from its
    /// prior truncated at its bounds and every other one uniformly. The same seed gives the
    /// same points to the bit, in python, on the command line and in a page, and the first `k`
    /// of `count` points are the `k` points of the seed. The starts of `fit`, and of the chains
    /// of `sample`: `problem.sample(starts=problem.draw_starts(8, sampling="prior"))`.
    #[pyo3(signature = (count, *, seed=0, sampling="uniform"))]
    fn draw_starts(&self, count: usize, seed: u64, sampling: &str) -> PyResult<Vec<Vec<f64>>> {
        self.plan()
            .draw_starts(count, seed, start_sampling(sampling)?)
            .map_err(petab_error)
    }

    /// The identity of the problem a store of results (`sbmlsim_core.results`) names: the
    /// `digest` of its files (`sha256:` and the hex of their SHA-256, the same for the same
    /// files on disk and in a page), the version of the `engine` and the ids of the estimated
    /// `parameters`.
    #[getter]
    fn identity<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        to_python(py, &sbmlsim_petab::results::Identity::of(self.plan()))
    }

    /// The profile likelihood of estimated parameters around a point (the nominal values
    /// without one, usually the best fit `x` of `fit`): every point fits the other parameters
    /// again, a scan ends at the threshold of the confidence level, at the bound or after
    /// `max_points`. `parameters` are the ids to profile (every estimated parameter without),
    /// `settings` the walk (`alpha`, `degrees_of_freedom`, `initial_step`, `min_step`,
    /// `max_step`, `step_factor`, `max_cost_fraction`, `max_points`, `flatness`,
    /// `reoptimize`) and `optimizer` the settings of the fits of the points, as the ones of
    /// `fit`. Gives a dict of the `threshold`, the `minimum` objective, the `level`, the
    /// `parameters`, the point `x` and the `profiles`, each with its `values`, `objectives`,
    /// `converged`, `paths`, `interval` and `identifiability`, the input of
    /// `fitplots.profiles`.
    #[pyo3(signature = (x=None, *, parameters=None, settings=None, optimizer=None, threads=None))]
    fn profile<'py>(
        &self,
        py: Python<'py>,
        x: Option<Vec<f64>>,
        parameters: Option<Vec<String>>,
        settings: Option<&Bound<'_, PyAny>>,
        optimizer: Option<&Bound<'_, PyAny>>,
        threads: Option<usize>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let x = self.point(x)?;
        let request = sbmlsim_petab::analyses::ProfileRequest {
            parameters: parameters.unwrap_or_default(),
            settings: from_python(settings, "settings")?,
            optimizer: from_python(optimizer, "optimizer")?,
        };
        let threads = threads.unwrap_or_else(default_threads);
        let answer = py
            .detach(|| self.executor.profile_likelihood(&x, &request, threads))
            .map_err(petab_error)?;
        to_python(py, &answer)
    }

    /// The Fisher information at a point (the nominal values without): `J'J` of the residuals
    /// of the data in the space the fit searches the parameters, with the `covariance`, the
    /// `standard_errors`, the `correlation` and the confidence `intervals` of the `level`.
    /// `jacobian` is `"auto"` (the forward sensitivities where every experiment carries them,
    /// else the central differences; with a `step` always the central differences),
    /// `"sensitivities"` or `"central_differences"` of the relative `step` (the cube root of
    /// the relative tolerance without, finite and positive). The dict is the input
    /// of `fitplots.correlation` as it is.
    #[pyo3(signature = (x=None, *, level=0.95, jacobian="auto", step=None, rank_tolerance=None, threads=None))]
    #[allow(clippy::too_many_arguments)]
    fn fisher<'py>(
        &self,
        py: Python<'py>,
        x: Option<Vec<f64>>,
        level: f64,
        jacobian: &str,
        step: Option<f64>,
        rank_tolerance: Option<f64>,
        threads: Option<usize>,
    ) -> PyResult<Bound<'py, PyAny>> {
        use sbmlsim_petab::analyses::{FisherRequest, JacobianOf};
        let x = self.point(x)?;
        let jacobian = match jacobian {
            "auto" => JacobianOf::Auto,
            "sensitivities" => JacobianOf::Sensitivities,
            "central_differences" => JacobianOf::CentralDifferences,
            other => {
                return Err(PyValueError::new_err(format!(
                    "jacobian: {other:?} is none of \"auto\", \"sensitivities\" and \
                     \"central_differences\""
                )));
            }
        };
        let defaults = FisherRequest::default();
        let request = FisherRequest {
            level,
            jacobian,
            step,
            rank_tolerance: rank_tolerance.unwrap_or(defaults.rank_tolerance),
        };
        let threads = threads.unwrap_or_else(default_threads);
        let answer = py
            .detach(|| self.executor.fisher_information(&x, &request, threads))
            .map_err(petab_error)?;
        to_python(py, &answer)
    }

    /// The global sensitivity of the objective and of the simulated values of `observables` at
    /// their measurements over the bounds of the estimated parameters, uniform on the scale
    /// the fit searches them: `method` `"sobol"` (the first order and total indices of the
    /// matrix of Saltelli of `samples` base samples, 512 without, each `d + 2` evaluations) or
    /// `"morris"` (the elementary effects of `samples` trajectories, 64 without, on a grid of
    /// `levels`), the intervals the bootstrap of `resamples` at `conf_level`. Gives a dict of
    /// the `outputs` (the objective and every observable over its measurements, the input of
    /// `fitplots.sensitivity` for Sobol) and the indices of every observable at each of its
    /// measurements (`observables`).
    #[pyo3(signature = (*, method="sobol", samples=None, levels=4, seed=0, objective=true, observables=None, conf_level=0.95, resamples=100))]
    #[allow(clippy::too_many_arguments)]
    fn sensitivity<'py>(
        &self,
        py: Python<'py>,
        method: &str,
        samples: Option<usize>,
        levels: usize,
        seed: u64,
        objective: bool,
        observables: Option<Vec<String>>,
        conf_level: f64,
        resamples: usize,
    ) -> PyResult<Bound<'py, PyAny>> {
        use sbmlsim_petab::analyses::{Method, SensitivityRequest};
        let method = match method {
            "sobol" => Method::Sobol,
            "morris" => Method::Morris,
            other => {
                return Err(PyValueError::new_err(format!(
                    "method: {other:?} is none of \"sobol\" and \"morris\""
                )));
            }
        };
        let request = SensitivityRequest {
            method,
            samples,
            levels,
            seed,
            objective,
            observables: observables.unwrap_or_default(),
            conf_level,
            resamples,
        };
        let answer = py
            .detach(|| self.executor.global_sensitivity(&request))
            .map_err(petab_error)?;
        to_python(py, &answer)
    }

    /// The prediction at a point (the nominal values without): every experiment simulated on
    /// `points` times from its start to its last measured time, the measured times and the times
    /// of its changes among them, and every observable of its measurements read off it. Gives a list of curves, each
    /// with its `observable`, `experiment`, `simulation`, `time` and `values`, the `curves` of
    /// `fitplots.observables`. Curves with one common noise rule also carry
    /// the `distribution` and the noise scale `sigma` at each time.
    #[pyo3(signature = (x=None, *, points=200))]
    fn predict<'py>(
        &self,
        py: Python<'py>,
        x: Option<Vec<f64>>,
        points: usize,
    ) -> PyResult<Bound<'py, PyAny>> {
        let x = self.point(x)?;
        let curves = py
            .detach(|| self.executor.predict(&x, points))
            .map_err(petab_error)?;
        to_python(py, &curves)
    }

    /// Samples the posterior by Markov chain Monte Carlo (`sample/1`): the samplers of
    /// `sbmlsim-mcmc` on the evaluations of the problem, every batch of points one batch of the
    /// engine on all threads, the same chains on any number of them. The chains sample the
    /// space of the fit (`log10` of a parameter of positive bounds) inside the bounds, and the
    /// target is the unnormalized log posterior of PEtab, a prior read at the value of its
    /// parameter as pyPESTO reads it.
    ///
    /// The chains start at `x` (the nominal values without), usually the best fit, or at
    /// `starts`: one chain per start of `"adaptive_metropolis"`, one start per chain of a
    /// parallel tempering, the first walkers of an ensemble; `draw_starts(n, sampling="prior")`
    /// draws them from the priors. `method` is
    /// `"adaptive_metropolis"`, `"parallel_tempering"`, `"adaptive_parallel_tempering"`,
    /// `"ensemble"` or `"nuts"`, `samples` the iterations, `proposal` the adaptive proposal of
    /// the Metropolis chains (`decay_constant`, `threshold_sample`, `reg_factor`, `cov0`,
    /// `target_acceptance_rate`), `tempering` the temperatures (`chains`, `betas`,
    /// `beta_init`, `alpha`, `max_temp`, `exponent`, `eta`, `nu`, `temper_log_posterior`),
    /// `ensemble` the walkers (`walkers`, `stretch`, `ball`) and `nuts` the No-U-Turn sampler
    /// (`chains`, `tune`, `max_depth`, `target_accept`, `mass_matrix` `"dense"` or
    /// `"diagonal"`). A sampling of `max_seconds` stops after the batch which passes them,
    /// with the samples of the iterations it completed.
    ///
    /// The method `"nuts"` reads the gradient of the log posterior out of the forward
    /// sensitivities of the engine: every point of its chains (one start for all or one per
    /// chain) is simulated with them, a point whose simulations or sensitivities fail is a
    /// divergence, and its mass matrix starts at the covariance of the Laplace approximation of
    /// the posterior at the first start where it has one. A problem opened with
    /// `parameter_jacobian=True` integrates the sensitivities with the analytic `df/dp`. Its
    /// `samples` follow the `tune` iterations of its adaptation, which are not kept.
    ///
    /// Gives a dict of the samples as arrays of numpy: `x` (in the space of the sampling) and
    /// `values` (in the units of the model) of the shape `(chains, iterations + 1, parameters)`,
    /// `log_posterior` and `log_prior` of `(chains, iterations + 1)`, the `betas` and the
    /// `acceptance` of every chain and the `swap_rates` of neighbouring temperatures, with the
    /// `diagnostics` of the chains of the posterior (`burn_in`, `burn_ins`, `converged`,
    /// `autocorrelation`, `ess`), the `parameters`, `scales`, `lower` and `upper` bounds of the
    /// space, `iterations`, `evaluations`, `stopped`, the `settings` with the defaults of the
    /// method and the `seconds`; of the method `"nuts"` also `nuts`, what the sampler reports
    /// of every chain: the iterations `tuned`, the `divergences`, the `step_size` at its end
    /// and the `gradients` it evaluated.
    #[pyo3(signature = (x=None, *, starts=None, method="adaptive_metropolis", samples=1000, seed=0, zscore=2.0, max_seconds=None, proposal=None, tempering=None, ensemble=None, nuts=None))]
    #[allow(clippy::too_many_arguments)]
    fn sample<'py>(
        &self,
        py: Python<'py>,
        x: Option<Vec<f64>>,
        starts: Option<Vec<Vec<f64>>>,
        method: &str,
        samples: usize,
        seed: u64,
        zscore: f64,
        max_seconds: Option<f64>,
        proposal: Option<&Bound<'_, PyAny>>,
        tempering: Option<&Bound<'_, PyAny>>,
        ensemble: Option<&Bound<'_, PyAny>>,
        nuts: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Bound<'py, PyDict>> {
        use sbmlsim_petab::sample::{Method, SampleSettings};
        let method = match Method::from_name(method) {
            Some(method) => method,
            None => {
                return Err(PyValueError::new_err(format!(
                    "method: {method:?} is none of {}",
                    Method::NAMES.map(|name| format!("{name:?}")).join(", ")
                )));
            }
        };
        let starts = match (x, starts) {
            (Some(_), Some(_)) => {
                return Err(PyValueError::new_err(
                    "the chains start at x or at starts, not at both",
                ));
            }
            (_, Some(starts)) => starts,
            (x, None) => vec![self.point(x)?],
        };
        let settings = SampleSettings {
            method,
            samples,
            seed,
            max_seconds,
            zscore,
            proposal: optional_python(proposal, "proposal")?,
            tempering: optional_python(tempering, "tempering")?,
            ensemble: optional_python(ensemble, "ensemble")?,
            nuts: optional_python(nuts, "nuts")?,
        };
        let answer = py
            .detach(|| self.executor.sample(&starts, &settings))
            .map_err(petab_error)?;
        sample_dict(py, answer)
    }

    /// The prediction bands of an ensemble: every member (the values of the estimated
    /// parameters in the units of the model, as `predict` takes a point: the `x` of a fit, a
    /// point of a profile, the `values` of a sample, not its `x`) predicted as `predict` does
    /// on `points` times, the members simulated in batches of at most `batch` simulations on
    /// all threads, and summarized per experiment, observable and time: the `median`, the
    /// `mean`, the standard deviation `std` (without a correction of the degrees of freedom),
    /// the central `bands` of the `levels` and the `quantiles`. Without `weights` the
    /// quantiles are numpy's linear ones (`np.quantile`), with them (one per member, not
    /// negative) numpy's weighted `inverted_cdf`, and the mean and the standard deviation are
    /// weighted. With `noise` every curve carries the same summary of the `observation`, the
    /// mixture of the noise models of the members around their values. A member whose
    /// simulations fail is left out and reported in `failures`.
    ///
    /// Gives a dict of the `parameters`, the number of the `members`, the `failures` (the index
    /// of every failed member and its message), `weighted`, the `levels` and `quantiles`, and the
    /// `curves`, each with its `observable`, `experiment`, `simulation`, `distribution` and
    /// `time`, and the `prediction` (and `observation`, `None` without `noise`), each a dict of
    /// the arrays `median`, `mean` and `std` of the shape `(times,)`, the `bands` (a dict per
    /// level of its `level` and its `lower` and `upper` arrays) and `quantiles` of the shape
    /// `(quantiles, times)`, the input of `fitplots.prediction_bands`.
    #[pyo3(signature = (members, *, levels=vec![0.68, 0.95], quantiles=vec![], weights=None, noise=false, points=200, batch=1024))]
    #[allow(clippy::too_many_arguments)]
    fn predict_ensemble<'py>(
        &self,
        py: Python<'py>,
        members: Vec<Vec<f64>>,
        levels: Vec<f64>,
        quantiles: Vec<f64>,
        weights: Option<Vec<f64>>,
        noise: bool,
        points: usize,
        batch: usize,
    ) -> PyResult<Bound<'py, PyDict>> {
        let settings = sbmlsim_petab::ensemble::BandSettings {
            points,
            levels,
            quantiles,
            weights,
            noise,
            batch,
        };
        let answer = py
            .detach(|| self.executor.predict_ensemble(&members, &settings))
            .map_err(petab_error)?;
        ensemble_dict(py, answer)
    }

    /// Selects a model among candidates which estimate different parameters (`select/1`), as
    /// petab-select does: every candidate is the problem with the parameters of the `space`
    /// estimated or fixed at a value, fitted from `starts` starts (its nominal values and
    /// points drawn with `seed`, by `sampling` uniformly in the space of the fit or from the
    /// priors, as the starts of `fit`) with the optimizer of `optimizer` (the settings of
    /// `fit`), hierarchically with `hierarchical` (the offsets, scalings and sigmas the problem
    /// marks solved in closed form, as `fit_hierarchical`), and compared by the information
    /// `criterion` (`"AIC"`, `"AICc"` or `"BIC"`) of its best fit.
    ///
    /// `space` is the path of a table `model_space.tsv` of petab-select (a `str` or an
    /// `os.PathLike`), its text (a `str` with a line break or a tab), or a list of subspaces
    /// `{"id": "M1", "parameters": {"k1": [0, "estimate"], ...}}`. A subspace whose problem
    /// (`model_subspace_petab_yaml`, `"petab_yaml"`) is a key of `problems`, a dict of
    /// `Problem`s by those names, selects in that problem, every other one in this problem.
    /// `method` is `"forward"`, `"backward"`, `"lateral"`, `"brute_force"` or `"famos"`; a
    /// stepwise search starts at `start`, the id of a model of the space (`"M1-000"`), a model
    /// of petab-select (a dict, or the path of its YAML file as an `os.PathLike`), or at the
    /// models of the fewest (forward, FAMoS) or most (backward) estimated parameters, takes a
    /// step while it lowers the criterion by more than `threshold` and at most `max_steps`
    /// steps. `famos` are the settings of FAMoS (`critical_parameter_sets`,
    /// `swap_parameter_sets`, `method_scheme`, `n_reattempts`, `consecutive_laterals`). A
    /// step of more than `max_models` models (1024 by default) ends a stepwise search and is
    /// refused of a brute force search. The candidates of a step are fitted side by side on
    /// `threads` threads, and the answer is the same on any number of them.
    ///
    /// Gives the answer of `select/1` as a dict: every candidate fitted (`id`, `problem`,
    /// `parameters`, `estimated`, `inner_parameters`, `x`, `objective`, `n_estimated`,
    /// `n_measurements`, `n_priors`, `criteria`, `runs`, `error`), the `steps` of the search
    /// with their `method`, the `ranking` of the candidates by the criterion with their Akaike
    /// weights, the id of the model `selected`, why the search `stop`ped, the settings of the
    /// `fit` and the `seconds`.
    #[pyo3(signature = (space, *, method="forward", criterion="AIC", start=None, threshold=0.0, starts=5, seed=0, sampling="uniform", optimizer=None, max_models=None, max_steps=None, famos=None, hierarchical=false, problems=None, threads=None))]
    #[allow(clippy::too_many_arguments)]
    fn select<'py>(
        &self,
        py: Python<'py>,
        space: &Bound<'_, PyAny>,
        method: &str,
        criterion: &str,
        start: Option<&Bound<'_, PyAny>>,
        threshold: f64,
        starts: usize,
        seed: u64,
        sampling: &str,
        optimizer: Option<&Bound<'_, PyAny>>,
        max_models: Option<usize>,
        max_steps: Option<usize>,
        famos: Option<&Bound<'_, PyAny>>,
        hierarchical: bool,
        problems: Option<HashMap<String, Py<PetabProblemPy>>>,
        threads: Option<usize>,
    ) -> PyResult<Bound<'py, PyAny>> {
        use sbmlsim_petab::select::{ModelSpace, SelectFit, SelectRequest, Start, StartModel};
        // a str of a line break or a tab is the text of a table, any other str or a path-like
        // the path of its file
        let text = space
            .cast::<pyo3::types::PyString>()
            .ok()
            .map(|text| text.to_cow().map(|text| text.into_owned()))
            .transpose()?;
        let space = match text {
            Some(text) if text.contains(['\n', '\t']) => {
                ModelSpace::from_tsv(&text).map_err(petab_error)?
            }
            Some(_) => model_space_file(space)?,
            None if space.hasattr("__fspath__")? => model_space_file(space)?,
            None => from_python(Some(space), "space")?,
        };
        // a str is the id of a model of the space, a path-like the YAML file of a model of
        // petab-select, a dict that model
        let start = match start {
            None => None,
            Some(value) if value.is_instance_of::<pyo3::types::PyString>() => {
                Some(Start::Id(value.extract()?))
            }
            Some(value) if value.hasattr("__fspath__")? => {
                let path: std::path::PathBuf = value.extract()?;
                let text = std::fs::read_to_string(&path).map_err(|error| {
                    pyo3::exceptions::PyOSError::new_err(format!(
                        "cannot read {}: {error}",
                        path.display()
                    ))
                })?;
                Some(Start::Model(
                    StartModel::from_yaml(&text).map_err(petab_error)?,
                ))
            }
            Some(value) => Some(Start::Model(
                from_python::<Option<StartModel>>(Some(value), "start")?
                    .ok_or_else(|| PyValueError::new_err("start: a model of petab-select"))?,
            )),
        };
        fn named<T: serde::de::DeserializeOwned>(name: &str, value: &str) -> PyResult<T> {
            serde_json::from_value(serde_json::Value::String(value.to_string())).map_err(|_| {
                PyValueError::new_err(format!("{name}: {value:?} is no {name} of select/1"))
            })
        }
        let request = SelectRequest {
            contract: None,
            space,
            method: named("method", method)?,
            criterion: named("criterion", criterion)?,
            start,
            threshold,
            max_models,
            max_steps,
            famos: famos
                .map(|famos| from_python(Some(famos), "famos"))
                .transpose()?,
            hierarchical,
            fit: SelectFit {
                starts,
                seed,
                sampling: start_sampling(sampling)?,
                optimizer: from_python(optimizer, "optimizer")?,
            },
        };
        let threads = threads.unwrap_or_else(default_threads);
        let mut others: Vec<(String, &Executor)> = problems
            .iter()
            .flatten()
            .map(|(name, problem)| (name.clone(), &problem.get().executor))
            .collect();
        others.sort_by(|a, b| a.0.cmp(&b.0));
        let answer = py
            .detach(|| self.executor.select_with(&request, &others, threads))
            .map_err(petab_error)?;
        to_python(py, &answer)
    }

    fn __repr__(&self) -> String {
        format!(
            "Problem(parameters={}, measurements={}, simulations={}, models={})",
            self.plan().estimated().len(),
            self.plan().measurements.len(),
            self.plan().simulations.len(),
            self.plan().models.len()
        )
    }
}

/// The sampling of the starts of a name.
fn start_sampling(name: &str) -> PyResult<sbmlsim_petab::starts::StartSampling> {
    use sbmlsim_petab::starts::StartSampling;
    StartSampling::from_name(name).ok_or_else(|| {
        PyValueError::new_err(format!(
            "sampling: {name:?} is none of {}",
            StartSampling::NAMES
                .map(|name| format!("{name:?}"))
                .join(", ")
        ))
    })
}

/// A run of a fit as a dict, see `PetabProblem.fit`.
fn run_dict<'py>(
    py: Python<'py>,
    run: &sbmlsim_petab::starts::FitRun,
) -> PyResult<Bound<'py, PyDict>> {
    let out = PyDict::new(py);
    out.set_item("x", &run.x)?;
    out.set_item("objective", run.objective)?;
    out.set_item("cost", run.cost)?;
    out.set_item("status", &run.status)?;
    out.set_item("polish_status", &run.polish_status)?;
    out.set_item("iterations", run.iterations)?;
    out.set_item("evaluations", run.evaluations)?;
    out.set_item("jacobians", run.jacobians)?;
    out.set_item("seconds", run.seconds)?;
    out.set_item("start", &run.start)?;
    out.set_item("trace", &run.trace)?;
    out.set_item("error", &run.error)?;
    Ok(out)
}

/// A fit of several starts as a dict: the best run, the `seconds` of the fit and its `runs`.
fn fit_dict<'py>(
    py: Python<'py>,
    answer: &sbmlsim_petab::starts::FitRuns,
) -> PyResult<Bound<'py, PyDict>> {
    let best = answer
        .best()
        .ok_or_else(|| PyValueError::new_err("a fit has at least one start"))?;
    let out = run_dict(py, best)?;
    out.set_item("inner_parameters", &answer.inner_parameters)?;
    out.set_item("seconds", answer.seconds)?;
    let runs = answer
        .runs
        .iter()
        .map(|run| run_dict(py, run))
        .collect::<PyResult<Vec<_>>>()?;
    out.set_item("runs", runs)?;
    Ok(out)
}

/// A value of a request read from python, its default without one.
fn from_python<T: serde::de::DeserializeOwned + Default>(
    value: Option<&Bound<'_, PyAny>>,
    name: &str,
) -> PyResult<T> {
    match value {
        None => Ok(T::default()),
        Some(value) => {
            serde_path_to_error::deserialize(&mut pythonize::Depythonizer::from_object(value))
                .map_err(|error| {
                    PyValueError::new_err(format!("{name}: {}: {}", error.path(), error.inner()))
                })
        }
    }
}

/// A block of the settings of a request read from python, `None` without one.
fn optional_python<T: serde::de::DeserializeOwned + Default>(
    value: Option<&Bound<'_, PyAny>>,
    name: &str,
) -> PyResult<Option<T>> {
    value
        .map(|value| from_python(Some(value), name))
        .transpose()
}

/// The answer of a sampling as a dict of arrays of numpy, see `PetabProblem.sample`.
fn sample_dict(
    py: Python<'_>,
    answer: sbmlsim_petab::sample::SampleAnswer,
) -> PyResult<Bound<'_, PyDict>> {
    use crate::sampling::shaped;
    let chains = &answer.chains;
    let c = chains.chains.len();
    let n = chains.iterations + 1;
    let d = answer.parameters.len();
    let flat = |rows: &mut dyn Iterator<Item = &Vec<f64>>| -> Vec<f64> {
        rows.flat_map(|row| row.iter().copied()).collect()
    };
    let x = flat(&mut chains.chains.iter().flat_map(|chain| chain.x.iter()));
    let values = flat(&mut answer.values.iter().flatten());
    let column = |of: fn(&sbmlsim_petab::sample::Chain) -> &Vec<f64>| -> Vec<f64> {
        chains
            .chains
            .iter()
            .flat_map(|chain| of(chain).iter().copied())
            .collect()
    };
    let out = PyDict::new(py);
    out.set_item("contract", &answer.contract)?;
    out.set_item("method", chains.method.name())?;
    out.set_item("parameters", &answer.parameters)?;
    out.set_item("scales", &answer.scales)?;
    out.set_item("lower", PyArray1::from_vec(py, answer.lower.clone()))?;
    out.set_item("upper", PyArray1::from_vec(py, answer.upper.clone()))?;
    out.set_item("x", shaped(py, x, &[c, n, d])?)?;
    out.set_item("values", shaped(py, values, &[c, n, d])?)?;
    out.set_item(
        "log_posterior",
        shaped(py, column(|chain| &chain.log_posterior), &[c, n])?,
    )?;
    out.set_item(
        "log_prior",
        shaped(py, column(|chain| &chain.log_prior), &[c, n])?,
    )?;
    out.set_item(
        "betas",
        PyArray1::from_vec(py, chains.chains.iter().map(|chain| chain.beta).collect()),
    )?;
    out.set_item(
        "acceptance",
        PyArray1::from_vec(
            py,
            chains.chains.iter().map(|chain| chain.acceptance).collect(),
        ),
    )?;
    out.set_item(
        "swap_rates",
        PyArray1::from_vec(py, chains.swap_rates.clone()),
    )?;
    out.set_item("iterations", chains.iterations)?;
    out.set_item("evaluations", chains.evaluations)?;
    out.set_item("stopped", chains.stopped)?;
    let diagnostics = PyDict::new(py);
    let found = &chains.diagnostics;
    diagnostics.set_item("burn_in", found.burn_in)?;
    diagnostics.set_item("burn_ins", &found.burn_ins)?;
    diagnostics.set_item("converged", found.converged)?;
    diagnostics.set_item(
        "autocorrelation",
        PyArray1::from_vec(py, found.autocorrelation.clone()),
    )?;
    diagnostics.set_item("ess", PyArray1::from_vec(py, found.ess.clone()))?;
    diagnostics.set_item("rhat", PyArray1::from_vec(py, found.rhat.clone()))?;
    out.set_item("diagnostics", diagnostics)?;
    if let Some(nuts) = &chains.nuts {
        let reported = PyDict::new(py);
        reported.set_item("tuned", nuts.tuned)?;
        reported.set_item("divergences", &nuts.divergences)?;
        reported.set_item("step_size", PyArray1::from_vec(py, nuts.step_size.clone()))?;
        reported.set_item("gradients", &nuts.gradients)?;
        out.set_item("nuts", reported)?;
    }
    out.set_item("settings", to_python(py, &answer.settings)?)?;
    out.set_item("seconds", answer.seconds)?;
    Ok(out)
}

/// A summary of an ensemble as a dict of arrays of numpy, see `PetabProblem.predict_ensemble`.
fn summary_dict(
    py: Python<'_>,
    summary: sbmlsim_petab::ensemble::Summary,
) -> PyResult<Bound<'_, PyDict>> {
    let times = summary.median.len();
    let out = PyDict::new(py);
    out.set_item("median", PyArray1::from_vec(py, summary.median))?;
    out.set_item("mean", PyArray1::from_vec(py, summary.mean))?;
    out.set_item("std", PyArray1::from_vec(py, summary.std))?;
    let bands = summary
        .bands
        .into_iter()
        .map(|band| {
            let entry = PyDict::new(py);
            entry.set_item("level", band.level)?;
            entry.set_item("lower", PyArray1::from_vec(py, band.lower))?;
            entry.set_item("upper", PyArray1::from_vec(py, band.upper))?;
            Ok(entry)
        })
        .collect::<PyResult<Vec<_>>>()?;
    out.set_item("bands", bands)?;
    let rows = summary.quantiles.len();
    let flat: Vec<f64> = summary.quantiles.into_iter().flatten().collect();
    out.set_item(
        "quantiles",
        crate::sampling::shaped(py, flat, &[rows, times])?,
    )?;
    Ok(out)
}

/// The bands of an ensemble as a dict of arrays of numpy, see `PetabProblem.predict_ensemble`.
fn ensemble_dict(
    py: Python<'_>,
    answer: sbmlsim_petab::ensemble::EnsemblePrediction,
) -> PyResult<Bound<'_, PyDict>> {
    let out = PyDict::new(py);
    out.set_item("parameters", answer.parameters)?;
    out.set_item("members", answer.members)?;
    out.set_item("failures", answer.failures)?;
    out.set_item("weighted", answer.weighted)?;
    out.set_item("levels", PyArray1::from_vec(py, answer.levels))?;
    out.set_item("quantiles", PyArray1::from_vec(py, answer.quantiles))?;
    let curves = answer
        .curves
        .into_iter()
        .map(|curve| {
            let entry = PyDict::new(py);
            entry.set_item("observable", curve.observable)?;
            entry.set_item("experiment", curve.experiment)?;
            entry.set_item("simulation", curve.simulation)?;
            entry.set_item("distribution", curve.distribution)?;
            entry.set_item("time", PyArray1::from_vec(py, curve.time))?;
            entry.set_item("prediction", summary_dict(py, curve.prediction)?)?;
            match curve.observation {
                Some(observation) => {
                    entry.set_item("observation", summary_dict(py, observation)?)?;
                }
                None => entry.set_item("observation", py.None())?,
            }
            Ok(entry)
        })
        .collect::<PyResult<Vec<_>>>()?;
    out.set_item("curves", curves)?;
    Ok(out)
}

/// An answer as the dicts, lists and floats of python.
fn to_python<'py, T: serde::Serialize>(py: Python<'py>, value: &T) -> PyResult<Bound<'py, PyAny>> {
    pythonize::pythonize(py, value).map_err(|error| PyValueError::new_err(error.to_string()))
}

fn default_threads() -> usize {
    std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get)
}

/// The model space of the table `model_space.tsv` of petab-select at a path.
fn model_space_file(path: &Bound<'_, PyAny>) -> PyResult<sbmlsim_petab::select::ModelSpace> {
    let path: std::path::PathBuf = path.extract()?;
    let text = std::fs::read_to_string(&path).map_err(|error| {
        pyo3::exceptions::PyOSError::new_err(format!("cannot read {}: {error}", path.display()))
    })?;
    sbmlsim_petab::select::ModelSpace::from_tsv(&text).map_err(petab_error)
}

/// Parse a PEtab TSV file into named rows without compiling a simulation.
#[pyfunction]
pub(crate) fn petab_rows(
    file: &str,
    text: &str,
) -> PyResult<Vec<std::collections::BTreeMap<String, String>>> {
    sbmlsim_petab::exchange::rows(file, text).map_err(PyValueError::new_err)
}

/// Generate PEtab v2 YAML and TSV texts, preserving extension metadata.
#[pyfunction]
pub(crate) fn petab_render(
    config: &Bound<'_, PyAny>,
    tables: &Bound<'_, PyAny>,
) -> PyResult<(String, std::collections::BTreeMap<String, String>)> {
    let config = from_python(Some(config), "PEtab configuration")?;
    let tables = from_python(Some(tables), "PEtab tables")?;
    sbmlsim_petab::exchange::render(&config, tables).map_err(PyValueError::new_err)
}

/// Convert PEtab math to Content MathML using the compiler's parser.
#[pyfunction]
pub(crate) fn petab_formula_mathml(formula: &str) -> PyResult<String> {
    sbmlsim_petab::exchange::formula_mathml(formula).map_err(PyValueError::new_err)
}

/// Read PEtab YAML, retaining extension settings and model locations.
#[pyfunction]
pub(crate) fn petab_manifest<'py>(py: Python<'py>, text: &str) -> PyResult<Bound<'py, PyAny>> {
    let value = sbmlsim_petab::exchange::manifest(text).map_err(PyValueError::new_err)?;
    to_python(py, &value)
}
