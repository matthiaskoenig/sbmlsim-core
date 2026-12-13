//! SUNDIALS CVODES/IDA and the fill-reducing ordering AMD of SuiteSparse, compiled from
//! `third_party` for the native target and for `wasm32-wasip1`, the FFI declarations the engine
//! uses ([`ffi`]) and the sparse direct linear solver of SUNDIALS over `sbmlsim-sparse-lu`
//! ([`sparse`]).
//!
//! The build script compiles SUNDIALS v7.9.0 (CVODES/IDA, the serial vector, the dense and the
//! sparse matrix, the dense and GMRES linear solvers, the Newton and fixed point nonlinear
//! solvers) and AMD 3.3.4 of SuiteSparse v7.14.1 (the `int32_t` variant, with
//! SuiteSparse_config, without BLAS) with `-O3 -DNDEBUG -ffp-contract=off` and without fast math
//! into one static library which this crate links; for `wasm32-wasip1` with the clang of
//! wasi-sdk (`WASI_SDK_PATH`) and `-msimd128`.

pub mod ffi;
pub mod sparse;
