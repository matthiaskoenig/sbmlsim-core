# sbmlsim-mathlib

The one implementation of every math function of a model of [sbmlsim-core](https://github.com/matthiaskoenig/sbmlsim-core), so a result is the same bits natively, in WebAssembly and in C: `exp`, `log` and `pow` of ARM optimized-routines, ported to Rust without fused multiply-add, and the other functions of the crate `libm`, both also written as C for native model code.

The crates of sbmlsim-core are released together: depend on the same version of every one of them.

## License

MIT for the code of the crate. The port of ARM optimized-routines (`src/arm`) is used under the MIT option of its license (`LICENSE-optimized-routines`), and the functions of libm written as C carry the notices of libm and fdlibm (`LICENSE-libm`, `LICENSE-fdlibm`).
