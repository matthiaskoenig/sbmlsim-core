//! The stepper of the native engine: [`sbmlsim_engine::Stepper`] on the functions of a loaded
//! model in a store of its own, which is advanced from a given state one interval at a time.
//!
//! A stepper is an instance of its own: its integrator, its state and the store of its model
//! belong to it alone, so the steppers of one model are advanced on several threads, each by one
//! thread at a time, with the bits of one thread. The steppers of a model share its description.

use std::sync::Arc;

use sbmlsim_abi::{IntegratorSettings, ModelDescription};
use sbmlsim_engine::{EngineError, Readout, StepStats, Stepper};

use crate::LoadedModel;
use crate::native::StoreHandle;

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
        let native = self.native_model().map_err(instantiation)?;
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
        let native = self.model.native_model().map_err(instantiation)?;
        native.store.begin(self.model.execution());
        let stepper = self.stepper.copy(native.model)?;
        Ok(NativeStepper {
            stepper,
            store: native.store,
            model: Arc::clone(&self.model),
        })
    }

    /// An estimate of the memory of the stepper in bytes, see [`Stepper::memory_bytes`]; the
    /// store of its model is not counted.
    pub fn memory_bytes(&self) -> usize {
        self.stepper.memory_bytes()
    }
}
