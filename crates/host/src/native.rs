//! The native engine runs host-compiled Rust and SUNDIALS. A model loaded by
//! [`crate::Runtime`] uses Wasmtime for its model functions and math library.
//! Calls copy states and results across the Wasmtime store. Parameters remain
//! resident during scoped solver calls and synchronize after parameter changes.
//! A model loaded by [`crate::NativeCRuntime`] uses native function pointers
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

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::{Arc, Weak};

use anyhow::Context;
use sbmlsim_abi::{
    self as abi, ModelDescription, ModelSizes, SimulationRequest, SimulationResult, SimulationStats,
};
use sbmlsim_engine::{EngineError, ModelFns};
use wasmtime::{Memory, MemoryType, Store, TypedFunc};

use crate::{MAX_MEMORY_BYTES, MemoryLimit, Runtime, linker_without_wasi, wasm_address};

/// A model loaded into the native engine ([`Runtime::instantiate_native`],
/// [`crate::LoadedModel::instantiate_native`]).
pub struct NativeInstance {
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
// CVODE and KLU, which one thread at a time may use and which a move does not touch. A DDE's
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
        let plan = self.plan_of(prepared)?;
        self.store.begin();
        self.engine.simulate_prepared(&plan, values)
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
        crate::ModelCode::C(code) => NativeModel::of_c(code),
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
    Wasm(Rc<RefCell<Inner>>, crate::Execution),
    // Keep private library files alive until the instance or stepper releases its model.
    C {
        _cache: Option<Arc<tempfile::TempDir>>,
    },
}

impl NativeModel {
    pub(crate) fn of_c(code: &crate::native_c::CompiledC) -> Self {
        Self {
            model: Box::new(code.model.clone()),
            store: StoreHandle(StoreKind::C {
                _cache: code.private_cache.clone(),
            }),
        }
    }
}

impl StoreHandle {
    pub fn begin(&self) {
        if let StoreKind::Wasm(inner, execution) = &self.0 {
            execution.begin(&mut inner.borrow_mut().store);
        }
    }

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

    #[cfg(test)]
    fn inner(&self) -> std::cell::Ref<'_, Inner> {
        let StoreKind::Wasm(inner, _) = &self.0 else {
            panic!("expected Wasmtime store")
        };
        inner.borrow()
    }
}

