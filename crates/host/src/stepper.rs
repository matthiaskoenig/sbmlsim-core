//! The stepper of the native engine: [`sbmlsim_engine::Stepper`] on the functions of a loaded
//! model in a store of its own, which is advanced from a given state one interval at a time.
//!
//! A stepper is an instance of its own: its integrator, its state and the store of its model
//! belong to it alone, so the steppers of one model are advanced on several threads, each by one
//! thread at a time, with the bits of one thread. The steppers of a model share its description.
//!
//! The stores of the steppers belong to a wasmtime engine of their own ([`StepperEngine`]),
//! whose linear memories reserve no address space beyond their size ([`stepper_config`]): the
//! engine of the runtime reserves 4 GiB and a guard for every linear memory, so that the
//! compiled code needs no bounds checks, which is 8.5 GB of address space per store of a model
//! and mathlib, and a process reached its limit of address space at about 16000 steppers (and
//! at about 10900 with the default limit of the memory maps of linux, `vm.max_map_count`
//! 65530, at 6 maps per store). A store of a stepper takes one map per linear memory, the size of
//! the memory: about 1.2 MB of address space for the memories of mathlib and the model, of
//! which the pages touched are resident. The code of a stepper checks the bounds of its
//! accesses instead, which costs about 5 % of an advance (measured on the cell model of
//! `testdata/models` and the droplet ischemia-reperfusion model of `testdata/stepper`).

use std::sync::{Arc, OnceLock};

use sbmlsim_abi::{IntegratorSettings, ModelDescription};
use sbmlsim_engine::{EngineError, Readout, StepStats, Stepper};
use wasmtime::{Config, Engine, Module};

use crate::LoadedModel;
use crate::execution::Execution;
use crate::native::{NativeModel, StoreHandle, native_model};

/// The configuration of the engine of the steppers: the features of the engine of the runtime,
/// and linear memories which reserve no address space beyond their size, no guard regions and
/// no copy-on-write images, so a store maps one region per memory, and memories which may move
/// when they grow.
pub(crate) fn stepper_config(cache: Option<wasmtime::Cache>) -> Config {
    let mut config = Config::new();
    config
        .epoch_interruption(true)
        .wasm_gc(false)
        .wasm_memory64(false)
        .wasm_multi_memory(false)
        .wasm_relaxed_simd(false)
        .memory_reservation(0)
        .memory_reservation_for_growth(0)
        .memory_guard_size(0)
        .guard_before_linear_memory(false)
        .memory_may_move(true)
        .memory_init_cow(false)
        .cache(cache);
    config
}

/// The wasmtime engine of the steppers of a runtime and its `mathlib.wasm`, made at the first
/// stepper, so a runtime which makes none compiles nothing for it.
pub(crate) struct StepperEngine {
    mathlib_wasm: Arc<[u8]>,
    cache: Option<wasmtime::Cache>,
    execution: Execution,
    built: OnceLock<Result<(Engine, Module), String>>,
}

impl StepperEngine {
    pub(crate) fn new(
        mathlib_wasm: &[u8],
        cache: Option<wasmtime::Cache>,
        execution: Execution,
    ) -> StepperEngine {
        StepperEngine {
            mathlib_wasm: mathlib_wasm.into(),
            cache,
            execution,
            built: OnceLock::new(),
        }
    }

    /// The engine and mathlib, made once.
    fn get(&self) -> Result<&(Engine, Module), EngineError> {
        self.built
            .get_or_init(|| {
                let engine = Engine::new(&stepper_config(self.cache.clone()))
                    .map_err(|e| format!("{e:#}"))?;
                let mathlib = Module::new(&engine, &*self.mathlib_wasm)
                    .map_err(|e| format!("mathlib.wasm does not compile: {e:#}"))?;
                self.execution.register(&engine);
                Ok((engine, mathlib))
            })
            .as_ref()
            .map_err(|message| EngineError::Internal(message.clone()))
    }
}

/// The model of a [`LoadedModel`] for its steppers: its `model.wasm`, compiled for the engine of
/// the steppers at the first one.
pub(crate) struct ModelOfSteppers {
    engine: Arc<StepperEngine>,
    wasm: Arc<[u8]>,
    module: OnceLock<Result<Module, String>>,
}

impl ModelOfSteppers {
    pub(crate) fn new(engine: &Arc<StepperEngine>, wasm: &[u8]) -> ModelOfSteppers {
        ModelOfSteppers {
            engine: Arc::clone(engine),
            wasm: wasm.into(),
            module: OnceLock::new(),
        }
    }
}

impl LoadedModel {
    /// The functions of this model in a store of the engine of the steppers.
    fn stepper_model(&self) -> Result<NativeModel, EngineError> {
        let steppers = &self.steppers;
        let (engine, mathlib) = steppers.engine.get()?;
        let module = steppers
            .module
            .get_or_init(|| {
                Module::new(engine, &*steppers.wasm)
                    .map_err(|e| format!("model.wasm does not compile: {e:#}"))
            })
            .as_ref()
            .map_err(|message| EngineError::Internal(message.clone()))?;
        native_model(
            engine,
            mathlib,
            module,
            self.description(),
            self.max_memory(),
            self.execution(),
        )
        .map_err(instantiation)
    }
}

