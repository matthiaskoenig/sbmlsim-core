//! The stepper: an instance of a model advanced from a given state one interval at a time
//! (`LoadedModel.stepper`), with the values it reads between two advances.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use numpy::{AllowTypeChange, PyArray1, PyArrayLike1};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyDict;
use sbmlsim_abi::{EngineError, EntityKind, IntegratorSettings, ModelDescription};
use sbmlsim_host::{NativeStepper, Readout};

use crate::errors::{poisoned, simulation_error};

/// The ids of the state and of the parameters of a model, which the steppers of a model and their
/// copies share.
struct Ids {
    /// The selection of every value of the state: `[S]` of a species which stores its
    /// concentration, else the id.
    states: Vec<String>,
    parameters: Vec<String>,
    /// The index of every parameter by its id.
    index: HashMap<String, u32>,
}

impl Ids {
    fn of(desc: &ModelDescription) -> Ids {
        let states = desc
            .states
            .iter()
            .map(|state| match state.kind {
                EntityKind::Species {
                    stores_concentration: true,
                    ..
                } => format!("[{}]", state.id),
                _ => state.id.clone(),
            })
            .collect();
        let parameters: Vec<String> = desc.parameters.iter().map(|p| p.id.clone()).collect();
        let mut index = HashMap::with_capacity(parameters.len());
        for (at, id) in parameters.iter().enumerate() {
            index.entry(id.clone()).or_insert(at as u32);
        }
        Ids {
            states,
            parameters,
            index,
        }
    }
}

/// The stepper and the readout of the selections it read last, which a read of the same
/// selections reuses.
struct Held {
    stepper: NativeStepper,
    readout: Option<(Vec<String>, Readout)>,
}

/// A model advanced from a given state one interval at a time, see `LoadedModel.stepper`.
#[pyclass(frozen, module = "sbmlsim_core")]
pub(crate) struct Stepper {
    // a native stepper is Send and not Sync, which a python object must be; the lock is taken
    // without the GIL, so a second thread which advances the stepper waits without holding it
    held: Mutex<Held>,
    ids: Arc<Ids>,
    model: String,
}

/// What an advance answers: the state at its end, the time and the counters of its integrator.
#[pyclass(frozen, module = "sbmlsim_core")]
pub(crate) struct AdvanceResult {
    state: Py<PyArray1<f64>>,
    time: f64,
    steps: u64,
    rejected: u64,
}

#[pymethods]
impl AdvanceResult {
    /// The state at the end of the advance, an array of float64 in the order of
    /// `Stepper.state_ids` (a copy of the one of the stepper).
    #[getter]
    fn state<'py>(&self, py: Python<'py>) -> Bound<'py, PyArray1<f64>> {
        self.state.bind(py).clone()
    }

    /// The end of the advance, the time of its state.
    #[getter]
    fn time(&self) -> f64 {
        self.time
    }

    /// The steps the integrator took.
    #[getter]
    fn steps(&self) -> u64 {
        self.steps
    }

    /// The attempts of a step the integrator rejected (the failures of its error test and of
    /// the convergence of its nonlinear solver).
    #[getter]
    fn rejected(&self) -> u64 {
        self.rejected
    }
}

/// The integrator settings of a stepper: the fields of `settings` over the defaults of
/// `simulation/1`.
fn settings_of(settings: Option<&Bound<'_, PyAny>>) -> PyResult<IntegratorSettings> {
    let Some(settings) = settings else {
        return Ok(IntegratorSettings::default());
    };
    let given: serde_json::Map<String, serde_json::Value> = pythonize::depythonize(settings)
        .map_err(|error| PyValueError::new_err(format!("settings: {error}")))?;
    let Ok(serde_json::Value::Object(mut merged)) =
        serde_json::to_value(IntegratorSettings::default())
    else {
        return Err(PyValueError::new_err(
            "settings: the defaults do not serialize",
        ));
    };
    merged.extend(given);
    serde_json::from_value(serde_json::Value::Object(merged))
        .map_err(|error| PyValueError::new_err(format!("settings: {error}")))
}

/// The pairs of id and value of a mapping (in its order) or of a sequence of pairs.
fn pairs_of(values: &Bound<'_, PyAny>, what: &str) -> PyResult<Vec<(String, f64)>> {
    let pairs = match values.cast::<PyDict>() {
        Ok(dict) => dict
            .iter()
            .map(|(id, value)| Ok((id.extract::<String>()?, value.extract::<f64>()?)))
            .collect::<PyResult<Vec<_>>>(),
        Err(_) => values.extract::<Vec<(String, f64)>>(),
    };
    pairs.map_err(|error| PyValueError::new_err(format!("{what}: {error}")))
}

/// The values of an array-like as a vector.
fn vector(values: &PyArrayLike1<'_, f64, AllowTypeChange>) -> PyResult<Vec<f64>> {
    Ok(values.as_array().to_vec())
}

