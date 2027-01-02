//! The native engine runs host-compiled Rust and SUNDIALS. A model loaded by
//! [`crate::Runtime`] uses Wasmtime for its model functions and math library.
//! Calls copy states and results across the Wasmtime store. Parameters remain
//! resident during scoped solver calls and synchronize after parameter changes.
//! A model loaded by [`crate::NativeRuntime`] uses native function pointers
//! and the host math library, with direct access to the caller's state vectors.
//!
//! The native solver uses the host math library for operations such as CVODE's
//! step-size calculation. Its accepted steps can differ from `engine.wasm`.
//!
//! With the feature `native` it is the engine of every call of a caller which has it, the
//! python bindings among them: the batch and the fit simulate on it, and
//! [`crate::LoadedModel::initial_selections`] and [`crate::LoadedModel::prepare`] read the
//! initial values of a DAE or delay model and resolve the plan of a prepared request in it as
//! well, so the values a caller reads and the plan its points run come from the engine which
//! runs them. `engine.wasm` is then only the engine of the browser
//! ([`crate::ENGINE_WASM`], which the JavaScript host loads) and of a build without the
//! feature.

#[cfg(feature = "wasm-runtime")]
use std::cell::RefCell;
use std::collections::BTreeMap;
#[cfg(feature = "wasm-runtime")]
use std::rc::Rc;
use std::sync::{Arc, Weak};

#[cfg(feature = "wasm-runtime")]
use anyhow::Context;
#[cfg(feature = "wasm-runtime")]
use sbmlsim_abi::{self as abi, ModelDescription, ModelSizes};
use sbmlsim_abi::{SimulationRequest, SimulationResult, SimulationStats};
use sbmlsim_engine::{EngineError, ModelFns};
#[cfg(feature = "wasm-runtime")]
use wasmtime::{Memory, MemoryType, Store, TypedFunc};

#[cfg(feature = "wasm-runtime")]
use crate::{MAX_MEMORY_BYTES, MemoryLimit, Runtime, linker_without_wasi, wasm_address};

/// A model loaded into the native engine ([`Runtime::instantiate_native`],
/// [`crate::LoadedModel::instantiate_native`]).
pub struct NativeInstance {
    pub(crate) equations: Option<Arc<sbmlsim_ir::Model>>,
    engine: sbmlsim_engine::Engine,
    store: StoreHandle,
    /// The loaded model this instance is of, which a prepared request is checked against.
    identity: Arc<()>,
    /// The plan of every prepared request this instance resolved, see
    /// [`NativeInstance::simulate_prepared`].
    prepared: BTreeMap<usize, CachedPrepared>,
}

/// The plan of a prepared request in one native engine, with a weak handle to the request it
/// belongs to, so that the plan of a request which was dropped is dropped with it.
struct CachedPrepared {
    owner: Weak<crate::PreparedInner>,
    plan: sbmlsim_engine::PreparedRequest,
}

// SAFETY: an instance owns its solver. The C backend shares only immutable model code.
// For the Wasmtime backend the two handles of the `Rc` are the one inside `store`
// and the one of the `WasmModel` which `engine` owns as its `ModelFns`; `instantiate_native`
// creates both and hands out neither, and nothing clones the `Rc` afterwards, so every handle
// of the count moves with the instance and no two threads ever touch the count at once. What
// the `Rc` holds is a wasmtime `Store`, which is `Send`, and the engine is the C memory of
// CVODE and the sparse solver, which one thread at a time may use and which a move does not touch. A DDE's
// private history graph is also owned by the engine and moves with it. `Sync` is
// not implied: an instance simulates one request after the other, and a caller which shares one
// between threads puts it behind a lock, as `Instance` of the python bindings does.
unsafe impl Send for NativeInstance {}

impl NativeInstance {
    /// Simulates the model; the result does not depend on the simulations before.
    pub fn simulate(&mut self, req: &SimulationRequest) -> Result<SimulationResult, EngineError> {
        self.store.begin();
        self.engine.simulate(req)
    }

    /// Simulates a branch of a deterministic pre-dose scan.
    pub fn simulate_branch(
        &mut self,
        req: &SimulationRequest,
        batch: &crate::EquilibrationBatch,
    ) -> Result<SimulationResult, EngineError> {
        self.store.begin();
        self.engine.simulate_branch(req, batch)
    }