/// Instantiates `model_wasm` and `mathlib.wasm` in a store of their own (without the call hook
/// and the limiter of the instances of `engine.wasm`), the functions of the model behind
/// [`ModelFns`].
///
/// The model and the handle of the store share the store (an `Rc`): their owner keeps both and
/// moves them together, which is what makes the model `Send` (see the safety comment of
/// `WasmModel`).
pub(crate) fn native_model(
    wasmtime_engine: &wasmtime::Engine,
    mathlib_module: &wasmtime::Module,
    module: &wasmtime::Module,
    loaded: &crate::LoadedModel,
) -> anyhow::Result<NativeModel> {
    let desc = loaded.description();
    let max_memory = loaded.max_memory();
    let code = loaded.wasm_code()?;
    let execution = &code.execution;
    let mut store = Store::new(
        wasmtime_engine,
        MemoryLimit {
            max_bytes: max_memory,
            grows: 0,
        },
    );
    store.limiter(|limit| limit);
    execution.begin(&mut store);
    let layout = Layout::of(desc);
    anyhow::ensure!(
        layout.end <= max_memory && layout.end <= MAX_MEMORY_BYTES,
        "the model vectors do not fit into the runtime memory limit"
    );
    let pages = layout.end.div_ceil(PAGE) as u64;
    let memory = Memory::new(&mut store, MemoryType::new(pages as u32, None))?;
    let mut linker = linker_without_wasi(wasmtime_engine);
    linker.define(&store, "env", "memory", memory)?;
    let math = linker.instantiate(&mut store, mathlib_module)?;
    let mathlib_memory = math.get_memory(&mut store, "memory");
    linker.instance(&mut store, "math", math)?;
    let instance = linker
        .instantiate(&mut store, module)
        .map_err(anyhow::Error::from)
        .context("model.wasm does not instantiate")?;
    let mut get = |name: &str| {
        instance
            .get_func(&mut store, name)
            .with_context(|| format!("model.wasm does not export {name}"))
    };
    let (defaults, init, rhs, jac, roots) = (
        get(abi::DEFAULTS)?,
        get(abi::INIT)?,
        get(abi::RHS)?,
        get(abi::JAC)?,
        get(abi::ROOTS)?,
    );
    let (trigger, priority, delay, event_values, event_apply) = (
        get(abi::TRIGGER)?,
        get(abi::PRIORITY)?,
        get(abi::DELAY)?,
        get(abi::EVENT_VALUES)?,
        get(abi::EVENT_APPLY)?,
    );
    let (selections, assign, sizes, event_sizes) = (
        get(abi::SELECTIONS)?,
        get(abi::ASSIGN)?,
        get(abi::SIZES)?,
        get(abi::EVENT_SIZES)?,
    );
    // the only export of the contract a model may leave out, which the description says
    let jac_p = get(abi::JAC_P).ok();
    anyhow::ensure!(
        jac_p.is_some() || desc.jacobian_p.is_none(),
        "model.wasm does not export {} of the Jacobian in the parameters of its description",
        abi::JAC_P
    );
    let selections_batch = instance
        .get_typed_func(&mut store, abi::SELECTIONS_BATCH)
        .ok();
    // Only use spare room in the existing linear memory. A module which fits
    // under a tight memory limit remains usable through scalar readout.
    let row_bytes = 8 * (1 + desc.states.len() + desc.selections.len());
    let batch_capacity =
        if code.capabilities.batch_readout && selections_batch.is_some() && desc.n_delays == 0 {
            ((memory.data_size(&store) - layout.end) / row_bytes).min(32)
        } else {
            0
        };
    let functions = Functions {
        selections_batch,
        batch_capacity,
        defaults: defaults.typed(&store)?,
        init: init.typed(&store)?,
        rhs: rhs.typed(&store)?,
        jac: jac.typed(&store)?,
        roots: roots.typed(&store)?,
        trigger: trigger.typed(&store)?,
        priority: priority.typed(&store)?,
        delay: delay.typed(&store)?,
        event_values: event_values.typed(&store)?,
        event_apply: event_apply.typed(&store)?,
        selections: selections.typed(&store)?,
        assign: assign.typed(&store)?,
        jac_p: match jac_p {
            Some(jac_p) => Some(jac_p.typed(&store)?),
            None => None,
        },
        sizes: sizes.typed(&store)?,
        event_sizes: event_sizes.typed(&store)?,
    };
    let inner = Rc::new(RefCell::new(Inner {
        store,
        memory,
        mathlib_memory,
        parameter_scopes: Vec::new(),
        parameters: None,
        #[cfg(test)]
        parameter_copies: 0,
    }));
    // Small parameter copies can cost less than residency tracking. Specialize the
    // bridge so their callback path contains no cache checks or cache writes. Delay
    // wrappers do not promise stable parameter buffers, so retain their direct copies.
    let model: Box<dyn ModelFns + Send> = if desc.n_delays == 0 && layout.out - layout.p >= 4096 {
        Box::new(WasmModel::<true>::new(
            inner.clone(),
            functions,
            layout,
            desc.events.len(),
            code.capabilities.independent_roots,
        ))
    } else {
        Box::new(WasmModel::<false>::new(
            inner.clone(),
            functions,
            layout,
            desc.events.len(),
            code.capabilities.independent_roots,
        ))
    };
    Ok(NativeModel {
        model,
        store: StoreHandle(StoreKind::Wasm(inner, execution.clone())),
    })
}

/// The bytes of a page of wasm.
const PAGE: usize = 65536;

/// The typed exports of a model.
/// A function of the contract of the form `f(index, t, y, p, out)`.
type Indexed = TypedFunc<(i32, f64, i32, i32, i32), ()>;