impl Stepper {
    /// Creates the stepper of a loaded model, see `LoadedModel.stepper`.
    pub(crate) fn create(
        py: Python<'_>,
        model: &Arc<sbmlsim_host::LoadedModel>,
        settings: Option<&Bound<'_, PyAny>>,
        changes: Option<&Bound<'_, PyAny>>,
        seed: Option<u64>,
    ) -> PyResult<Stepper> {
        let settings = settings_of(settings)?;
        let changes = match changes {
            Some(changes) => pairs_of(changes, "changes")?,
            None => Vec::new(),
        };
        let stepper = py
            .detach(|| model.stepper(settings, &changes, seed))
            .map_err(simulation_error)?;
        let ids = Arc::new(Ids::of(model.description()));
        Ok(Stepper {
            model: model.description().id.clone(),
            held: Mutex::new(Held {
                stepper,
                readout: None,
            }),
            ids,
        })
    }

    /// Runs `call` on the held stepper without the GIL.
    fn with<T: Send>(
        &self,
        py: Python<'_>,
        call: impl FnOnce(&mut Held) -> Result<T, EngineError> + Send,
    ) -> PyResult<T> {
        py.detach(|| {
            let mut held = self.held.lock().map_err(poisoned)?;
            call(&mut held)
        })
        .map_err(simulation_error)
    }
}

#[pymethods]
impl Stepper {
    /// The state after the initialization, then after the last advance or `set_state`, as a new
    /// array of float64 in the order of `state_ids`.
    #[getter]
    fn state<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyArray1<f64>>> {
        let state = self.with(py, |held| Ok(held.stepper.state().to_vec()))?;
        Ok(PyArray1::from_vec(py, state))
    }

    /// The selection of every value of the state, in its order: `[S]` of a species which stores
    /// its concentration, the id of every other state (the amount of a species, a parameter or
    /// a compartment of a rate rule); a new list by every access.
    #[getter]
    fn state_ids(&self) -> Vec<String> {
        self.ids.states.clone()
    }

    /// The time of the state: 0 after the initialization, then the end of the last advance or
    /// the time of `set_state`.
    #[getter]
    fn time(&self, py: Python<'_>) -> PyResult<f64> {
        self.with(py, |held| Ok(held.stepper.time()))
    }

    /// The parameters in the order of `parameter_ids`, as a new array of float64: the ones of
    /// the initialization, then as `set_parameters` and the events left them.
    #[getter]
    fn parameters<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyArray1<f64>>> {
        let parameters = self.with(py, |held| Ok(held.stepper.parameters().to_vec()))?;
        Ok(PyArray1::from_vec(py, parameters))
    }

    /// The ids of the parameters of the model, in their order; a new list by every access.
    #[getter]
    fn parameter_ids(&self) -> Vec<String> {
        self.ids.parameters.clone()
    }

    /// An estimate of the memory of the stepper in bytes: the stepper with its integrator and
    /// the linear memories of the store of its model (the one of the model and the one of
    /// mathlib, about 1.2 MB, mapped at their size, of which the pages touched are resident).
    /// The description and the code of the model, which the steppers of a model share, are not
    /// counted.
    #[getter]
    fn memory_bytes(&self, py: Python<'_>) -> PyResult<usize> {
        self.with(py, |held| Ok(held.stepper.memory_bytes()))
    }

    /// Integrates the model from `state` at `t0` to `t1`, with the events and the
    /// discontinuities of the interval as a simulation handles them, and gives the state at
    /// `t1` with the counters of the integrator; the stepper holds that state at `t1`
    /// afterwards. `state` is the state of the stepper and `t0` its time when they are none.
    ///
    /// The integrator starts again for every advance, from the given state: a chain of advances
    /// is one simulation within the tolerances of the integrator, not to the bit. The GIL is
    /// released while the stepper advances, so steppers advance on several threads, with the
    /// bits of one thread.
    ///
    /// Raises `RequestError` for a state of the wrong length or with a value which is not
    /// finite and for an interval which is not finite or ends before it starts, which change
    /// nothing, and the errors of a simulation for an advance which fails, after which the
    /// stepper raises `InternalError` for every advance.
    #[pyo3(signature = (t1, *, state=None, t0=None))]
    fn advance(
        &self,
        py: Python<'_>,
        t1: f64,
        state: Option<PyArrayLike1<'_, f64, AllowTypeChange>>,
        t0: Option<f64>,
    ) -> PyResult<AdvanceResult> {
        let state = state.as_ref().map(vector).transpose()?;
        let (state, stats) = self.with(py, |held| {
            let stepper = &mut held.stepper;
            let y = match state {
                Some(state) => state,
                None => stepper.state().to_vec(),
            };
            let t0 = t0.unwrap_or_else(|| stepper.time());
            let stats = stepper.advance(&y, t0, t1)?;
            Ok((stepper.state().to_vec(), stats))
        })?;
        Ok(AdvanceResult {
            state: PyArray1::from_vec(py, state).unbind(),
            time: t1,
            steps: stats.steps,
            rejected: stats.rejected,
        })
    }

