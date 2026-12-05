//! The runtime which loads models, and the loaded model which makes instances.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyDict;
use sbmlsim_abi::{HostObservables, HostObserved, ModelDescription};

use crate::compile::CompiledModel;
use crate::errors::{CompileError, InternalError, LoadError, UnsupportedError, fit_error};
use crate::simulate::{BatchExecutor, Instance, PreparedSimulation, batch, request_of};

pub(crate) enum ModelSource<'a> {
    Sbml(&'a str),
    Document(&'a sbmlsim_sbml::Document),
}

/// Loads models and their math library for the native engine.
#[pyclass(frozen, module = "sbmlsim_core")]
pub(crate) struct Runtime {
    runtime: BackendRuntime,
}

pub(crate) enum BackendRuntime {
    Wasmtime(sbmlsim_host::Runtime),
    NativeC(sbmlsim_host::NativeCRuntime),
}

impl Runtime {
    /// The runtime of the host this runtime of python wraps.
    pub(crate) fn host(&self) -> &BackendRuntime {
        &self.runtime
    }
}

#[pymethods]
impl Runtime {
    /// The runtime of the embedded engine. `max_memory_bytes` bounds the memory an instance
    /// grows to (the default of the host without it); a result which does not fit is a
    /// `RequestError`. `timeout_ms` bounds each host execution (30 seconds by default);
    /// zero disables the deadline. `cache` enables persistent Wasmtime compilation caching;
    /// `cache_dir` selects a directory instead of the platform default. Cache failures fall
    /// back to compilation. The constructor releases the GIL.
    #[new]
    #[pyo3(signature = (max_memory_bytes=None, *, timeout_ms=None, cache=true, cache_dir=None, backend="wasmtime-jit"))]
    fn new(
        py: Python<'_>,
        max_memory_bytes: Option<usize>,
        timeout_ms: Option<u64>,
        cache: bool,
        cache_dir: Option<PathBuf>,
        backend: &str,
    ) -> PyResult<Runtime> {
        if !cache && cache_dir.is_some() {
            return Err(PyValueError::new_err("cache_dir requires cache=True"));
        }
        let cache = if !cache {
            sbmlsim_host::ModuleCache::Disabled
        } else if let Some(path) = cache_dir {
            sbmlsim_host::ModuleCache::Directory(path)
        } else {
            sbmlsim_host::ModuleCache::Default
        };
        let runtime = match backend {
            "wasmtime-jit" => {
                let mut runtime = py
                    .detach(|| sbmlsim_host::Runtime::embedded_with_cache(cache))
                    .map_err(|error| LoadError::new_err(format!("{error:#}")))?;
                if let Some(bytes) = max_memory_bytes {
                    runtime = runtime.with_max_memory(bytes);
                }
                let timeout = timeout_ms.unwrap_or(30_000);
                BackendRuntime::Wasmtime(runtime.with_execution_timeout(
                    (timeout != 0).then(|| std::time::Duration::from_millis(timeout)),
                ))
            }
            "native-c" => {
                if timeout_ms.is_some_and(|ms| ms > 0) {
                    return Err(PyValueError::new_err(
                        "native-c does not support a positive timeout_ms",
                    ));
                }
                BackendRuntime::NativeC(
                    py.detach(|| sbmlsim_host::NativeCRuntime::new(max_memory_bytes, cache))
                        .map_err(|error| LoadError::new_err(format!("{error:#}")))?,
                )
            }
            _ => {
                return Err(PyValueError::new_err(
                    "backend must be 'native-c' or 'wasmtime-jit'",
                ));
            }
        };
        Ok(Runtime { runtime })
    }

    /// The active cache directory as a pathlib.Path, or None if disabled or unavailable.
    #[getter]
    fn cache_dir(&self) -> Option<PathBuf> {
        match &self.runtime {
            BackendRuntime::Wasmtime(runtime) => runtime.cache_directory(),
            BackendRuntime::NativeC(runtime) => runtime.cache_directory(),
        }
        .map(PathBuf::from)
    }

    /// The backend selected when this runtime was created.
    #[getter]
    fn backend(&self) -> &'static str {
        match self.runtime {
            BackendRuntime::Wasmtime(_) => "wasmtime-jit",
            BackendRuntime::NativeC(_) => "native-c",
        }
    }

    /// Compile SBML with the selected backend and load its model.
    #[pyo3(signature=(sbml, *, driven=Vec::new(), parameter_jacobian=false))]
    fn load_sbml(
        &self,
        py: Python<'_>,
        sbml: &str,
        driven: Vec<String>,
        parameter_jacobian: bool,
    ) -> PyResult<LoadedModel> {
        self.load_source(py, ModelSource::Sbml(sbml), driven, parameter_jacobian)
    }

    /// Loads `model.wasm` with its description (`model/2`), as `CompiledModel.wasm` and
    /// `CompiledModel.description` give them. Raises `ValueError` for a description which is
    /// none and `LoadError` for a model which does not match it.
    fn load(
        &self,
        py: Python<'_>,
        wasm: &[u8],
        description: &Bound<'_, PyAny>,
    ) -> PyResult<LoadedModel> {
        let description: ModelDescription = pythonize::depythonize(description)
            .map_err(|error| PyValueError::new_err(format!("description: {error}")))?;
        self.load_parts(py, wasm, &description)
    }

    /// Loads the compiler output directly, using the same validation as `load`.
    fn load_compiled(&self, py: Python<'_>, compiled: &CompiledModel) -> PyResult<LoadedModel> {
        self.load_parts(py, &compiled.compiled.wasm, &compiled.compiled.description)
    }
}