type BatchSelections = TypedFunc<(i32, i32, i32, i32, i32, i32), ()>;
struct Functions {
    selections_batch: Option<BatchSelections>,
    batch_capacity: usize,
    defaults: TypedFunc<(i32, i32), ()>,
    init: TypedFunc<(f64, i32, i32, i32), ()>,
    rhs: TypedFunc<(f64, i32, i32, i32), ()>,
    jac: TypedFunc<(f64, i32, i32, i32), ()>,
    /// `model_jac_p`, which a model carries only with a pattern in its description.
    jac_p: Option<Indexed>,
    roots: TypedFunc<(f64, i32, i32, i32), ()>,
    trigger: TypedFunc<(i32, f64, i32, i32), i32>,
    priority: TypedFunc<(i32, f64, i32, i32), f64>,
    delay: TypedFunc<(i32, f64, i32, i32), f64>,
    event_values: TypedFunc<(i32, f64, i32, i32, i32), ()>,
    event_apply: TypedFunc<(i32, f64, i32, i32, i32), ()>,
    selections: TypedFunc<(f64, i32, i32, i32, i32), ()>,
    assign: TypedFunc<(f64, i32, i32), ()>,
    sizes: TypedFunc<i32, ()>,
    event_sizes: TypedFunc<i32, ()>,
}

/// Where the vectors the engine lends live in the memory of the model: every region aligned to
/// 8 and as long as the description says the vector is.
#[derive(Debug, Clone, Copy)]
struct Layout {
    y: usize,
    p: usize,
    out: usize,
    values: usize,
    bytes: usize,
    end: usize,
}

impl Layout {
    fn of(desc: &ModelDescription) -> Layout {
        let sizes = ModelSizes::of(desc);
        let n = sizes.states as usize;
        let np = sizes.parameters as usize + sizes.constants as usize;
        let assignments = sizes.assignments.iter().copied().max().unwrap_or(0) as usize;
        // the outputs: ydot, the Jacobian, the root functions, the selections, the event values
        // and the words of the sizes (as many as the events, at least the words); a column of
        // the Jacobian in the parameters holds at most one entry per state, so `n` covers it
        let out = [
            n,
            sizes.jacobian_entries as usize,
            sizes.roots as usize,
            sizes.selections as usize,
            assignments,
            ModelSizes::WORDS.max(sizes.events as usize),
        ]
        .into_iter()
        .max()
        .unwrap_or(0);
        // bytes: `fixed` (a byte per entity) or the mask (a byte per selection)
        let bytes =
            (sizes.parameters as usize + sizes.states as usize).max(sizes.selections as usize);
        let y = 0;
        let p = y + 8 * n;
        let out_at = p + 8 * np;
        let values = out_at + 8 * out;
        let bytes_at = values + 8 * assignments;
        Layout {
            y,
            p,
            out: out_at,
            values,
            bytes: bytes_at,
            end: (bytes_at + bytes).next_multiple_of(8).max(8),
        }
    }
}

/// The store of the model and its memory.
struct Inner {
    store: Store<MemoryLimit>,
    memory: Memory,
    /// The memory of mathlib, its stack and data.
    mathlib_memory: Option<Memory>,
    /// Host buffers are identified only while the corresponding solver scope is live.
    parameter_scopes: Vec<(usize, usize)>,
    parameters: Option<(usize, usize)>,
    #[cfg(test)]
    parameter_copies: usize,
}

impl Inner {
    fn put(&mut self, at: usize, v: &[f64]) {
        let data = &mut self.memory.data_mut(&mut self.store)[at..at + 8 * v.len()];
        for (chunk, x) in data.as_chunks_mut::<8>().0.iter_mut().zip(v) {
            *chunk = x.to_le_bytes();
        }
    }

    fn get(&mut self, at: usize, v: &mut [f64]) {
        let data = &self.memory.data(&self.store)[at..at + 8 * v.len()];
        for (chunk, x) in data.as_chunks::<8>().0.iter().zip(v) {
            *x = f64::from_le_bytes(*chunk);
        }
    }

    fn put_bytes(&mut self, at: usize, v: &[u8]) {
        self.memory.data_mut(&mut self.store)[at..at + v.len()].copy_from_slice(v);
    }

