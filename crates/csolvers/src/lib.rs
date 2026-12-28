//! SUNDIALS CVODES/IDA, compiled from the submodule `sundials` of the crate for the native target and for
//! `wasm32-wasip1`, the FFI declarations the engine uses ([`ffi`]) and the sparse direct linear
//! solver of SUNDIALS over `sbmlsim-sparse-lu` ([`sparse`]), which orders the diagonal blocks of
//! its matrices with AMD, ported to Rust in that crate.
//!
//! The build script compiles SUNDIALS v7.9.0 (CVODES/IDA, the serial vector, the dense and the
//! sparse matrix, the dense and GMRES linear solvers, the Newton and fixed point nonlinear
//! solvers) with `-O3 -DNDEBUG -ffp-contract=off` and without fast math into one static library
//! which this crate links; for `wasm32-wasip1` with the clang of wasi-sdk (`WASI_SDK_PATH`) and
//! `-msimd128`.

pub mod ffi;
pub mod sparse;
