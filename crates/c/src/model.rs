//! [`CModel`], the functions of a native model in the C ABI as the [`ModelFns`] of the engine:
//! those of a library of the C target ([`CModel::new`]) or those the JIT compiled
//! (`crate::jit`), which have the same signatures.

use std::os::raw::c_int;
use std::sync::Arc;

use sbmlsim_abi::{ModelDescription, ModelSizes};
use sbmlsim_engine::ModelFns;
use sbmlsim_sparse_lu::{Kernel, RefactorFn, SolveFn};

use crate::emit::{ROOTS_INDEPENDENT, symbol_prefix};
use crate::{CError, Library};

pub(crate) type Defaults = unsafe extern "C" fn(*mut f64, *mut f64);
pub(crate) type ParameterColumn =
    unsafe extern "C" fn(u32, f64, *const f64, *const f64, *mut f64, u32) -> c_int;
pub(crate) type Propensity = unsafe extern "C" fn(u32, f64, *const f64, *const f64) -> f64;
type Sizes = unsafe extern "C" fn(*mut u32);
pub(crate) enum Callback<P, H> {
    Plain(P),
    History(H),
}
macro_rules! callback {
    (($($arg:ty),*) $(-> $ret:ty)?) => {
        Callback<unsafe extern "C" fn($($arg),*) $(-> $ret)?,
                 unsafe extern "C" fn(*mut crate::history::View,$($arg),*) $(-> $ret)?>
    }
}
macro_rules! invoke {
    ($model:expr,$field:ident,$($arg:expr),+ $(,)?) => {
        match $model.functions().$field {
            Callback::Plain(f)=> f($($arg),+),
            Callback::History(f)=>$model.history.as_ref().expect("history model").lock().unwrap().call(|h| f(h,$($arg),+)),
        }
    };
}
pub(crate) struct Functions {
    pub(crate) defaults: Defaults,
    pub(crate) init: callback!((f64, *mut f64, *mut f64, *const u8)),
    pub(crate) rhs: callback!((f64, *const f64, *const f64, *mut f64)),
    pub(crate) jac: callback!((f64, *const f64, *const f64, *mut f64)),
    pub(crate) jac_p: Option<ParameterColumn>,
    pub(crate) roots: callback!((f64, *const f64, *const f64, *mut f64)),
    pub(crate) trigger: callback!((u32,f64,*const f64,*const f64)->c_int),
    pub(crate) priority: callback!((u32,f64,*const f64,*const f64)->f64),
    pub(crate) delay: callback!((u32,f64,*const f64,*const f64)->f64),
    /// The kinetic law of a reaction, which a model carries only with
    /// [`sbmlsim_abi::Stochastic::propensity`] (and no history).
    pub(crate) propensity: Option<Propensity>,
    pub(crate) event_values: callback!((u32, f64, *const f64, *const f64, *mut f64)),
    pub(crate) event_apply: callback!((u32, f64, *const f64, *mut f64, *mut f64)),
    pub(crate) selections: callback!((f64, *const f64, *const f64, *const u8, *mut f64)),
    pub(crate) assign: callback!((f64, *mut f64, *mut f64)),
}

/// The owner of the code of the functions, which lives as long as a clone of the model.
pub(crate) enum Code {
    /// A shared library of the C target.
    Library(Arc<Library>),
    /// The functions the JIT compiled.
    Jit(Arc<crate::jit::Code>),
}

/// The lengths of the vectors the functions read and write.
struct Lengths {
    states: usize,
    parameters: usize,
    /// The parameters and the constants behind them.
    memory: usize,
    selections: usize,
    entries: usize,
    roots: usize,
    assignments: Vec<usize>,
}

struct Inner {
    functions: Functions,
    roots_independent_of_algebraic: bool,
    lengths: Lengths,
    sizes: ModelSizes,
    /// Holds the code of the functions.
    code: Code,
}

/// The model of a [`Library`] of the C of [`crate::generate`]: its functions as the
/// [`ModelFns`] of the engine, one clone per engine (a clone is a reference count).
///
/// Every call checks the lengths of its vectors against the description, so the C never reads
/// or writes outside them.
pub struct CModel {
    inner: Arc<Inner>,
    history: Option<Box<std::sync::Mutex<crate::history::Mirror>>>,
    /// The compiled kernels of the sparse solver of the library, if it has them and they are
    /// not switched off ([`CModel::without_sparse_kernel`]).
    kernel: Option<Kernel>,
}
impl Clone for CModel {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
            history: self.history.as_ref().map(|_| Default::default()),
            kernel: self.kernel,
        }
    }
}