impl Runtime {
    pub(crate) fn load_source(
        &self,
        py: Python<'_>,
        source: ModelSource<'_>,
        driven: Vec<String>,
        parameter_jacobian: bool,
    ) -> PyResult<LoadedModel> {
        let model = py.detach(|| match &self.runtime {
            BackendRuntime::Wasmtime(runtime) => {
                let options = sbmlsim_compiler::CompileOptions {
                    driven,
                    parameter_jacobian,
                    ..Default::default()
                };
                let compiled = match source {
                    ModelSource::Sbml(sbml) => sbmlsim_compiler::compile(sbml, &options),
                    ModelSource::Document(doc) => sbmlsim_compiler::compile_document(doc, &options),
                }
                .map_err(|e| CompileError::new_err(e.to_string()))?;
                runtime
                    .load(&compiled.wasm, &compiled.description)
                    .map_err(|e| LoadError::new_err(format!("{e:#}")))
            }
            BackendRuntime::NativeC(runtime) => match source {
                ModelSource::Document(doc) => {
                    runtime.load_document_with_parameter_jacobian(doc, &driven, parameter_jacobian)
                }
                ModelSource::Sbml(sbml) => {
                    runtime.load_sbml_with_parameter_jacobian(sbml, &driven, parameter_jacobian)
                }
            }
            .map_err(|e| match e.downcast_ref::<sbmlsim_host::NativeCError>() {
                Some(sbmlsim_host::NativeCError::Unsupported { .. }) => {
                    UnsupportedError::new_err(format!("{e:#}"))
                }
                Some(sbmlsim_host::NativeCError::Model(_)) => {
                    CompileError::new_err(format!("{e:#}"))
                }
                _ => LoadError::new_err(format!("{e:#}")),
            }),
        })?;
        Ok(LoadedModel {
            model: Arc::new(model),
        })
    }
    fn load_parts(
        &self,
        py: Python<'_>,
        wasm: &[u8],
        description: &ModelDescription,
    ) -> PyResult<LoadedModel> {
        let BackendRuntime::Wasmtime(runtime) = &self.runtime else {
            return Err(LoadError::new_err(
                "native-c requires SBML source; use Runtime.load_sbml",
            ));
        };
        let model = py
            .detach(|| runtime.load(wasm, description))
            .map_err(|error| LoadError::new_err(format!("{error:#}")))?;
        Ok(LoadedModel {
            model: Arc::new(model),
        })
    }
}

/// A model compiled for an engine, which makes the instances that simulate it.
#[pyclass(frozen, module = "sbmlsim_core")]
pub(crate) struct LoadedModel {
    pub(crate) model: Arc<sbmlsim_host::LoadedModel>,
}

