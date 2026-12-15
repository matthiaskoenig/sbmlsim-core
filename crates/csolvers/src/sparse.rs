//! The sparse direct linear solver of CVODES and IDA: a `SUNLinearSolver` (the object of
//! `csrc/sunlinsol_sparse.c`) over the factorization of `sbmlsim-sparse-lu`, with its
//! fill-reducing ordering AMD (`sbmlsim_sparse_lu::Amd`, a port of AMD of SuiteSparse) for every
//! diagonal block.
//!
//! The solver keeps its symbolic analysis across the initializations of the solver: CVODE and
//! IDA initialize their linear solver at every reinitialization (`cvInitialSetup` ->
//! `cvLsInitialize`), after which the next setup is a first factorization. When the pattern of
//! the matrix is the one of the kept analysis (the engine keeps the pattern of a model fixed
//! over its whole life, `csrc/sunmatrix_sparse_fixed.c`), the first factorization reuses it and
//! factorizes afresh with pivoting; else it analyzes the pattern. Every later setup refactorizes
//! with the kept pivot sequence. As the KLU solver of SUNDIALS (`SUNLinSolSetup_KLU`), the setup
//! then checks the cheap estimate of the reciprocal condition of the factors and, where it falls
//! below `u^(2/3)`, the estimate of the condition number of the matrix, and factorizes again
//! with pivoting where that exceeds `u^(-2/3)`; it also does so where the pivots grew by more
//! than `u^(-1/2)` (the reciprocal pivot growth below the square root of the unit roundoff),
//! the loss of a pivot sequence chosen for other values which the condition estimate does not
//! see, since it solves with the factors.
//!
//! A compiled kernel of the factorization ([`set_kernel`], the C target of a model writes one)
//! runs the refactorizations and the solves of the factorizations of its fingerprint, with the
//! bits of the generic code.
//!
//! The answers of a setup are the ones of the KLU solver of SUNDIALS: a first factorization
//! which fails (an invalid pattern, a singular matrix) is unrecoverable (`SUN_ERR_EXT_FAIL`), a
//! refactorization with a zero pivot recoverable (`SUNLS_PACKAGE_FAIL_REC`), after which CVODE
//! and IDA try again with a smaller step.
//!
//! A matrix with a value which is not finite is recoverable as well, whatever the setup, and is
//! not factorized: the model was evaluated outside of its domain (a power of a negative base
//! with an exponent which is no integer, at a state the predictor of CVODE overshot to a tiny
//! negative value), where a smaller step evaluates it at another state. The dense solver of
//! SUNDIALS answers such a matrix the same way in effect: it factorizes the NaN, and the Newton
//! iteration which solves with it fails to converge, recoverably. KLU takes the same path, as its
//! checks of the condition are false for a NaN; the checks of this solver are the other way
//! around (true for a well conditioned matrix), so without this answer a NaN went on to a
//! factorization with pivoting, which found no pivot and stopped the integration
//! (BIOMD0000000994 of BioModels, sbmlsim-core#502).

use std::ffi::c_void;
use std::os::raw::c_int;

pub use sbmlsim_sparse_lu::Kernel;
use sbmlsim_sparse_lu::{Amd, Numeric, Options, Symbolic};

use crate::ffi::{
    N_Vector, SUNContext, SUNLinearSolver, SUNMatrix, sbmlsim_SUNLinSol_Sparse,
    sbmlsim_SUNLinSol_SparseState, sunindextype, sunrealtype,
};

/// The answers of a setup and a solve to `csrc/sunlinsol_sparse.c`.
const OK: c_int = 0;
const RECOVERABLE: c_int = 1;
const UNRECOVERABLE: c_int = 2;

/// `u^(2/3)` of the unit roundoff `u` of doubles, the bound of the reciprocal condition below
/// which the KLU solver of SUNDIALS estimates the condition number (`pow(DBL_EPSILON, 2/3)`).
const UROUND_TWO_THIRDS: f64 = 3.666852862501036e-11;
/// The square root of the unit roundoff: a reciprocal pivot growth below it lost half the
/// digits of the factors.
const SQRT_UROUND: f64 = 1.4901161193847656e-08;