    /// Sets the state (in the order of `state_ids`) and its time, the time of the stepper when
    /// it is none, without integrating: an advance from them is the advance from that state at
    /// that time, to the bit. Raises `RequestError` for a state of the wrong length or with a
    /// value which is not finite and for a time which is not finite, which change nothing.
    #[pyo3(signature = (state, time=None))]
    fn set_state(
        &self,
        py: Python<'_>,
        state: PyArrayLike1<'_, f64, AllowTypeChange>,
        time: Option<f64>,
    ) -> PyResult<()> {
        let state = vector(&state)?;
        self.with(py, |held| {
            let time = time.unwrap_or_else(|| held.stepper.time());
            held.stepper.set_state(&state, time)
        })
    }

    /// Sets parameters by their id (a mapping of id to value) for the advances after it: the
    /// values which depend on them (the constants and the targets of the assignment rules) are
    /// computed again, the initial assignments are not. Raises `RequestError` for an id which
    /// is no parameter, a parameter which a rule determines and a value which is not finite,
    /// which change nothing.
    fn set_parameters(&self, py: Python<'_>, values: &Bound<'_, PyAny>) -> PyResult<()> {
        let pairs = pairs_of(values, "values")?;
        let indexed = pairs
            .into_iter()
            .map(|(id, value)| match self.ids.index.get(&id) {
                Some(&at) => Ok((at, value)),
                None => Err(simulation_error(EngineError::Request(format!(
                    "model {} has no parameter {id}",
                    self.model
                )))),
            })
            .collect::<PyResult<Vec<_>>>()?;
        self.with(py, |held| held.stepper.set_parameters(&indexed))
    }

    /// Sets values by selection (a mapping of id to value, or pairs), one after the other in
    /// their order, as libroadrunner's `setValue` sets them: `S` the amount of a species, `[S]`
    /// its concentration, converted with the size its compartment has at that point, any other
    /// id the value of its entity (a parameter, a compartment, a state of a rate rule). A
    /// compartment which is set keeps the amounts of the species which store their amount (a
    /// species which stores its concentration keeps it). The values which depend on
    /// them are computed again after the last one, the initial assignments are not. Raises
    /// `RequestError` for an unknown id, an entity a rule determines, an id given twice and a
    /// value which is not finite, which change nothing.
    fn set_values(&self, py: Python<'_>, values: &Bound<'_, PyAny>) -> PyResult<()> {
        let pairs = pairs_of(values, "values")?;
        self.with(py, |held| held.stepper.set_values(&pairs))
    }

    /// The values of `selections` at the time and the state of the stepper, as a new array of
    /// float64 in their order: the selections of a simulation (`S` the amount of a species, `[S]`
    /// its concentration, a reaction its rate, a parameter, a compartment, `time`), as the row
    /// of a simulation at that time and state reads them, the rate of change `X'` of a state
    /// (the amount per time of a species, as libroadrunner's `X'`) and the unscaled elasticity
    /// `uec(R, S)` = d R / d [S] of a selection (a reaction rate) in the concentration of a
    /// species which is a state (a central difference of the step 6.06e-6, the cube root of
    /// the machine epsilon, times the concentration or, where it is larger, `atol / rtol` of the
    /// state in concentration, one-sided below that step). The selections are resolved
    /// once and kept for the reads of the same selections after it. Raises `RequestError` for an
    /// id which is no selection of the model and `UnsupportedError` for a rate or an
    /// elasticity of a model of algebraic rules.
    fn values<'py>(
        &self,
        py: Python<'py>,
        selections: Vec<String>,
    ) -> PyResult<Bound<'py, PyArray1<f64>>> {
        let values = self.with(py, |held| {
            let reuse = matches!(&held.readout, Some((names, _)) if *names == selections);
            if !reuse {
                let readout = held.stepper.readout(&selections)?;
                held.readout = Some((selections, readout));
            }
            let Held { stepper, readout } = held;
            let (_, readout) = readout.as_ref().expect("the readout was set");
            stepper.values(readout)
        })?;
        Ok(PyArray1::from_vec(py, values))
    }

    /// A copy of the stepper by its state: a new instance of the model with the settings and the
    /// changes of this one and with its state, time, parameters and state of the events, which
    /// advances from there with the bits of this one. Raises `InternalError` for a stepper whose
    /// advance failed.
    fn copy(&self, py: Python<'_>) -> PyResult<Stepper> {
        let stepper = self.with(py, |held| held.stepper.copy())?;
        Ok(Stepper {
            held: Mutex::new(Held {
                stepper,
                readout: None,
            }),
            ids: Arc::clone(&self.ids),
            model: self.model.clone(),
        })
    }
}