    fn get_words(&mut self, at: usize, v: &mut [u32]) {
        let data = &self.memory.data(&self.store)[at..at + 4 * v.len()];
        for (chunk, x) in data.as_chunks::<4>().0.iter().zip(v) {
            *x = u32::from_le_bytes(*chunk);
        }
    }
}

/// A model of `model/2` in wasmtime behind [`ModelFns`]. The first trap is recorded and
/// returned by the engine as an internal error, without unwinding across the C ABI.
struct WasmModel<const CACHE_PARAMETERS: bool> {
    inner: Rc<RefCell<Inner>>,
    functions: Functions,
    layout: Layout,
    events: usize,
    roots_independent_of_algebraic: bool,
    error: RefCell<Option<String>>,
}

// SAFETY: a model shares its store (the `Rc` of `inner`) with the one `StoreHandle` which
// `native_model` makes with it and hands out together with it, as one `NativeModel`, and nothing
// clones the `Rc` afterwards. Its owner (`NativeInstance`, `NativeStepper`) keeps both and moves
// them together, so every handle of the count moves to the other thread at once and no two
// threads touch the count or the `RefCell`s at once. What the `Rc` holds is a wasmtime `Store`,
// which is `Send`. `Sync` is not implied: the model is used by one thread at a time.
unsafe impl<const CACHE_PARAMETERS: bool> Send for WasmModel<CACHE_PARAMETERS> {}

/// An offset as the `i32` of a pointer of wasm, which the model reads unsigned.
fn ptr(at: usize) -> i32 {
    wasm_address(at).expect("the vectors of a model lie in a memory of at most 4 GiB")
}

impl<const CACHE_PARAMETERS: bool> WasmModel<CACHE_PARAMETERS> {
    fn new(
        inner: Rc<RefCell<Inner>>,
        functions: Functions,
        layout: Layout,
        events: usize,
        roots_independent_of_algebraic: bool,
    ) -> Self {
        Self {
            inner,
            functions,
            layout,
            events,
            roots_independent_of_algebraic,
            error: RefCell::new(None),
        }
    }

    /// The store after synchronizing state and, when needed, parameters.
    fn enter(&self, y: &[f64], p: &[f64]) -> (std::cell::RefMut<'_, Inner>, Layout) {
        let mut inner = self.inner.borrow_mut();
        let l = self.layout;
        inner.put(l.y, y);
        if !CACHE_PARAMETERS {
            inner.put(l.p, p);
            #[cfg(test)]
            {
                inner.parameter_copies += 1;
            }
            return (inner, l);
        }
        let key = (p.as_ptr() as usize, p.len());
        let scoped = inner.parameter_scopes.contains(&key);
        if !scoped || inner.parameters != Some(key) {
            inner.put(l.p, p);
            #[cfg(test)]
            {
                inner.parameter_copies += 1;
            }
            inner.parameters = scoped.then_some(key);
        }
        (inner, l)
    }

    /// Mutable model calls must observe edits made directly to their input arrays.
    /// Their output is copied back to the same host buffer before it can be reused.
    fn enter_mutating(&self, y: &[f64], p: &[f64]) -> (std::cell::RefMut<'_, Inner>, Layout) {
        if CACHE_PARAMETERS {
            self.inner.borrow_mut().parameters = None;
        }
        self.enter(y, p)
    }
}

/// The result of a call of the model, which traps only for a defect of the model.
impl<const CACHE_PARAMETERS: bool> WasmModel<CACHE_PARAMETERS> {
    fn ok<T: Default>(&self, result: wasmtime::Result<T>) -> T {
        match result {
            Ok(value) => value,
            Err(error) => {
                self.error
                    .borrow_mut()
                    .get_or_insert_with(|| format!("the model trapped: {error:#}"));
                T::default()
            }
        }
    }
}

impl<const CACHE_PARAMETERS: bool> ModelFns for WasmModel<CACHE_PARAMETERS> {
    fn roots_independent_of_algebraic(&self) -> bool {
        self.roots_independent_of_algebraic
    }

    fn begin_parameters(&self, p: &[f64]) {
        if !CACHE_PARAMETERS {
            return;
        }
        self.inner
            .borrow_mut()
            .parameter_scopes
            .push((p.as_ptr() as usize, p.len()));
    }

