use super::*;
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
    pub(super) fn stepper_model(&self) -> Result<NativeModel, EngineError> {
        let steppers = match &self.code {
            crate::ModelCode::Wasm(code) => &code.steppers,
            crate::ModelCode::Native(code) => return Ok(NativeModel::of_native(code)),
        };
        let (engine, mathlib) = steppers.engine.get()?;
        let module = steppers
            .module
            .get_or_init(|| {
                Module::new(engine, &*steppers.wasm)
                    .map_err(|e| format!("model.wasm does not compile: {e:#}"))
            })
            .as_ref()
            .map_err(|message| EngineError::Internal(message.clone()))?;
        native_model(engine, mathlib, module, self).map_err(instantiation)
    }
}
