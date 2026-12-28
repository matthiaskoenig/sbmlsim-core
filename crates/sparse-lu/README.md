# sbmlsim-sparse-lu

A sparse direct LU solver for the Newton iterations of CVODES and IDA, part of [sbmlsim-core](https://github.com/matthiaskoenig/sbmlsim-core): block triangular form, a left-looking factorization with threshold partial pivoting and refactorization on a kept pivot sequence, with an ordering by AMD. No dependencies.

The crates of sbmlsim-core are released together: depend on the same version of every one of them.

## License

MIT AND BSD-3-Clause: MIT for the code of the crate, and BSD-3-Clause for `src/amd.rs`, a port to Rust of AMD of SuiteSparse (`LICENSE-AMD`).