impl std::fmt::Debug for CModel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut d = f.debug_struct("CModel");
        match &self.inner.code {
            Code::Library(library) => d.field("library", &library.path()),
            Code::Jit(_) => d.field("code", &"jit"),
        };
        d.field("sizes", &self.inner.sizes).finish()
    }
}

impl CModel {
    /// The model of the library of the C of the model of `description`: refuses a library
    /// without the functions of the model ([`CError::Load`]) and one whose sizes are not those
    /// of the description ([`CError::Model`]).
    pub fn new(library: Arc<Library>, description: &ModelDescription) -> Result<CModel, CError> {
        let prefix = symbol_prefix(&description.id);
        let name = |function: &str| format!("{prefix}{function}");
        // SAFETY: the types are the signatures the C of `emit.rs` defines for these names, and
        // the functions are only called while `Inner` holds the library.
        let has_history = description.n_delays != 0;
        macro_rules! load {
            ($n:literal) => {
                if has_history {
                    Callback::History(library.symbol(&name(concat!($n, "_history")))?)
                } else {
                    Callback::Plain(library.symbol(&name($n))?)
                }
            };
        }
        let functions = unsafe {
            Functions {
                defaults: library.symbol(&name("defaults"))?,
                init: load!("init"),
                rhs: load!("rhs"),
                jac: load!("jac"),
                jac_p: if description.jacobian_p.is_some() {
                    Some(library.symbol(&name("jac_p_checked"))?)
                } else {
                    None
                },
                roots: load!("roots"),
                trigger: load!("trigger"),
                priority: load!("priority"),
                delay: load!("delay"),
                propensity: if description
                    .stochastic
                    .as_ref()
                    .is_some_and(|s| s.propensity)
                {
                    Some(library.symbol(&name("propensity"))?)
                } else {
                    None
                },
                event_values: load!("event_values"),
                event_apply: load!("event_apply"),
                selections: load!("selections"),
                assign: load!("assign"),
            }
        };
        let (words, event_sizes): (Sizes, Sizes) = unsafe {
            (
                library.symbol(&name("sizes"))?,
                library.symbol(&name("event_sizes"))?,
            )
        };
        let mut w = [0u32; ModelSizes::WORDS];
        // SAFETY: `sizes` writes `ModelSizes::WORDS` words, `event_sizes` one per event (the
        // last word).
        unsafe { words(w.as_mut_ptr()) };
        let mut assignments = vec![0u32; w[ModelSizes::WORDS - 1] as usize];
        unsafe { event_sizes(assignments.as_mut_ptr()) };
        let sizes = ModelSizes::from_words(w, assignments);
        let expected = ModelSizes::of(description);
        if sizes != expected {
            return Err(CError::Model(format!(
                "the library {} is not the one of the model {}: its sizes are {sizes:?}, those \
                 of the description {expected:?}",
                library.path().display(),
                description.id
            )));
        }
        // SAFETY: this optional function has the signature emitted by the C target.
        // Libraries without a certificate retain the normal algebraic projection.
        let roots_independent_of_algebraic = description.n_algebraic > 0
            && description.n_discontinuity_roots > 0
            && description.n_delays == 0
            && unsafe {
                library
                    .symbol::<unsafe extern "C" fn() -> u32>(&name(ROOTS_INDEPENDENT))
                    .is_ok_and(|certified| certified() == description.n_algebraic)
            };
        // SAFETY: the kernels of `lu_kernel.rs` have these signatures, and the library stays
        // loaded with `Inner` as long as a clone of the model hands them out
        let kernel = unsafe {
            let infix = |f: &str| name(&format!("{}{f}", crate::lu_kernel::KERNEL_INFIX));
            match (
                library.symbol::<unsafe extern "C" fn() -> u64>(&infix("fingerprint")),
                library.symbol::<RefactorFn>(&infix("refactor")),
                library.symbol::<SolveFn>(&infix("solve")),
            ) {
                (Ok(fingerprint), Ok(refactor), Ok(solve)) => Some(Kernel {
                    fingerprint: fingerprint(),
                    refactor,
                    solve,
                }),
                _ => None,
            }
        };
        Ok(CModel::assemble(
            functions,
            sizes,
            roots_independent_of_algebraic,
            kernel,
            has_history,
            Code::Library(library),
        ))
    }