/// A stepper of a loaded model in the native engine ([`LoadedModel::stepper`]), see the
/// module documentation and [`Stepper`].
pub struct NativeStepper {
    stepper: Stepper,
    store: StoreHandle,
    model: Arc<LoadedModel>,
}

// SAFETY: the stepper owns the model of its store and `store` is the other handle of that store,
// see the safety comment of `WasmModel`: both move with the stepper, nothing clones the handle,
// so every handle of the `Rc` of the store moves to another thread at once. `Sync` is not
// implied: a stepper is advanced by one thread at a time, and a caller which shares one between
// threads puts it behind a lock, as the python bindings do.
unsafe impl Send for NativeStepper {}

/// An error of the native model which is no error of a request: the model does not instantiate.
fn instantiation(error: anyhow::Error) -> EngineError {
    EngineError::Internal(format!("the model does not instantiate: {error:#}"))
}

impl LoadedModel {
    /// A stepper of this model in a store of its own, initialized with `changes` as the
    /// pre-initialization values of a request, see [`Stepper::new`].
    ///
    /// # Errors
    ///
    /// As [`Stepper::new`]; a model which does not instantiate is an [`EngineError::Internal`].
    pub fn stepper(
        self: &Arc<Self>,
        settings: IntegratorSettings,
        changes: &[(String, f64)],
    ) -> Result<NativeStepper, EngineError> {
        let native = self.stepper_model()?;
        native.store.begin(self.execution());
        let stepper = Stepper::new(
            native.model,
            Arc::clone(self.shared_description()),
            settings,
            changes,
        )?;
        Ok(NativeStepper {
            stepper,
            store: native.store,
            model: Arc::clone(self),
        })
    }
}

impl NativeStepper {
    /// The description of the model.
    pub fn description(&self) -> &ModelDescription {
        self.stepper.description()
    }

    /// The state, see [`Stepper::state`].
    pub fn state(&self) -> &[f64] {
        self.stepper.state()
    }

    /// The time of the state, see [`Stepper::time`].
    pub fn time(&self) -> f64 {
        self.stepper.time()
    }

    /// The parameters, see [`Stepper::parameters`].
    pub fn parameters(&self) -> &[f64] {
        self.stepper.parameters()
    }

    /// Advances from `y` at `t0` to `t1`, see [`Stepper::advance`].
    ///
    /// # Errors
    ///
    /// As [`Stepper::advance`].
    pub fn advance(&mut self, y: &[f64], t0: f64, t1: f64) -> Result<StepStats, EngineError> {
        self.store.begin(self.model.execution());
        self.stepper.advance(y, t0, t1)
    }

    /// Sets the state and its time, see [`Stepper::set_state`].
    ///
    /// # Errors
    ///
    /// As [`Stepper::set_state`].
    pub fn set_state(&mut self, y: &[f64], t: f64) -> Result<(), EngineError> {
        self.stepper.set_state(y, t)
    }

    /// Sets parameters by their index, see [`Stepper::set_parameters`].
    ///
    /// # Errors
    ///
    /// As [`Stepper::set_parameters`].
    pub fn set_parameters(&mut self, values: &[(u32, f64)]) -> Result<(), EngineError> {
        self.store.begin(self.model.execution());
        self.stepper.set_parameters(values)
    }

    /// Sets values by selection, see [`Stepper::set_values`].
    ///
    /// # Errors
    ///
    /// As [`Stepper::set_values`].
    pub fn set_values(&mut self, values: &[(String, f64)]) -> Result<(), EngineError> {
        self.store.begin(self.model.execution());
        self.stepper.set_values(values)
    }

    /// Resolves selections, see [`Stepper::readout`].
    ///
    /// # Errors
    ///
    /// As [`Stepper::readout`].
    pub fn readout(&self, selections: &[impl AsRef<str>]) -> Result<Readout, EngineError> {
        self.stepper.readout(selections)
    }

    /// The values of a readout at the state, see [`Stepper::values`].
    ///
    /// # Errors
    ///
    /// As [`Stepper::values`].
    pub fn values(&mut self, readout: &Readout) -> Result<Vec<f64>, EngineError> {
        self.store.begin(self.model.execution());
        self.stepper.values(readout)
    }

    /// A copy of the stepper by its state in a store of its own, see [`Stepper::copy`].
    ///
    /// # Errors
    ///
    /// As [`Stepper::copy`]; a model which does not instantiate is an
    /// [`EngineError::Internal`].
    pub fn copy(&self) -> Result<NativeStepper, EngineError> {
        let native = self.model.stepper_model()?;
        native.store.begin(self.model.execution());
        let stepper = self.stepper.copy(native.model)?;
        Ok(NativeStepper {
            stepper,
            store: native.store,
            model: Arc::clone(&self.model),
        })
    }

    /// An estimate of the memory of the stepper in bytes: the stepper with its integrator
    /// ([`Stepper::memory_bytes`]) and the linear memories of the store of its model (the one of
    /// the model and the one of mathlib, about 1.2 MB, mapped at their size, of which the pages
    /// touched are resident). Not counted: the description and the code of the model, which the
    /// steppers of a model share, and the objects wasmtime keeps for a store.
    pub fn memory_bytes(&self) -> usize {
        self.stepper.memory_bytes() + self.store.memory_bytes()
    }
}