    fn end_parameters(&self) {
        if !CACHE_PARAMETERS {
            return;
        }
        let mut inner = self.inner.borrow_mut();
        inner.parameter_scopes.pop();
        // A nested projection may have synchronized a different buffer. Force the next
        // caller to establish residency again rather than relying on its address alone.
        inner.parameters = None;
    }

    fn parameters_changed(&self) {
        if !CACHE_PARAMETERS {
            return;
        }
        self.inner.borrow_mut().parameters = None;
    }

    fn set_history(
        &self,
        data: &[u8],
        updates: &[(usize, usize)],
        _address: usize,
    ) -> Result<u32, EngineError> {
        let header = abi::history::HEADER_BYTES as usize;
        let at = self.layout.end;
        let end = at
            .checked_add(data.len())
            .filter(|end| *end <= MAX_MEMORY_BYTES)
            .ok_or_else(|| {
                EngineError::Internal("model history exceeds the wasm address limit".into())
            })?;
        if data.len() < header
            || updates
                .iter()
                .any(|&(offset, len)| offset.checked_add(len).is_none_or(|end| end > data.len()))
        {
            return Err(EngineError::Internal("invalid model history update".into()));
        }

        // Fixed vectors occupy [0, at). A wasm offset remains valid across memory growth.
        let mut inner = self.inner.borrow_mut();
        let Inner { store, memory, .. } = &mut *inner;
        let pages = end.div_ceil(PAGE) as u64;
        let allocated = memory.size(&*store);
        if pages > allocated {
            memory.grow(&mut *store, pages - allocated).map_err(|e| {
                EngineError::Internal(format!(
                    "cannot allocate model history in guest memory: {e}"
                ))
            })?;
        }
        let arena = &mut memory.data_mut(store)[at..end];
        arena[..header].copy_from_slice(&data[..header]);
        for &(offset, len) in updates {
            let range = offset..offset + len;
            arena[range.clone()].copy_from_slice(&data[range]);
        }
        Ok(at as u32)
    }

    fn read_history_status(&self, data: &mut [u8]) -> Result<bool, EngineError> {
        let header = abi::history::HEADER_BYTES as usize;
        let inner = self.inner.borrow();
        let guest = inner.memory.data(&inner.store);
        let at = self.layout.end;
        let header = guest
            .get(at..at + header)
            .zip(data.get_mut(..header))
            .ok_or_else(|| EngineError::Internal("invalid model history header".into()))?;
        let (source, destination) = header;
        for (offset, len) in [
            (abi::history::STATUS, 4),
            (abi::history::MAX_QUERY, 8),
            (abi::history::MIN_LAG, 8),
        ] {
            let range = offset as usize..offset as usize + len;
            destination[range.clone()].copy_from_slice(&source[range]);
        }
        Ok(true)
    }

    fn read_history_queries(&self, offset: usize, out: &mut [f64]) -> Result<bool, EngineError> {
        let inner = self.inner.borrow();
        let at = self
            .layout
            .end
            .checked_add(offset)
            .ok_or_else(|| EngineError::Internal("invalid history query offset".into()))?;
        let bytes = inner
            .memory
            .data(&inner.store)
            .get(at..at + out.len() * 8)
            .ok_or_else(|| EngineError::Internal("invalid history query buffer".into()))?;
        for (value, bytes) in out.iter_mut().zip(bytes.as_chunks::<8>().0) {
            *value = f64::from_le_bytes(*bytes);
        }
        Ok(true)
    }

    fn check_error(&self) -> Result<(), EngineError> {
        match &*self.error.borrow() {
            Some(error) => Err(EngineError::Internal(error.clone())),
            None => Ok(()),
        }
    }