    /// The model of `functions`, whose code `code` holds, of the sizes `sizes`.
    pub(crate) fn assemble(
        functions: Functions,
        sizes: ModelSizes,
        roots_independent_of_algebraic: bool,
        kernel: Option<Kernel>,
        has_history: bool,
        code: Code,
    ) -> CModel {
        let lengths = Lengths {
            states: sizes.states as usize,
            parameters: sizes.parameters as usize,
            memory: (sizes.parameters + sizes.constants) as usize,
            selections: sizes.selections as usize,
            entries: sizes.jacobian_entries as usize,
            roots: sizes.roots as usize,
            assignments: sizes.assignments.iter().map(|&n| n as usize).collect(),
        };
        CModel {
            kernel,
            history: has_history.then(Default::default),
            inner: Arc::new(Inner {
                functions,
                roots_independent_of_algebraic,
                lengths,
                sizes,
                code,
            }),
        }
    }

    /// Whether the functions are those of the JIT rather than of a library of the C target.
    pub fn is_jit(&self) -> bool {
        matches!(self.inner.code, Code::Jit(_))
    }

    /// The model without the compiled kernels of the sparse solver, which then runs its
    /// generic code (the same bits, slower).
    pub fn without_sparse_kernel(mut self) -> CModel {
        self.kernel = None;
        self
    }

    /// Whether the library has the compiled kernels of the sparse solver of the model.
    pub fn has_sparse_kernel(&self) -> bool {
        self.kernel.is_some()
    }

    fn functions(&self) -> &Functions {
        &self.inner.functions
    }

    fn lengths(&self) -> &Lengths {
        &self.inner.lengths
    }

    /// Checks `y` and `p` (with the constants) of a function which reads them.
    fn check(&self, y: &[f64], p: &[f64]) {
        let n = self.lengths();
        assert!(
            y.len() >= n.states && p.len() >= n.memory,
            "{}",
            self.shape(y, p)
        );
    }

    fn shape(&self, y: &[f64], p: &[f64]) -> String {
        let n = self.lengths();
        format!(
            "{} states and {} parameters for a model of {} and {} (with the constants)",
            y.len(),
            p.len(),
            n.states,
            n.memory
        )
    }

    /// The number of values of event `i`, 0 for an index which is no event.
    fn assignments(&self, i: u32) -> usize {
        self.lengths()
            .assignments
            .get(i as usize)
            .copied()
            .unwrap_or(0)
    }
}

// SAFETY of the calls below: every function of the library reads and writes the vectors of
// its arguments within the lengths of the sizes of the description, which each call checks
// first; the vectors of one call do not overlap (Rust references), as the `restrict` of the C
// requires; the library is held by `Inner`.
impl ModelFns for CModel {
    fn sparse_kernel(&self) -> Option<Kernel> {
        self.kernel
    }
    fn check_error(&self) -> Result<(), sbmlsim_engine::EngineError> {
        self.history
            .as_ref()
            .map_or(Ok(()), |h| h.lock().unwrap().check())
    }
    fn set_history(
        &self,
        data: &[u8],
        updates: &[(usize, usize)],
        _address: usize,
    ) -> Result<u32, sbmlsim_engine::EngineError> {
        let h = self.history.as_ref().ok_or_else(|| {
            sbmlsim_engine::EngineError::Internal(
                "history supplied to ordinary native model".into(),
            )
        })?;
        h.lock().unwrap().update(
            data,
            updates,
            self.lengths().states + self.lengths().parameters + 1,
        )
    }
    fn read_history_status(&self, data: &mut [u8]) -> Result<bool, sbmlsim_engine::EngineError> {
        self.history
            .as_ref()
            .map_or(Ok(false), |h| h.lock().unwrap().status(data))
    }
    fn read_history_queries(
        &self,
        at: usize,
        out: &mut [f64],
    ) -> Result<bool, sbmlsim_engine::EngineError> {
        self.history
            .as_ref()
            .map_or(Ok(false), |h| h.lock().unwrap().queries(at, out))
    }
    fn roots_independent_of_algebraic(&self) -> bool {
        self.inner.roots_independent_of_algebraic
    }

    fn defaults(&self, p: &mut [f64], y: &mut [f64]) {
        let n = self.lengths();
        assert!(
            y.len() >= n.states && p.len() >= n.parameters,
            "{}",
            self.shape(y, p)
        );
        unsafe { (self.functions().defaults)(p.as_mut_ptr(), y.as_mut_ptr()) }
    }

    fn init(&self, t: f64, p: &mut [f64], y: &mut [f64], fixed: &[u8]) {
        self.check(y, p);
        let n = self.lengths();
        assert!(fixed.len() >= n.parameters + n.states);
        unsafe {
            invoke!(
                self,
                init,
                t,
                p.as_mut_ptr(),
                y.as_mut_ptr(),
                fixed.as_ptr()
            )
        }
    }