#[pymethods]
impl LoadedModel {
    /// The execution backend of the compiled model.
    #[getter]
    fn backend(&self) -> &'static str {
        self.model.backend()
    }

    /// The actual native compiler, flags and artifact identities, or None for Wasmtime.
    #[getter]
    fn native_c_provenance<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        self.model
            .native_c_provenance()
            .map(|p| pythonize::pythonize(py, p))
            .transpose()
            .map_err(Into::into)
    }

    /// The description of the model, `model/2`, as a dict, built anew by every access (up to
    /// the size of the description, 704 kB of JSON for a large model), so read it once.
    #[getter]
    fn description<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        pythonize::pythonize(py, self.model.description()).map_err(Into::into)
    }

    /// The values of the selections of the model as loaded, by the id of the selection,
    /// evaluated anew by every call (the model is linked in a store of its own and the
    /// initial values are read from it), so call it once and keep the dict.
    fn initial_values(&self, py: Python<'_>) -> PyResult<HashMap<String, f64>> {
        let values = py
            .detach(|| self.model.initial_selections())
            .map_err(|error| LoadError::new_err(format!("{error:#}")))?;
        Ok(self
            .model
            .description()
            .selections
            .iter()
            .zip(values)
            .map(|(selection, value)| (selection.id.clone(), value))
            .collect())
    }

    /// A new instance of the model, with a store of its own, which simulates one request after
    /// the other. The result of a simulation does not depend on the ones before it.
    fn instance(&self, py: Python<'_>) -> PyResult<Instance> {
        let instance = py
            .detach(|| self.model.instantiate_native())
            .map_err(|error| LoadError::new_err(format!("{error:#}")))?;
        Ok(Instance::new(instance))
    }

    /// A stepper of the model: an instance of its own, initialized as a simulation initializes
    /// the model, which is advanced from a given state one interval at a time
    /// (`Stepper.advance`) and read between two advances (`Stepper.values`), see `Stepper`.
    ///
    /// `settings` are the settings of the integrator of `simulation/1` (a dict, every field left
    /// out at its default, the defaults without it), `changes` the pre-initialization values of
    /// a request (a dict or pairs of id and value, in their order: `S` the amount of a species,
    /// `[S]` its concentration, any other id the value of its entity). Raises `ValueError` for
    /// settings or changes which are none and `RequestError` for an id which is no entity of the
    /// model and for settings the engine refuses. A model with delays is refused.
    #[pyo3(signature = (settings=None, changes=None))]
    fn stepper(
        &self,
        py: Python<'_>,
        settings: Option<Bound<'_, PyAny>>,
        changes: Option<Bound<'_, PyAny>>,
    ) -> PyResult<crate::stepper::Stepper> {
        crate::stepper::Stepper::create(py, &self.model, settings.as_ref(), changes.as_ref())
    }

    /// Validates a reusable request and ordered numeric input IDs.
    #[pyo3(signature = (request, *, varying=None))]
    fn prepare(
        &self,
        py: Python<'_>,
        request: &Bound<'_, PyAny>,
        varying: Option<Vec<String>>,
    ) -> PyResult<PreparedSimulation> {
        let request = request_of(request, "request")?;
        let varying = varying.unwrap_or_default();
        let prepared = py
            .detach(|| self.model.prepare(&request, &varying))
            .map_err(|error| PyValueError::new_err(format!("{error:#}")))?;
        Ok(PreparedSimulation {
            prepared,
            model: self.model.clone(),
        })
    }

    /// Fits the parameters of the model to data and gives what the fit found.
    ///
    /// `request` is a fit of the contract `fit/1` (a dict): its parameters with their bounds
    /// and their scale, a request of `simulation/1` per condition, the data of every curve,
    /// the optimizer to run and the points to start from. The answer is a dict of the same
    /// contract: the parameters of the optimum, its cost, its residuals, the counters of the
    /// optimizer and every run of the fit.
    ///
    /// The fit runs on a thread of its own without the GIL, and every evaluation of its
    /// objective is one batch of the engine on `threads` threads (the ones of the request,
    /// else every CPU of the process): the residuals of a point are computed on the thread of
    /// the point, so nothing of python is built per simulation. Ctrl-C stops the optimizer at
    /// its next iteration and raises `KeyboardInterrupt`.
    ///
    /// `on_run` is called with the index of a run of the fit and the run itself (a dict of
    /// the answer's `runs`) as soon as that run finished, which is what a caller of a long
    /// fit reports its progress by, stores its runs by and keeps the runs of an interrupted
    /// fit by: the runs of a fit which is stopped are reported before `KeyboardInterrupt` is
    /// raised, and the runs of one which finished are all reported before it answers. It is
    /// called on this thread and not on the ones of the fit, so it holds the GIL and the fit
    /// runs on while it does; an error it raises stops the fit and reaches the caller.
    ///
    /// Raises `ValueError` for a request which is none of the contract and for a fit which
    /// cannot run (a curve of a condition the fit has not, a parameter the model has not, a
    /// start outside the bounds), and the errors of a simulation for a failure of the engine;
    /// a failed integration is no error, it is a point the optimizer may not take.
    ///
    /// `observe(question)` answers the observables of the host of a request whose curves read
    /// them (the reduction `host`, sbmlsim's `Custom`), see `fit_problem_of_models`; such a
    /// request without it raises `ValueError` before the fit runs. `derive(question)` derives
    /// the targets of the host of the conditions of a request (`derive` of a condition of
    /// `fit/1`, since 0.48.0), see `fit_problem_of_models`.
    #[pyo3(signature = (request, *, threads=None, on_run=None, observe=None, derive=None))]
    fn fit<'py>(
        &self,
        py: Python<'py>,
        request: &Bound<'_, PyAny>,
        threads: Option<usize>,
        on_run: Option<Bound<'py, PyAny>>,
        observe: Option<Bound<'py, PyAny>>,
        derive: Option<Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyAny>> {
        run_fit(
            py,
            vec![(sbmlsim_fit::DEFAULT_MODEL.to_string(), self.model.clone())],
            request,
            threads,
            on_run,
            Hosts { observe, derive },
        )
    }

    /// The problem of a fit of the contract `fit/1`, for an optimizer which stays in python.
    ///
    /// The conditions of the request are prepared once and the column and the row of every
    /// measurement are resolved once, so a call of the problem transfers the values of the
    /// parameters and nothing else. `FitProblem.residuals` and `FitProblem.jacobian` are one
    /// batch of the engine each, on `threads` threads (the ones of the request, else every
    /// CPU of the process), and hold no GIL; `LoadedModel.fit` runs the whole fit instead.
    ///
    /// `observe(question)` answers the observables of the host of a request whose curves read
    /// them (the reduction `host`, sbmlsim's `Custom`), and `derive(question)` derives the
    /// targets of the host of its conditions, see `fit_problem_of_models`.
    ///
    /// Raises the errors of `LoadedModel.fit`: the starts of the request are not read here.
    #[pyo3(signature = (request, *, threads=None, observe=None, derive=None))]
    fn fit_problem(
        &self,
        py: Python<'_>,
        request: &Bound<'_, PyAny>,
        threads: Option<usize>,
        observe: Option<Bound<'_, PyAny>>,
        derive: Option<Bound<'_, PyAny>>,
    ) -> PyResult<crate::fit::FitProblem> {
        let request: sbmlsim_fit::FitRequest =
            serde_path_to_error::deserialize(&mut pythonize::Depythonizer::from_object(request))
                .map_err(|error| {
                    PyValueError::new_err(format!("request: {}: {}", error.path(), error.inner()))
                })?;
        let model = self.model.clone();
        let observe = observe.map(host_of);
        let derive = derive.map(derive_of);
        let models = vec![(sbmlsim_fit::DEFAULT_MODEL.to_string(), model)];
        let problem = py
            .detach(|| {
                sbmlsim_fit::problem_of_models_hosted(&request, models, threads, observe, derive)
            })
            .map_err(fit_error)?;
        Ok(crate::fit::FitProblem::new(problem))
    }

    /// A persistent batch executor, with at most eight workers by default.
    #[pyo3(signature = (*, threads=None))]
    fn batch_executor(&self, threads: Option<i64>) -> PyResult<BatchExecutor> {
        BatchExecutor::new(self.model.clone(), threads)
    }

    /// Simulates every request of `simulation/1` (dicts) on `threads` threads and gives one
    /// result per request, in the order of the requests: a `SimulationOutput` for a point
    /// which ran and a `PointError` for one which failed, so that a point which fails leaves
    /// the points around it their results.
    ///
    /// Every thread simulates on an instance of its own, so the results are those of a serial
    /// run bitwise, whatever `threads` is. The parallelism of a batch is
    /// `min(threads, len(requests))`, and its pool and its instances live only for the
    /// duration of the call (an instance is made per thread at its first point, which costs
    /// 0.3 s for a model of 700 kB of description), so give a batch as many points as you can
    /// rather than many small batches. `threads` is every CPU of the process when it is
    /// none; raises `ValueError` for fewer than 1 and for more than 1024 threads and for a
    /// request which is none (an unknown field, a wrong type), and `KeyboardInterrupt` for a
    /// batch which is interrupted. The batch reads its requests while its pool simulates the
    /// ones it read before, so a request which is none and an interrupt stop it where it is
    /// and drop the results of the points which ran.
    #[pyo3(signature = (requests, *, threads=None))]
    fn simulate_many(
        &self,
        py: Python<'_>,
        requests: &Bound<'_, PyAny>,
        threads: Option<i64>,
    ) -> PyResult<Vec<Py<PyAny>>> {
        batch(py, &self.model, requests, threads)
    }
}