    /// Simulates a prepared request with one finite value per varying target, in their order.
    ///
    /// The engine resolves the request into a plan of its own the first time this instance
    /// runs it and keeps it for the runs after it, as an instance of `engine.wasm` keeps the
    /// plan of its guest, so a point of a batch transfers only its numbers.
    pub fn simulate_prepared(
        &mut self,
        prepared: &crate::PreparedSimulation,
        values: &[f64],
    ) -> Result<SimulationResult, EngineError> {
        self.simulate_prepared_at(prepared, values, 0)
    }

    /// [`NativeInstance::simulate_prepared`] as the point `point` of a batch, whose draws of
    /// distrib and order of simultaneous events come from the child seed `point` of the seed
    /// of the request (the seed itself for the point 0; see
    /// `sbmlsim_engine::Engine::simulate_prepared_at`).
    pub fn simulate_prepared_at(
        &mut self,
        prepared: &crate::PreparedSimulation,
        values: &[f64],
        point: u64,
    ) -> Result<SimulationResult, EngineError> {
        self.store.begin();
        let plan = self.plan_of(prepared)?;
        let input = &prepared.inner;
        if input.request.settings.replay_rate_rules
            && matches!(input.request.output, sbmlsim_abi::Output::Times(_))
            && let Some(trajectory) = input.replay.get_or_init(|| {
                crate::replay::Trajectory::prepare(self, &input.request, &input.varying)
                    .map(Box::new)
            })
            && let Some(result) = trajectory.evaluate(values)
        {
            return Ok(result);
        }
        self.engine.simulate_prepared_at(&plan, values, point)
    }

    /// Reads the initialized selections of the model, in the order of the description and
    /// without executing its events, the consistent initial conditions of a DAE model and the
    /// history of a model with delays included.
    ///
    /// It is what [`crate::LoadedModel::initial_selections`] reads a model the direct
    /// evaluation of its own does not cover with.
    ///
    /// # Errors
    ///
    /// If the engine cannot initialize the model, e.g. a DAE whose initial conditions do not
    /// converge.
    pub fn initial_selections(&mut self) -> Result<Vec<f64>, EngineError> {
        self.store.begin();
        self.engine.initial_values()
    }

    /// Validates a request in the native engine and gives the handle a batch runs it with.
    ///
    /// The plan of this instance is kept as if the request had been run on it.
    ///
    /// # Errors
    ///
    /// If the engine refuses the request, e.g. the sensitivities of a model with events.
    pub fn prepare(
        &mut self,
        request: &SimulationRequest,
        varying: &[String],
    ) -> Result<crate::PreparedSimulation, EngineError> {
        self.store.begin();
        let plan = self.engine.prepare(request, varying)?;
        let prepared =
            crate::PreparedSimulation::of_native(self.identity.clone(), request, varying)?;
        let (key, owner) = prepared.cache_entry();
        self.prepared.insert(key, CachedPrepared { owner, plan });
        Ok(prepared)
    }

    /// The plan of a prepared request in this engine, resolved once per instance.
    fn plan_of(
        &mut self,
        prepared: &crate::PreparedSimulation,
    ) -> Result<sbmlsim_engine::PreparedRequest, EngineError> {
        if !Arc::ptr_eq(&self.identity, prepared.model()) {
            return Err(EngineError::Request(
                "prepared request belongs to a different loaded model".into(),
            ));
        }
        let (key, owner) = prepared.cache_entry();
        // the plans of the requests which were dropped since the last one go with them
        self.prepared
            .retain(|_, cached| cached.owner.strong_count() > 0);
        if let Some(cached) = self.prepared.get(&key) {
            return Ok(cached.plan.clone());
        }
        let plan = self
            .engine
            .prepare(prepared.request(), prepared.varying())?;
        self.prepared.insert(
            key,
            CachedPrepared {
                owner,
                plan: plan.clone(),
            },
        );
        Ok(plan)
    }

    /// The counters of the integrator of the last simulation.
    pub fn stats(&self) -> SimulationStats {
        self.engine.stats()
    }
}

#[cfg(feature = "wasm-runtime")]
impl Runtime {
    /// Loads a model into the native engine: its `model.wasm` and `mathlib.wasm` in a store of
    /// their own (without the call hook and the limiter of the instances of `engine.wasm`), the
    /// functions of the model behind [`ModelFns`] for `sbmlsim_engine::Engine`.
    pub fn instantiate_native(
        &self,
        model_wasm: &[u8],
        desc: &ModelDescription,
    ) -> anyhow::Result<NativeInstance> {
        let loaded = self.load(model_wasm, desc)?;
        loaded.instantiate_native()
    }
}