    fn rhs(&self, t: f64, y: &[f64], p: &[f64], ydot: &mut [f64]) {
        self.check(y, p);
        assert!(ydot.len() >= self.lengths().states);
        unsafe { invoke!(self, rhs, t, y.as_ptr(), p.as_ptr(), ydot.as_mut_ptr()) }
    }

    fn jac(&self, t: f64, y: &[f64], p: &[f64], values: &mut [f64]) {
        self.check(y, p);
        assert!(values.len() >= self.lengths().entries);
        unsafe { invoke!(self, jac, t, y.as_ptr(), p.as_ptr(), values.as_mut_ptr()) }
    }

    fn jac_p(&self, at: usize, t: f64, y: &[f64], p: &[f64], values: &mut [f64]) -> bool {
        let Some(column) = self.functions().jac_p else {
            return false;
        };
        let (Ok(at), Ok(len)) = (u32::try_from(at), u32::try_from(values.len())) else {
            return false;
        };
        self.check(y, p);
        // SAFETY: the generated function returns false before writing if this
        // buffer does not match the compiled column, even for an inconsistent description.
        unsafe { column(at, t, y.as_ptr(), p.as_ptr(), values.as_mut_ptr(), len) != 0 }
    }

    fn roots(&self, t: f64, y: &[f64], p: &[f64], g: &mut [f64]) {
        self.check(y, p);
        assert!(g.len() >= self.lengths().roots);
        unsafe { invoke!(self, roots, t, y.as_ptr(), p.as_ptr(), g.as_mut_ptr()) }
    }

    fn propensity(&self, j: u32, t: f64, y: &[f64], p: &[f64]) -> f64 {
        let Some(propensity) = self.functions().propensity else {
            return f64::NAN;
        };
        self.check(y, p);
        // SAFETY: as the calls above; an index which is no reaction gives 0 and reads nothing.
        unsafe { propensity(j, t, y.as_ptr(), p.as_ptr()) }
    }

    fn trigger(&self, i: u32, t: f64, y: &[f64], p: &[f64]) -> bool {
        self.check(y, p);
        unsafe { invoke!(self, trigger, i, t, y.as_ptr(), p.as_ptr()) != 0 }
    }

    fn priority(&self, i: u32, t: f64, y: &[f64], p: &[f64]) -> f64 {
        self.check(y, p);
        unsafe { invoke!(self, priority, i, t, y.as_ptr(), p.as_ptr()) }
    }

    fn delay(&self, i: u32, t: f64, y: &[f64], p: &[f64]) -> f64 {
        self.check(y, p);
        unsafe { invoke!(self, delay, i, t, y.as_ptr(), p.as_ptr()) }
    }

    fn event_values(&self, i: u32, t: f64, y: &[f64], p: &[f64], out: &mut [f64]) {
        self.check(y, p);
        assert!(out.len() >= self.assignments(i));
        unsafe {
            invoke!(
                self,
                event_values,
                i,
                t,
                y.as_ptr(),
                p.as_ptr(),
                out.as_mut_ptr()
            )
        }
    }

    fn event_apply(&self, i: u32, t: f64, values: &[f64], y: &mut [f64], p: &mut [f64]) {
        self.check(y, p);
        assert!(values.len() >= self.assignments(i));
        unsafe {
            invoke!(
                self,
                event_apply,
                i,
                t,
                values.as_ptr(),
                y.as_mut_ptr(),
                p.as_mut_ptr()
            )
        }
    }

    fn selections(&self, t: f64, y: &[f64], p: &[f64], mask: &[u8], out: &mut [f64]) {
        self.check(y, p);
        let n = self.lengths().selections;
        assert!(mask.len() >= n && out.len() >= n);
        if let Code::Jit(code) = &self.inner.code {
            code.copy_selections(y, p, mask, out);
        }
        unsafe {
            invoke!(
                self,
                selections,
                t,
                y.as_ptr(),
                p.as_ptr(),
                mask.as_ptr(),
                out.as_mut_ptr(),
            )
        }
    }

    fn assign(&self, t: f64, y: &mut [f64], p: &mut [f64]) {
        self.check(y, p);
        unsafe { invoke!(self, assign, t, y.as_mut_ptr(), p.as_mut_ptr()) }
    }

    fn sizes(&self) -> ModelSizes {
        self.inner.sizes.clone()
    }
}