/// Reports the runs of a fit which finished since the last report to `on_run`.
///
/// Called on the thread of the caller of `LoadedModel.fit` with the GIL, see there. Nothing
/// is reported for a fit which was not asked to report, whose runs are no channel.
fn report_runs<'py>(
    py: Python<'py>,
    runs: &std::sync::mpsc::Receiver<(usize, sbmlsim_fit::RunAnswer)>,
    on_run: Option<&Bound<'py, PyAny>>,
) -> PyResult<()> {
    let Some(on_run) = on_run else {
        return Ok(());
    };
    while let Ok((index, run)) = runs.try_recv() {
        on_run.call1((index, pythonize::pythonize(py, &run)?))?;
    }
    Ok(())
}

/// Runs a fit of the contract `fit/1` on the given models, see `LoadedModel.fit`.
fn run_fit<'py>(
    py: Python<'py>,
    models: Vec<(String, Arc<sbmlsim_host::LoadedModel>)>,
    request: &Bound<'_, PyAny>,
    threads: Option<usize>,
    on_run: Option<Bound<'py, PyAny>>,
    hosts: Hosts<'py>,
) -> PyResult<Bound<'py, PyAny>> {
    let observe = hosts.observe.map(host_of);
    let derive = hosts.derive.map(derive_of);
    let request: sbmlsim_fit::FitRequest =
        serde_path_to_error::deserialize(&mut pythonize::Depythonizer::from_object(request))
            .map_err(|error| {
                PyValueError::new_err(format!("request: {}: {}", error.path(), error.inner()))
            })?;
    let answer = reported(py, on_run.as_ref(), move |stop, report| {
        sbmlsim_fit::fit_reporting_models_hosted(
            &request, models, threads, stop, report, observe, derive,
        )
    })?
    .map_err(fit_error)?;
    pythonize::pythonize(py, &answer).map_err(Into::into)
}

