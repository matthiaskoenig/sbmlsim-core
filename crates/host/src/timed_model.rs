//! Optional execution deadline for native model callbacks.
//! Instances without a deadline call the native model directly.
use sbmlsim_abi::ModelSizes;
use sbmlsim_engine::{EngineError, ModelFns};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The timer belongs to one instance, including when a batch owns several workers.
pub(crate) struct Deadline {
    limit: Duration,
    start: Mutex<Instant>,
}

impl Deadline {
    pub fn new(limit: Duration) -> Arc<Self> {
        Arc::new(Self {
            limit,
            start: Mutex::new(Instant::now()),
        })
    }
    pub fn begin(&self) {
        *self.start.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now();
    }
    fn check(&self) -> Result<(), EngineError> {
        if self
            .start
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .elapsed()
            >= self.limit
        {
            return Err(EngineError::Internal(
                "native execution interrupted: wall clock deadline exceeded".into(),
            ));
        }
        Ok(())
    }
}

pub(crate) struct TimedModel {
    pub model: crate::native_c::NativeCode,
    pub deadline: Arc<Deadline>,
}

impl ModelFns for TimedModel {
    fn check_error(&self) -> Result<(), EngineError> {
        self.model.check_error()?;
        self.deadline.check()
    }
    fn roots_independent_of_algebraic(&self) -> bool {
        self.model.roots_independent_of_algebraic()
    }
    fn begin_parameters(&self, p: &[f64]) {
        self.model.begin_parameters(p)
    }
    fn end_parameters(&self) {
        self.model.end_parameters()
    }
    fn parameters_changed(&self) {
        self.model.parameters_changed()
    }
    fn defaults(&self, p: &mut [f64], y: &mut [f64]) {
        self.model.defaults(p, y)
    }
    fn sparse_kernel(&self) -> Option<sbmlsim_csolvers::sparse::Kernel> {
        self.model.sparse_kernel()
    }
    fn init(&self, t: f64, p: &mut [f64], y: &mut [f64], fixed: &[u8]) {
        self.model.init(t, p, y, fixed)
    }
    fn rhs(&self, t: f64, y: &[f64], p: &[f64], ydot: &mut [f64]) {
        self.model.rhs(t, y, p, ydot)
    }
    fn jac(&self, t: f64, y: &[f64], p: &[f64], values: &mut [f64]) {
        self.model.jac(t, y, p, values)
    }
    fn jac_p(&self, at: usize, t: f64, y: &[f64], p: &[f64], values: &mut [f64]) -> bool {
        self.model.jac_p(at, t, y, p, values)
    }
    fn roots(&self, t: f64, y: &[f64], p: &[f64], g: &mut [f64]) {
        self.model.roots(t, y, p, g)
    }
    fn trigger(&self, i: u32, t: f64, y: &[f64], p: &[f64]) -> bool {
        self.model.trigger(i, t, y, p)
    }
    fn priority(&self, i: u32, t: f64, y: &[f64], p: &[f64]) -> f64 {
        self.model.priority(i, t, y, p)
    }
    fn delay(&self, i: u32, t: f64, y: &[f64], p: &[f64]) -> f64 {
        self.model.delay(i, t, y, p)
    }
    fn propensity(&self, j: u32, t: f64, y: &[f64], p: &[f64]) -> f64 {
        self.model.propensity(j, t, y, p)
    }
    fn event_values(&self, i: u32, t: f64, y: &[f64], p: &[f64], out: &mut [f64]) {
        self.model.event_values(i, t, y, p, out)
    }
    fn event_apply(&self, i: u32, t: f64, values: &[f64], y: &mut [f64], p: &mut [f64]) {
        self.model.event_apply(i, t, values, y, p)
    }
    fn selections(&self, t: f64, y: &[f64], p: &[f64], mask: &[u8], out: &mut [f64]) {
        self.model.selections(t, y, p, mask, out)
    }
    fn selection_batch_capacity(&self) -> usize {
        self.model.selection_batch_capacity()
    }
    fn selections_batch(
        &self,
        times: &[f64],
        states: &[f64],
        p: &[f64],
        mask: &[u8],
        out: &mut [f64],
    ) {
        self.model.selections_batch(times, states, p, mask, out)
    }
    fn assign(&self, t: f64, y: &mut [f64], p: &mut [f64]) {
        self.model.assign(t, y, p)
    }
    fn sizes(&self) -> ModelSizes {
        self.model.sizes()
    }
    fn set_history(
        &self,
        data: &[u8],
        updates: &[(usize, usize)],
        address: usize,
    ) -> Result<u32, EngineError> {
        self.model.set_history(data, updates, address)
    }
    fn read_history_status(&self, data: &mut [u8]) -> Result<bool, EngineError> {
        self.model.read_history_status(data)
    }
    fn read_history_queries(&self, offset: usize, out: &mut [f64]) -> Result<bool, EngineError> {
        self.model.read_history_queries(offset, out)
    }
}
