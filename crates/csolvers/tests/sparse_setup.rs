//! The answers of a setup of the sparse direct solver to a matrix with a value which is not
//! finite: recoverable (`SUNLS_PACKAGE_FAIL_REC`) in the first setup and in a later one, without
//! a factorization, after which the solver factorizes the next finite matrix and solves with it.

use std::ffi::c_int;
use std::ptr;

use sbmlsim_csolvers::ffi::*;
use sbmlsim_csolvers::sparse::{sparse_stats, sunlinsol_sparse};

unsafe extern "C" {
    fn SUNLinSolSetup(s: SUNLinearSolver, a: SUNMatrix) -> c_int;
    fn SUNLinSolSolve(
        s: SUNLinearSolver,
        a: SUNMatrix,
        x: N_Vector,
        b: N_Vector,
        tol: sunrealtype,
    ) -> c_int;
}

/// `SUNLS_PACKAGE_FAIL_REC` of `sundials_linearsolver.h`: a recoverable failure of the package
/// of the solver, after which CVODE and IDA try again with a smaller step.
const SUNLS_PACKAGE_FAIL_REC: c_int = 806;

/// The order of the matrix.
const N: usize = 3;
/// The CSC pattern of `[[4, 1, 0], [1, 4, 1], [0, 1, 4]]`.
const COLUMNS: [sunindextype; N + 1] = [0, 2, 5, 7];
const ROWS: [sunindextype; 7] = [0, 1, 0, 1, 2, 1, 2];
const VALUES: [f64; 7] = [4.0, 1.0, 1.0, 4.0, 1.0, 1.0, 4.0];

/// Writes the pattern and `values` into the sparse matrix `a`.
///
/// # Safety
/// `a` is a CSC sparse matrix of order `N` with room for the entries of the pattern.
unsafe fn set(a: SUNMatrix, values: &[f64; 7]) {
    unsafe {
        std::slice::from_raw_parts_mut(SUNSparseMatrix_IndexPointers(a), N + 1)
            .copy_from_slice(&COLUMNS);
        std::slice::from_raw_parts_mut(SUNSparseMatrix_IndexValues(a), 7).copy_from_slice(&ROWS);
        std::slice::from_raw_parts_mut(SUNSparseMatrix_Data(a), 7).copy_from_slice(values);
    }
}

/// The solution of the finite matrix for the right hand side of the matrix times `(1, 2, 3)`.
///
/// # Safety
/// As [`set`]; `s` is a solver of `a` whose last setup succeeded; `x` and `b` vectors of `N`.
unsafe fn solved(s: SUNLinearSolver, a: SUNMatrix, x: N_Vector, b: N_Vector) -> Vec<f64> {
    unsafe {
        std::slice::from_raw_parts_mut(N_VGetArrayPointer(b), N)
            .copy_from_slice(&[6.0, 12.0, 14.0]);
        assert_eq!(SUNLinSolSolve(s, a, x, b, 0.0), 0);
        std::slice::from_raw_parts(N_VGetArrayPointer(x), N).to_vec()
    }
}

#[test]
fn a_matrix_which_is_not_finite_is_a_recoverable_setup_and_the_next_finite_one_factorizes() {
    unsafe {
        let mut ctx: SUNContext = ptr::null_mut();
        assert_eq!(SUNContext_Create(SUN_COMM_NULL, &mut ctx), 0);
        let (x, b) = (
            N_VNew_Serial(N as sunindextype, ctx),
            N_VNew_Serial(N as sunindextype, ctx),
        );
        let a = SUNSparseMatrix(N as sunindextype, N as sunindextype, 7, CSC_MAT, ctx);
        let s = sunlinsol_sparse(x, a, ctx);
        assert!(!x.is_null() && !b.is_null() && !a.is_null() && !s.is_null());

        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut values = VALUES;
            values[4] = bad;
            // the first setup: no factorization of the matrix, which is no fatal error
            set(a, &values);
            assert_eq!(SUNLinSolSetup(s, a), SUNLS_PACKAGE_FAIL_REC, "{bad}");
        }
        let stats = sparse_stats(s).unwrap();
        assert_eq!((stats.non_finite, stats.factorizations), (3, 0));

        // the next finite matrix is the first factorization, with the exact solution
        set(a, &VALUES);
        assert_eq!(SUNLinSolSetup(s, a), 0);
        assert_eq!(solved(s, a, x, b), [1.0, 2.0, 3.0]);

        // a later setup of a matrix with a NaN, then a refactorization of the finite one
        let mut values = VALUES;
        values[0] = f64::NAN;
        set(a, &values);
        assert_eq!(SUNLinSolSetup(s, a), SUNLS_PACKAGE_FAIL_REC);
        set(a, &VALUES);
        assert_eq!(SUNLinSolSetup(s, a), 0);
        assert_eq!(solved(s, a, x, b), [1.0, 2.0, 3.0]);
        let stats = sparse_stats(s).unwrap();
        assert_eq!(
            (
                stats.non_finite,
                stats.factorizations,
                stats.refactorizations
            ),
            (4, 1, 1)
        );

        assert_eq!(SUNLinSolFree(s), 0);
        SUNMatDestroy(a);
        N_VDestroy(x);
        N_VDestroy(b);
        assert_eq!(SUNContext_Free(&mut ctx), 0);
    }
}