/// Runs a fit on a thread of its own while the caller checks the signals of python, the loop of
/// every fit of the bindings (`LoadedModel.fit`, `fit_models`, `DocumentProblem.fit`): `fit` is
/// called with the stop of the fit and, with `on_run`, the report of every run which finished,
/// which is sent to the thread of the caller and called there with the GIL.
///
/// The fit holds no GIL, so the signals of python are checked while it runs: an interrupt
/// stops the optimizer at its next iteration, the runs which finished before are reported and
/// the interrupt is raised; an exception of `on_run` stops the fit as well and is raised. The
/// thread is joined either way, which keeps a stopped fit from reaching into the models of a
/// caller which went on.
pub(crate) fn reported<'py, T, E>(
    py: Python<'py>,
    on_run: Option<&Bound<'py, PyAny>>,
    fit: impl FnOnce(&sbmlsim_fit::Stop, Option<sbmlsim_fit::OnRun<'_>>) -> Result<T, E> + Send,
) -> PyResult<Result<T, E>>
where
    T: Send,
    E: Send,
{
    let stop = sbmlsim_fit::Stop::new();
    let (sender, runs) = std::sync::mpsc::channel::<(usize, sbmlsim_fit::RunAnswer)>();
    let reporting = on_run.is_some();
    std::thread::scope(|scope| {
        let worker = std::thread::Builder::new()
            .name("sbmlsim-fit".to_string())
            .spawn_scoped(scope, {
                let stop = &stop;
                move || {
                    if !reporting {
                        drop(sender);
                        return fit(stop, None);
                    }
                    // the runs are reported from the threads of the pool and are sent to the
                    // thread of the caller, which is the one that may hold the GIL, so the
                    // sender of them is locked: one lock per run of the fit
                    let sender = std::sync::Mutex::new(sender);
                    let report = |index: usize, run: &sbmlsim_fit::RunAnswer| {
                        let sender = sender.lock().unwrap_or_else(|held| held.into_inner());
                        drop(sender.send((index, run.clone())));
                    };
                    fit(stop, Some(&report))
                }
            })
            .map_err(|error| InternalError::new_err(format!("the fit has no thread: {error}")))?;
        while !worker.is_finished() {
            py.detach(|| std::thread::sleep(std::time::Duration::from_millis(20)));
            if let Err(error) = report_runs(py, &runs, on_run) {
                stop.stop();
                py.detach(|| drop(worker.join()));
                return Err(error);
            }
            if let Err(interrupt) = py.check_signals() {
                stop.stop();
                py.detach(|| drop(worker.join()));
                // the runs which finished before the fit was stopped are what a caller keeps
                // of it; an error of the report is none of the interrupt it asked for
                drop(report_runs(py, &runs, on_run));
                return Err(interrupt);
            }
        }
        let answer = py
            .detach(|| worker.join())
            .map_err(|_| InternalError::new_err("the fit panicked"))?;
        // the runs which finished while the fit was joined are reported as well, so every run
        // of the answer was reported before it is answered
        report_runs(py, &runs, on_run)?;
        Ok(answer)
    })
}