impl crate::LoadedModel {
    /// Loads the model into the native engine, which reuses the `model.wasm` this model
    /// compiled, see [`Runtime::instantiate_native`]. Every instance is independent, and the
    /// result of a simulation does not depend on the ones before it.
    pub fn instantiate_native(&self) -> anyhow::Result<NativeInstance> {
        native_instance(self)
    }
}

/// Instantiates `model_wasm` into the native engine, see [`Runtime::instantiate_native`].
fn native_instance(loaded: &crate::LoadedModel) -> anyhow::Result<NativeInstance> {
    let desc = loaded.description();
    let max_memory = loaded.max_memory();
    let NativeModel { model, store } = match &loaded.code {
        crate::ModelCode::Native(code) => NativeModel::of_native(code),
        #[cfg(feature = "wasm-runtime")]
        crate::ModelCode::Wasm(code) => native_model(
            &code.engine,
            &code.mathlib_module,
            &code.model_module,
            loaded,
        )?,
    };
    // an instance of `engine.wasm` is bounded by the memory of its guest, which bounds its
    // result with it; the native engine allocates its result in the memory of the host, so the
    // limit of the instance is given to it as the values a result may hold
    let engine = sbmlsim_engine::Engine::new(model, desc.clone())
        .map_err(|e| anyhow::anyhow!("{e}"))?
        .with_max_output_values(max_memory / size_of::<f64>());
    Ok(NativeInstance {
        equations: match &loaded.code {
            crate::ModelCode::Native(code) => code.equations.clone(),
            #[cfg(feature = "wasm-runtime")]
            crate::ModelCode::Wasm(_) => None,
        },
        engine,
        store,
        identity: loaded.identity().clone(),
        prepared: BTreeMap::new(),
    })
}

/// Callable model functions and the resources kept alive by their owner.
pub(crate) struct NativeModel {
    pub model: Box<dyn ModelFns + Send>,
    pub store: StoreHandle,
}

/// Per-instance backend resources, including the deadline for Wasmtime calls.
pub(crate) struct StoreHandle(StoreKind);

enum StoreKind {
    #[cfg(feature = "wasm-runtime")]
    Wasm(Rc<RefCell<wasm_model::Inner>>, crate::Execution),
    // Keep private library files alive until the instance or stepper releases its model.
    C {
        deadline: Option<Arc<crate::timed_model::Deadline>>,
        _cache: Option<Arc<tempfile::TempDir>>,
    },
}

impl NativeModel {
    pub(crate) fn of_native(code: &crate::native_c::CompiledNative) -> Self {
        let deadline = code.timeout.map(crate::timed_model::Deadline::new);
        let model: Box<dyn ModelFns + Send> = match &deadline {
            Some(deadline) => Box::new(crate::timed_model::TimedModel {
                model: code.model.clone(),
                deadline: deadline.clone(),
            }),
            None => Box::new(code.model.clone()),
        };
        Self {
            model,
            store: StoreHandle(StoreKind::C {
                deadline,
                _cache: code.private_cache.clone(),
            }),
        }
    }
}

impl StoreHandle {
    pub fn begin(&self) {
        match &self.0 {
            #[cfg(feature = "wasm-runtime")]
            StoreKind::Wasm(inner, execution) => execution.begin(&mut inner.borrow_mut().store),
            StoreKind::C { deadline, .. } => {
                if let Some(deadline) = deadline {
                    deadline.begin();
                }
            }
        }
    }

    #[cfg(not(feature = "wasm-runtime"))]
    pub fn memory_bytes(&self) -> usize {
        0
    }

    #[cfg(feature = "wasm-runtime")]
    pub fn memory_bytes(&self) -> usize {
        let StoreKind::Wasm(inner, _) = &self.0 else {
            return 0;
        };
        let inner = inner.borrow();
        inner.memory.data_size(&inner.store)
            + inner
                .mathlib_memory
                .map_or(0, |memory| memory.data_size(&inner.store))
    }

    #[cfg(all(test, feature = "wasm-runtime"))]
    fn inner(&self) -> std::cell::Ref<'_, wasm_model::Inner> {
        let StoreKind::Wasm(inner, _) = &self.0 else {
            panic!("expected Wasmtime store")
        };
        inner.borrow()
    }
}

#[cfg(feature = "wasm-runtime")]
mod wasm_model;
#[cfg(feature = "wasm-runtime")]
pub(crate) use wasm_model::native_model;
