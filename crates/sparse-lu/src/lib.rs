//! A sparse direct LU solver for the linear systems of the Newton iterations of CVODES and IDA,
//! `(I - gamma J) x = b` and `(cj dF/dy' + dF/dy) x = b`, whose pattern is the one of the
//! Jacobian of a model and stays the same over a whole simulation while its values change at
//! every setup of the linear solver.
//!
//! The solver works in three phases, of which the later ones run far more often:
//!
//! - [`Symbolic::analyze`], once per pattern: a maximum transversal (augmenting paths, Duff
//!   1981) permutes the columns so that the diagonal is free of structural zeros, the strongly
//!   connected components of the graph of the permuted matrix (Tarjan 1972) give its block
//!   upper triangular form, and a fill-reducing ordering of every diagonal block (an
//!   [`Ordering`], the approximate minimum degree ordering [`Amd`] in the engine) permutes the
//!   block symmetrically.
//! - [`Numeric::factor`]: scales every row by the power of two at or below its largest magnitude
//!   (exact, so the scaling rounds nothing), then
//!   factorizes every diagonal block with the left-looking algorithm of Gilbert and Peierls
//!   (1988): the pattern of a column of `L` and `U` is the set of rows reachable from the
//!   pattern of the column of the matrix in the graph of the columns of `L` before it, found
//!   by a depth-first search which gives them in topological order, and a sparse triangular
//!   solve in that order gives the values. The pivot of a column is its diagonal entry unless
//!   that falls below [`Options::tolerance`] times the largest candidate, then the largest
//!   candidate (threshold partial pivoting which prefers the diagonal, so the fill-reducing
//!   ordering survives). A block of one entry is a division, the entries outside the diagonal
//!   blocks are kept scaled and applied in the block back substitution.
//! - [`Numeric::refactor`], at every later setup: the same pivot sequence and pattern with new
//!   values, without a search and without an allocation. [`Numeric::rcond`] is a cheap
//!   estimate of the reciprocal condition of the factors (the smallest over the largest pivot
//!   magnitude), [`Numeric::condest`] the estimate of the condition number in the 1-norm of
//!   Hager and Higham and [`Numeric::pivot_growth`] the reciprocal pivot growth, with which a
//!   caller decides whether a refactorization lost its accuracy and to factorize again with
//!   pivoting.
//!
//! The design follows the published description of KLU (Davis and Palamadai Natarajan, ACM
//! TOMS 37(3), 2010, "Algorithm 907: KLU, a direct sparse solver for circuit simulation
//! problems"); the code is written from the algorithms named above and shares no code with
//! KLU, BTF or CSparse.
//!
//! [`Amd`] is the exception: a port to Rust of the approximate minimum degree ordering AMD 3.3.4
//! of SuiteSparse v7.14.1 (Amestoy, Davis and Duff), which gives the permutation of the C bit for
//! bit, so the ordering is available wherever Rust compiles, `wasm32-unknown-unknown` included.
//! It keeps the license of AMD: `src/amd.rs` is under BSD-3-Clause (Copyright (c) 1996-2022,
//! Timothy A. Davis, Patrick R. Amestoy, and Iain S. Duff; the notice at the head of the file and
//! in `LICENSE-AMD`), the rest of the crate under the MIT license of sbmlsim-core, so the crate
//! declares `MIT AND BSD-3-Clause`.
//!
//! A host with a C compiler can compile the refactorization and the solve of one pivot sequence
//! as straight-line C ([`Numeric::kernel_source`], [`Kernel`]): the same operations in the same
//! order, without the index loads and the work vector of the generic code, which
//! [`Numeric::refactor_with`] and [`Numeric::solve_with`] run for the factorizations of its
//! [`Numeric::fingerprint`]. Another backend writes the same operations through a
//! [`KernelSink`] ([`Numeric::write_refactor`], [`Numeric::write_solve`]): the compiler of
//! `model.wasm` writes them as WebAssembly, for the factorization of [`Numeric::for_kernel`].
//!
//! The indices are 32 bits wide, as the ones of SUNDIALS built with `SUNDIALS_INDEX_SIZE=32`:
//! the pattern is the CSC pattern of a SUNDIALS sparse matrix (`int32_t` column pointers and
//! row indices). The arithmetic is plain IEEE double precision in a fixed order, without fused
//! multiply-adds, so a factorization and a solve give the same bits on every platform and in
//! wasm for the same input. After the first factorization neither [`Numeric::refactor`] nor
//! [`Numeric::solve`] allocates, and a later [`Numeric::factor`] reuses the memory of the one
//! before.

// the kernels of `numeric` (`forward`, `backward`, `refactor_column`, `scatter_sub`,
// `gather_sub`) index without a check and `Numeric::refactor_with` and `Numeric::solve_with`
// call a compiled kernel, every other line is safe Rust
#![deny(unsafe_code)]

mod amd;
mod numeric;
mod symbolic;

pub use amd::{Amd, AmdInfo, AmdStatus};
pub use numeric::{Factor, Kernel, KernelSink, Numeric, Options, RefactorFn, SolveFn};
pub use symbolic::Symbolic;

/// The errors of the analysis and the factorization.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The pattern is not a CSC pattern of a square matrix of 32-bit indices: what is wrong.
    Invalid(&'static str),
    /// The fill-reducing ordering of a diagonal block failed.
    Ordering,
    /// The matrix is singular: no nonzero pivot is left in the column at this position of the
    /// permuted matrix (in a [`Numeric::refactor`], the pivot of the kept sequence is zero).
    Singular {
        /// The position of the column in the permuted matrix.
        column: usize,
    },
    /// [`Numeric::refactor`] or [`Numeric::solve`] before a successful
    /// [`Numeric::factor`], or with values of another number of entries.
    NotFactorized,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Invalid(what) => write!(f, "invalid pattern: {what}"),
            Error::Ordering => write!(f, "the ordering of a diagonal block failed"),
            Error::Singular { column } => {
                write!(
                    f,
                    "the matrix is singular (column {column} of the permuted matrix)"
                )
            }
            Error::NotFactorized => write!(f, "no factorization of these values"),
        }
    }
}

impl std::error::Error for Error {}

/// A fill-reducing symmetric ordering of a diagonal block, which [`Symbolic::analyze`] calls
/// for every block of more than two rows.
pub trait Ordering {
    /// Writes into `perm` (of `n` entries) the ordering of the `n` by `n` pattern `colptr`,
    /// `rowind` (CSC, rows ascending within a column, without duplicates, the diagonal
    /// included where the block has it): `perm[new] = old`. Returns false when it fails.
    fn order(&mut self, n: usize, colptr: &[i32], rowind: &[i32], perm: &mut [i32]) -> bool;
}

/// The ordering which keeps a block as the block triangular form leaves it.
#[derive(Debug, Clone, Copy, Default)]
pub struct Natural;

impl Ordering for Natural {
    fn order(&mut self, n: usize, _colptr: &[i32], _rowind: &[i32], perm: &mut [i32]) -> bool {
        for (new, slot) in perm.iter_mut().enumerate().take(n) {
            *slot = new as i32;
        }
        true
    }
}

/// The marker of an index which is not set (no match, not yet a pivot).
const NONE: u32 = u32::MAX;