/// The models of a fit, in the order of the mapping, which is the order of their instances.
pub(crate) fn models_of(
    models: &Bound<'_, PyDict>,
) -> PyResult<Vec<(String, Arc<sbmlsim_host::LoadedModel>)>> {
    if models.is_empty() {
        return Err(PyValueError::new_err("a fit simulates at least one model"));
    }
    let mut of = Vec::with_capacity(models.len());
    for (id, model) in models.iter() {
        let id: String = id.extract().map_err(|_| {
            PyValueError::new_err("the models of a fit are keyed by the id of a model")
        })?;
        let model: PyRef<'_, LoadedModel> = model.extract().map_err(|_| {
            PyValueError::new_err(format!("the model '{id}' of the fit is no loaded model"))
        })?;
        of.push((id, model.model.clone()));
    }
    Ok(of)
}

/// Fits the parameters of several models to data and gives what the fit found.
///
/// This is `LoadedModel.fit` of a fit of more than one model, e.g. of data which is the data
/// of two builds of a model: `models` are the loaded models by the id the conditions of the
/// request name them by, and every condition of the request names the model it simulates
/// (`model` of a condition of `fit/1`). A thread of the fit holds an instance of every model
/// its points met, so a fit of two models is twice the memory of a fit of one.
///
/// Raises `ValueError` for a mapping which is empty or holds something which is no loaded
/// model, for a condition which names a model the fit has not or names none at all, and
/// otherwise as `LoadedModel.fit`, whose `observe` and `derive` it takes as well.
#[pyfunction]
#[pyo3(signature = (models, request, *, threads=None, on_run=None, observe=None, derive=None))]
pub(crate) fn fit_models<'py>(
    py: Python<'py>,
    models: &Bound<'_, PyDict>,
    request: &Bound<'_, PyAny>,
    threads: Option<usize>,
    on_run: Option<Bound<'py, PyAny>>,
    observe: Option<Bound<'py, PyAny>>,
    derive: Option<Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyAny>> {
    run_fit(
        py,
        models_of(models)?,
        request,
        threads,
        on_run,
        Hosts { observe, derive },
    )
}

/// The functions of the host of a fit from python: the one of its observables and the one of
/// its derived values.
pub(crate) struct Hosts<'py> {
    observe: Option<Bound<'py, PyAny>>,
    derive: Option<Bound<'py, PyAny>>,
}