/// The counters of a solver.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SparseStats {
    /// The symbolic analyses made.
    pub analyses: u64,
    /// The first factorizations after an initialization which reused the kept analysis.
    pub reuses: u64,
    /// The factorizations with pivoting, the first ones and the ones after a check.
    pub factorizations: u64,
    /// The refactorizations with the kept pivot sequence.
    pub refactorizations: u64,
    /// The refactorizations whose check asked for a factorization with pivoting.
    pub fallbacks: u64,
    /// The refactorizations whose reciprocal condition asked for the condition estimate.
    pub condition_estimates: u64,
    /// The refactorizations through the compiled kernel of [`set_kernel`].
    pub kernel_refactorizations: u64,
    /// The setups of a matrix with a value which is not finite, answered recoverable without a
    /// factorization.
    pub non_finite: u64,
}

/// The state of a solver, which `csrc/sunlinsol_sparse.c` holds and frees: the kept analysis,
/// the factorization and the counters.
struct Solver {
    symbolic: Option<Symbolic>,
    numeric: Numeric,
    stats: SparseStats,
    /// The compiled refactorization and solve of [`set_kernel`], used for the factorizations
    /// of its fingerprint.
    kernel: Option<Kernel>,
}

/// A sparse direct linear solver for the CSC sparse matrix `a` and vectors like `y`, which keeps
/// its symbolic analysis across the initializations; null when the memory is not there or `a`
/// is no square CSC sparse matrix.
///
/// # Safety
///
/// `y`, `a` and `sunctx` are valid objects of SUNDIALS; the solver belongs to the caller, who
/// frees it with `SUNLinSolFree`.
pub unsafe fn sunlinsol_sparse(y: N_Vector, a: SUNMatrix, sunctx: SUNContext) -> SUNLinearSolver {
    let state = Box::into_raw(Box::new(Solver {
        symbolic: None,
        numeric: Numeric::new(),
        stats: SparseStats::default(),
        kernel: None,
    }));
    // SAFETY: the callbacks take the state made here, which the solver owns and frees with
    // `free_state` (also when its creation fails).
    unsafe {
        sbmlsim_SUNLinSol_Sparse(
            y,
            a,
            sunctx,
            state.cast(),
            Some(setup),
            Some(solve),
            Some(free_state),
        )
    }
}