    fn defaults(&self, p: &mut [f64], y: &mut [f64]) {
        let (mut m, l) = self.enter_mutating(y, p);
        self.ok(self
            .functions
            .defaults
            .call(&mut m.store, (ptr(l.p), ptr(l.y))));
        m.get(l.p, p);
        m.get(l.y, y);
    }
    fn init(&self, t: f64, p: &mut [f64], y: &mut [f64], fixed: &[u8]) {
        let (mut m, l) = self.enter_mutating(y, p);
        m.put_bytes(l.bytes, fixed);
        let args = (t, ptr(l.p), ptr(l.y), ptr(l.bytes));
        self.ok(self.functions.init.call(&mut m.store, args));
        m.get(l.p, p);
        m.get(l.y, y);
    }
    fn rhs(&self, t: f64, y: &[f64], p: &[f64], ydot: &mut [f64]) {
        let (mut m, l) = self.enter(y, p);
        let args = (t, ptr(l.y), ptr(l.p), ptr(l.out));
        self.ok(self.functions.rhs.call(&mut m.store, args));
        m.get(l.out, ydot);
    }
    fn jac(&self, t: f64, y: &[f64], p: &[f64], values: &mut [f64]) {
        let (mut m, l) = self.enter(y, p);
        let args = (t, ptr(l.y), ptr(l.p), ptr(l.out));
        self.ok(self.functions.jac.call(&mut m.store, args));
        m.get(l.out, values);
    }
    fn jac_p(&self, at: usize, t: f64, y: &[f64], p: &[f64], values: &mut [f64]) -> bool {
        let Some(jac_p) = self.functions.jac_p.as_ref() else {
            return false;
        };
        let (mut m, l) = self.enter(y, p);
        let args = (at as i32, t, ptr(l.y), ptr(l.p), ptr(l.out));
        self.ok(jac_p.call(&mut m.store, args));
        m.get(l.out, values);
        true
    }
    fn roots(&self, t: f64, y: &[f64], p: &[f64], g: &mut [f64]) {
        let (mut m, l) = self.enter(y, p);
        let args = (t, ptr(l.y), ptr(l.p), ptr(l.out));
        self.ok(self.functions.roots.call(&mut m.store, args));
        m.get(l.out, g);
    }
    fn trigger(&self, i: u32, t: f64, y: &[f64], p: &[f64]) -> bool {
        let (mut m, l) = self.enter(y, p);
        let args = (i as i32, t, ptr(l.y), ptr(l.p));
        self.ok(self.functions.trigger.call(&mut m.store, args)) != 0
    }
    fn priority(&self, i: u32, t: f64, y: &[f64], p: &[f64]) -> f64 {
        let (mut m, l) = self.enter(y, p);
        let args = (i as i32, t, ptr(l.y), ptr(l.p));
        self.ok(self.functions.priority.call(&mut m.store, args))
    }
    fn delay(&self, i: u32, t: f64, y: &[f64], p: &[f64]) -> f64 {
        let (mut m, l) = self.enter(y, p);
        let args = (i as i32, t, ptr(l.y), ptr(l.p));
        self.ok(self.functions.delay.call(&mut m.store, args))
    }
    fn event_values(&self, i: u32, t: f64, y: &[f64], p: &[f64], out: &mut [f64]) {
        let (mut m, l) = self.enter(y, p);
        let args = (i as i32, t, ptr(l.y), ptr(l.p), ptr(l.out));
        self.ok(self.functions.event_values.call(&mut m.store, args));
        m.get(l.out, out);
    }
    fn event_apply(&self, i: u32, t: f64, values: &[f64], y: &mut [f64], p: &mut [f64]) {
        let (mut m, l) = self.enter_mutating(y, p);
        m.put(l.values, values);
        let args = (i as i32, t, ptr(l.values), ptr(l.y), ptr(l.p));
        self.ok(self.functions.event_apply.call(&mut m.store, args));
        m.get(l.y, y);
        m.get(l.p, p);
    }
    fn selections(&self, t: f64, y: &[f64], p: &[f64], mask: &[u8], out: &mut [f64]) {
        let (mut m, l) = self.enter(y, p);
        m.put_bytes(l.bytes, mask);
        let args = (t, ptr(l.y), ptr(l.p), ptr(l.bytes), ptr(l.out));
        self.ok(self.functions.selections.call(&mut m.store, args));
        m.get(l.out, out);
    }
    fn selection_batch_capacity(&self) -> usize {
        self.functions.batch_capacity
    }
    fn selections_batch(
        &self,
        times: &[f64],
        states: &[f64],
        p: &[f64],
        mask: &[u8],
        out: &mut [f64],
    ) {
        let (mut m, l) = self.enter(&[], p);
        let ts = l.end;
        let ys = ts + times.len() * 8;
        let result = ys + states.len() * 8;
        m.put(ts, times);
        m.put(ys, states);
        m.put_bytes(l.bytes, mask);
        self.ok(self
            .functions
            .selections_batch
            .as_ref()
            .expect("batch capacity")
            .call(
                &mut m.store,
                (
                    times.len() as i32,
                    ptr(ts),
                    ptr(ys),
                    ptr(l.p),
                    ptr(l.bytes),
                    ptr(result),
                ),
            ));
        m.get(result, out);
    }
    fn assign(&self, t: f64, y: &mut [f64], p: &mut [f64]) {
        let (mut m, l) = self.enter_mutating(y, p);
        self.ok(self
            .functions
            .assign
            .call(&mut m.store, (t, ptr(l.y), ptr(l.p))));
        m.get(l.y, y);
        m.get(l.p, p);
    }
    fn sizes(&self) -> ModelSizes {
        let mut m = self.inner.borrow_mut();
        let l = self.layout;
        self.ok(self.functions.sizes.call(&mut m.store, ptr(l.out)));
        let mut words = [0u32; ModelSizes::WORDS];
        m.get_words(l.out, &mut words);
        // the counts of assignments only for the events of the description, whose room the
        // layout has
        let events = words[ModelSizes::WORDS - 1] as usize;
        let assignments = if events == self.events {
            self.ok(self.functions.event_sizes.call(&mut m.store, ptr(l.out)));
            let mut assignments = vec![0u32; events];
            m.get_words(l.out, &mut assignments);
            assignments
        } else {
            Vec::new()
        };
        ModelSizes::from_words(words, assignments)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layout_keeps_the_vectors_apart() {
        let desc = sbmlsim_engine::model::Decay { k: 0.5 }.description();
        let l = Layout::of(&desc);
        assert!(l.y < l.p && l.p < l.out && l.out <= l.values && l.values <= l.bytes);
        assert!(l.end.is_multiple_of(8) && l.end > l.bytes);
    }

    #[test]
    fn large_parameter_buffers_are_reused_and_refreshed_between_runs() {
        let padding: String = (0..600)
            .map(|i| format!(r#"<parameter id="padding{i}" value="0" constant="true"/>"#))
            .collect();
        let document = format!(
            r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="decay">
<listOfCompartments><compartment id="C" size="1" constant="true"/></listOfCompartments>
<listOfSpecies><species id="y" compartment="C" initialAmount="1" hasOnlySubstanceUnits="true" boundaryCondition="false" constant="false"/></listOfSpecies>
<listOfParameters><parameter id="k" value="0.5" constant="true"/>{padding}</listOfParameters>
<listOfRules><rateRule variable="y"><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><times/><cn>-1</cn><ci>k</ci><ci>y</ci></apply></math></rateRule></listOfRules>
</model></sbml>"#
        );
        let model = sbmlsim_compiler::compile(
            &document,
            &sbmlsim_compiler::CompileOptions {
                parameter_jacobian: false,
                ..Default::default()
            },
        )
        .unwrap();
        let runtime = Runtime::embedded().unwrap();
        let mut instance = runtime
            .instantiate_native(&model.wasm, &model.description)
            .unwrap();
        let mut request = SimulationRequest {
            contract: abi::SIMULATION_CONTRACT.into(),
            start: 0.0,
            end: 10.0,
            output: abi::Output::Uniform { steps: 1 },
            preinit: vec![],
            changes: vec![],
            steady_state: None,
            steady_state_after: None,
            before_events: false,
            selections: vec!["y".into()],
            settings: abi::IntegratorSettings {
                relative_tolerance: 1e-10,
                ..abi::IntegratorSettings::default()
            },
            seed: 0,
            sensitivities: vec![],
            local_errors: false,
            root_guard: None,
        };
        let before = instance.store.inner().parameter_copies;
        instance.simulate(&request).unwrap();
        let copies = instance.store.inner().parameter_copies - before;
        assert!(copies as u64 * 2 < instance.stats().rhs_evals);

        // A batch entered inside an existing solver scope must preserve the
        // parameter buffer already installed by the preceding scalar call.
        let loaded = runtime.load(&model.wasm, &model.description).unwrap();
        let code = loaded.wasm_code().unwrap();
        let bridge = native_model(
            &code.engine,
            &code.mathlib_module,
            &code.model_module,
            &loaded,
        )
        .unwrap();
        assert!(bridge.model.selection_batch_capacity() >= 2);
        let p = vec![1.0; model.description.parameters.len()];
        let mask = vec![1; model.description.selections.len()];
        let mut out = vec![0.0; 2 * mask.len()];
        bridge.model.begin_parameters(&p);
        bridge
            .model
            .selections(1.0, &[2.0], &p, &mask, &mut out[..mask.len()]);
        let before = bridge.store.inner().parameter_copies;
        bridge
            .model
            .selections_batch(&[1.0, 2.0], &[2.0, 3.0], &p, &mask, &mut out);
        bridge
            .model
            .selections(2.0, &[3.0], &p, &mask, &mut out[..mask.len()]);
        bridge.model.check_error().unwrap();
        assert_eq!(before, bridge.store.inner().parameter_copies);
        bridge.model.end_parameters();

        request.output = abi::Output::Uniform { steps: 128 };
        let first = instance.simulate(&request).unwrap();
        let mut scalar_wasm = model.wasm.clone();
        let name = abi::SELECTIONS_BATCH.as_bytes();
        let offset = scalar_wasm
            .windows(name.len())
            .position(|v| v == name)
            .unwrap();
        scalar_wasm[offset] = b'x';
        let mut scalar = runtime
            .instantiate_native(&scalar_wasm, &model.description)
            .unwrap();
        let scalar_first = scalar.simulate(&request).unwrap();
        assert!(
            first
                .values
                .iter()
                .zip(&scalar_first.values)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
        assert_eq!(instance.stats(), scalar.stats());
        assert!(instance.store.inner().parameter_scopes.is_empty());
        let end_value = |result: &SimulationResult| *result.values.last().unwrap();
        assert!((end_value(&first) - (-5.0f64).exp()).abs() < 1e-9);

        request.preinit = vec![("k".into(), 1.0)];
        let changed = instance.simulate(&request).unwrap();
        assert!((end_value(&changed) - (-10.0f64).exp()).abs() < 1e-9);
        // A scheduled update uses scalar readout. Neither the previous batch's
        // scratch state nor its scoped parameter identity may affect this run.
        request.changes.push(abi::Change {
            time: 4.0,
            values: vec![("k".into(), 0.25)],
            increments: vec![],
            forms: vec![],
        });
        let scheduled = instance.simulate(&request).unwrap();
        let expected = scalar.simulate(&request).unwrap();
        assert!(
            scheduled
                .values
                .iter()
                .zip(&expected.values)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
        assert_eq!(instance.stats(), scalar.stats());
        assert!((end_value(&scheduled) - (-5.5f64).exp()).abs() < 1e-9);
        request.changes.clear();
        request.preinit.clear();
        let repeated = instance.simulate(&request).unwrap();
        assert!(
            first
                .values
                .iter()
                .zip(&repeated.values)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );

        // Numerical parameter derivatives perturb and restore the same scoped buffer.
        request.sensitivities = vec!["k".into()];
        let sensitive = instance.simulate(&request).unwrap();
        assert!(instance.stats().sensitivity_model_rhs_evals > 0);
        let derivative = *sensitive.sensitivities.unwrap().values.last().unwrap();
        assert!((derivative + 10.0 * (-5.0f64).exp()).abs() < 1e-6);
        request.sensitivities.clear();
        let restored = instance.simulate(&request).unwrap();
        assert!(
            first
                .values
                .iter()
                .zip(&restored.values)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
    }
}
