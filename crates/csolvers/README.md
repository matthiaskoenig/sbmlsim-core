# sbmlsim-csolvers

SUNDIALS CVODES and IDA for [sbmlsim-core](https://github.com/matthiaskoenig/sbmlsim-core), compiled from source into one static library, with the FFI declarations the engine uses and the sparse direct linear solver of SUNDIALS over `sbmlsim-sparse-lu`.

The crates of sbmlsim-core are released together: depend on the same version of every one of them.

## Building

The build script compiles the sources of SUNDIALS v7.9.0 which the crate carries (`sundials/`, with patches it applies to copies in `OUT_DIR`), so it needs a C compiler and nothing installed:

- a native target: the compiler `cc` finds (`CC`, else `cc`; for MSVC the `clang` of LLVM on the path)
- `wasm32-wasip1`: the clang of [wasi-sdk](https://github.com/WebAssembly/wasi-sdk), `WASI_SDK_PATH` set to its directory

Every source is compiled with `-O3 -DNDEBUG -ffp-contract=off -fno-fast-math` and the `pow` of `sbmlsim-mathlib`, and the C flags of the environment (`CFLAGS`) are not used, so a result has the same bits on every target.

## License

MIT for the code of the crate. SUNDIALS keeps its BSD-3-Clause license (`sundials/LICENSE`, `sundials/NOTICE`), which asks a binary distribution to reproduce its notice.