/// The function of the host which derives the targets of the host of the conditions of a fit
/// from a callable of python, `derive(question)`: the question of the derived values of an
/// evaluation, `{"points": [{"index", "condition", "targets", "values"}, ...]}` (`values` by the
/// id of an entity, what the condition sets before the initialization), answered by
/// `{"values": [[value of every target] of every point], "errors": [{"index", "message"}]}`.
/// The callable is called with the GIL, from the thread of the evaluation; an exception of it
/// fails the evaluation.
pub(crate) fn derive_of(derive: Bound<'_, PyAny>) -> Arc<sbmlsim_fit::Derive> {
    let derive: Py<PyAny> = derive.unbind();
    Arc::new(
        move |question: &sbmlsim_abi::HostDerive| -> Result<sbmlsim_abi::HostDerived, String> {
            Python::attach(|py| derived_answer(py, &derive, question))
        },
    )
}

/// Calls a function of the derived values of python with a question and reads its answer.
pub(crate) fn derived_answer<Q: serde::Serialize>(
    py: Python<'_>,
    derive: &Py<PyAny>,
    question: &Q,
) -> Result<sbmlsim_abi::HostDerived, String> {
    let question = pythonize::pythonize(py, question).map_err(|e| e.to_string())?;
    let answer = derive
        .call1(py, (question,))
        .map_err(|error| error.to_string())?;
    let answer = answer.bind(py);
    serde_path_to_error::deserialize(&mut pythonize::Depythonizer::from_object(answer))
        .map_err(|error| format!("the answer of derive: {}: {}", error.path(), error.inner()))
}

/// The function of the host of a problem from a callable of python, `observe(question)`: the
/// question of the observables of the host of an evaluation as `Scan.ask` gives it,
/// `{"observables": [id, ...], "points": [{"index", "time", "columns"}, ...], "scalars": []}`,
/// answered as `Scan.tell_observed` takes it, `{"values": {id: [value of every point]},
/// "errors": [...]}`. The callable is called with the GIL, from the thread of the evaluation;
/// an exception of it fails the evaluation.
pub(crate) fn host_of(observe: Bound<'_, PyAny>) -> Arc<sbmlsim_fit::Observe> {
    let observe: Py<PyAny> = observe.unbind();
    Arc::new(
        move |question: &HostObservables| -> Result<HostObserved, String> {
            Python::attach(|py| {
                let question =
                    crate::scan::question_dict(py, question.clone()).map_err(|e| e.to_string())?;
                let answer = observe
                    .call1(py, (question,))
                    .map_err(|error| error.to_string())?;
                crate::scan::observed_of(answer.bind(py)).map_err(|error| error.to_string())
            })
        },
    )
}

/// The problem of a fit of several models, for an optimizer which stays in python.
///
/// This is `LoadedModel.fit_problem` of a fit of more than one model, see `fit_models`.
/// `observe(question)` answers the observables of the host of a request whose curves read
/// them (the reduction `host`, sbmlsim's `Custom`), see the module `fitproblem`, and
/// `derive(question)` derives the targets of the host of its conditions (`derive` of a condition
/// of `fit/1`, sbmlsim's hybridizations, since 0.48.0), see `derive_of`; a request of such
/// conditions without it raises `ValueError`.
///
/// Raises the errors of `fit_models`: the starts of the request are not read here.
#[pyfunction]
#[pyo3(signature = (models, request, *, threads=None, observe=None, derive=None))]
pub(crate) fn fit_problem_of_models(
    py: Python<'_>,
    models: &Bound<'_, PyDict>,
    request: &Bound<'_, PyAny>,
    threads: Option<usize>,
    observe: Option<Bound<'_, PyAny>>,
    derive: Option<Bound<'_, PyAny>>,
) -> PyResult<crate::fit::FitProblem> {
    let request: sbmlsim_fit::FitRequest =
        serde_path_to_error::deserialize(&mut pythonize::Depythonizer::from_object(request))
            .map_err(|error| {
                PyValueError::new_err(format!("request: {}: {}", error.path(), error.inner()))
            })?;
    let models = models_of(models)?;
    let observe = observe.map(host_of);
    let derive = derive.map(derive_of);
    let problem = py
        .detach(|| {
            sbmlsim_fit::problem_of_models_hosted(&request, models, threads, observe, derive)
        })
        .map_err(fit_error)?;
    Ok(crate::fit::FitProblem::new(problem))
}