/// The refactorizations through a compiled kernel of every solver of the process.
static KERNEL_REFACTORIZATIONS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The refactorizations through a compiled kernel ([`set_kernel`]) of every solver of the
/// process so far, which tells whether a kernel applied.
pub fn kernel_refactorizations() -> u64 {
    KERNEL_REFACTORIZATIONS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Sets the compiled kernel of a solver of [`sunlinsol_sparse`] (none for `None`): its
/// refactorizations and solves run through it whenever the factorization is the one it was
/// written for (the same fingerprint), with the bits of the generic code. Another solver is
/// left as it is.
///
/// # Safety
///
/// `s` is a valid linear solver or null; the functions of `kernel` are the compiled C of
/// `Numeric::kernel_source` of a factorization of its fingerprint, compiled with the flags
/// which keep every operation (as the C target compiles its libraries), and stay loaded while
/// the solver keeps them.
pub unsafe fn set_kernel(s: SUNLinearSolver, kernel: Option<Kernel>) {
    // SAFETY: the state of a solver of `sunlinsol_sparse` is a `Solver`.
    unsafe {
        let state = sbmlsim_SUNLinSol_SparseState(s).cast::<Solver>();
        if let Some(solver) = state.as_mut() {
            solver.kernel = kernel;
        }
    }
}

/// The counters of a solver of [`sunlinsol_sparse`], `None` for another solver.
///
/// # Safety
///
/// `s` is a valid linear solver or null.
pub unsafe fn sparse_stats(s: SUNLinearSolver) -> Option<SparseStats> {
    // SAFETY: the state of a solver of `sunlinsol_sparse` is a `Solver`.
    unsafe {
        let state = sbmlsim_SUNLinSol_SparseState(s).cast::<Solver>();
        state.as_ref().map(|solver| solver.stats)
    }
}

unsafe extern "C" fn setup(
    state: *mut c_void,
    n: sunindextype,
    colptrs: *const sunindextype,
    rowvals: *const sunindextype,
    data: *const sunrealtype,
    first: c_int,
) -> c_int {
    let Ok(n) = usize::try_from(n) else {
        return UNRECOVERABLE;
    };
    // SAFETY: the state is a `Solver`; the matrix has `n + 1` column pointers and
    // `colptrs[n]` row indices and values (a valid CSC matrix of SUNDIALS).
    let (solver, colptr, rowind, values) = unsafe {
        let colptr = std::slice::from_raw_parts(colptrs, n + 1);
        let nnz = usize::try_from(colptr[n]).unwrap_or(0);
        (
            &mut *state.cast::<Solver>(),
            colptr,
            std::slice::from_raw_parts(rowvals, nnz),
            std::slice::from_raw_parts(data, nnz),
        )
    };
    let Solver {
        symbolic,
        numeric,
        stats,
        kernel,
    } = solver;
    if values.iter().any(|value| !value.is_finite()) {
        // the factorization of the last finite matrix stays, as after a refactorization which
        // fails: it is not used, since the integrator sets up again before it solves
        stats.non_finite += 1;
        return RECOVERABLE;
    }
    if first == 0 && numeric.n() == n {
        return refactor(symbolic.as_ref(), numeric, values, stats, kernel.as_ref());
    }
    match symbolic {
        Some(kept) if kept.matches(n, colptr, rowind) => stats.reuses += 1,
        _ => {
            *symbolic = None;
            match Symbolic::analyze(n, colptr, rowind, &mut Amd::new()) {
                Ok(analyzed) => *symbolic = Some(analyzed),
                Err(_) => return UNRECOVERABLE,
            }
            stats.analyses += 1;
        }
    }
    let symbolic = symbolic.as_ref().expect("analyzed above");
    stats.factorizations += 1;
    match factor(symbolic, numeric, values, kernel.as_ref()) {
        Ok(()) => OK,
        Err(_) => UNRECOVERABLE,
    }
}

/// A factorization with pivoting, through the kernel where the factorization has its
/// structure (`Numeric::factor_with`, the same factors to the bit).
fn factor(
    symbolic: &Symbolic,
    numeric: &mut Numeric,
    values: &[f64],
    kernel: Option<&Kernel>,
) -> Result<(), sbmlsim_sparse_lu::Error> {
    match kernel {
        // SAFETY: the contract of `set_kernel`
        Some(kernel) => unsafe {
            numeric.factor_with(symbolic, values, &Options::default(), kernel)
        },
        None => numeric.factor(symbolic, values, &Options::default()),
    }
}

/// A later setup: the refactorization, its check and the factorization with pivoting the check
/// asks for.
fn refactor(
    symbolic: Option<&Symbolic>,
    numeric: &mut Numeric,
    values: &[f64],
    stats: &mut SparseStats,
    kernel: Option<&Kernel>,
) -> c_int {
    let Some(symbolic) = symbolic else {
        return UNRECOVERABLE;
    };
    stats.refactorizations += 1;
    let refactored = match kernel {
        Some(kernel) if kernel.fingerprint == numeric.fingerprint() => {
            stats.kernel_refactorizations += 1;
            KERNEL_REFACTORIZATIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            // SAFETY: the contract of `set_kernel`
            unsafe { numeric.refactor_with(values, kernel) }
        }
        _ => numeric.refactor(values),
    };
    if refactored.is_err() {
        return RECOVERABLE;
    }
    if numeric.rcond() >= UROUND_TWO_THIRDS {
        return OK;
    }
    stats.condition_estimates += 1;
    if numeric.condest(values) <= 1.0 / UROUND_TWO_THIRDS
        && numeric.pivot_growth(values) >= SQRT_UROUND
    {
        return OK;
    }
    stats.fallbacks += 1;
    stats.factorizations += 1;
    match factor(symbolic, numeric, values, kernel) {
        Ok(()) => OK,
        Err(_) => UNRECOVERABLE,
    }
}

unsafe extern "C" fn solve(state: *mut c_void, x: *mut sunrealtype) -> c_int {
    // SAFETY: the state is a `Solver`, `x` the values of a vector of the order of the matrix.
    let solver = unsafe { &mut *state.cast::<Solver>() };
    // SAFETY: `x` has the values of a vector of the order of the matrix
    let x = unsafe { std::slice::from_raw_parts_mut(x, solver.numeric.n()) };
    let solved = match &solver.kernel {
        // SAFETY: the contract of `set_kernel`
        Some(kernel) => unsafe { solver.numeric.solve_with(x, kernel) },
        None => solver.numeric.solve(x),
    };
    match solved {
        Ok(()) => OK,
        Err(_) => RECOVERABLE,
    }
}

unsafe extern "C" fn free_state(state: *mut c_void) {
    // SAFETY: the state was made by `Box::into_raw` in `sunlinsol_sparse` and is freed once.
    drop(unsafe { Box::from_raw(state.cast::<Solver>()) });
}
