//! The compiled kernels of the sparse direct solver in the library of a model.
//!
//! The engine factorizes `I - gamma J` on the pattern of the Jacobian of the description with
//! its diagonal (CVODE prepends a missing diagonal entry to its column, as
//! `csrc/sunmatrix_sparse_fixed.c` of `sbmlsim-csolvers` stores it). The matrices of a stiff
//! integration are dominated by their diagonal, so the threshold partial pivoting of the
//! solver keeps the diagonal pivots of the ordering, and the pivot sequence, with it the
//! structure of the factors, is known before the integration: [`kernel_source`] analyzes the
//! pattern as the solver does (block triangular form, AMD), factorizes a matrix of it whose
//! diagonal dominates, and writes the straight-line refactorization and solve of
//! `Numeric::kernel_source` of `sbmlsim-sparse-lu` for that structure into the C of the model.
//! [`CModel`](crate::CModel) hands them to the engine (`ModelFns::sparse_kernel`), whose solver
//! runs through them whenever its factorization has their fingerprint and through its generic
//! code otherwise (another pivot sequence, a DAE), with the same bits either way.

use sbmlsim_abi::ModelDescription;
use sbmlsim_engine::SPARSE_THRESHOLD;
use sbmlsim_sparse_lu::{Amd, Numeric};

/// The largest kernel written, in statements (`Numeric::kernel_statements`): a bound of the
/// time of the compilation of a model (about 12 s for the 50 000 statements of a model of 919
/// states at `-O1`).
pub const MAX_KERNEL_STATEMENTS: usize = 400_000;

/// The suffix of the names of the functions of the kernel after the prefix of the model.
pub(crate) const KERNEL_INFIX: &str = "lu_";

/// The factorization whose kernels the library of the model of `description` carries (see
/// [`kernel_source`]), or `None` for a model the engine does not integrate with the sparse
/// solver by default (at most [`SPARSE_THRESHOLD`] states), a DAE, a model with delays and a
/// kernel above [`MAX_KERNEL_STATEMENTS`]. The C target writes it as C, the JIT
/// (`jit.rs`) as native code.
pub(crate) fn kernel_numeric(description: &ModelDescription) -> Option<Numeric> {
    let n = description.states.len();
    if n <= SPARSE_THRESHOLD || description.n_algebraic != 0 || description.n_delays != 0 {
        return None;
    }
    let pattern = description.jacobian.pattern();
    let numeric = Numeric::for_kernel(n, &pattern.col_ptr, &pattern.row_idx, &mut Amd::new())?;
    numeric.has_kernel(MAX_KERNEL_STATEMENTS).then_some(numeric)
}

/// The C of the kernels of the sparse solver of the model of `description` with the prefix
/// `prefix` of its functions (`<prefix>lu_refactor`, `<prefix>lu_solve`,
/// `<prefix>lu_fingerprint`), or `None` where [`kernel_numeric`] has none.
pub(crate) fn kernel_source(description: &ModelDescription, prefix: &str) -> Option<String> {
    kernel_numeric(description)?
        .kernel_source(&format!("{prefix}{KERNEL_INFIX}"), MAX_KERNEL_STATEMENTS)
}
