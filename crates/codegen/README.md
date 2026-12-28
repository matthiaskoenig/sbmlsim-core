# sbmlsim-codegen

The code generation of [sbmlsim-core](https://github.com/matthiaskoenig/sbmlsim-core): `model.wasm`, a WebAssembly module of the contract `model/2`, and its description from the model representation of `sbmlsim-ir`. The expressions are emitted as written, without fast math, or as the programs of the optimizer, which give the same bits.

The crates of sbmlsim-core are released together: depend on the same version of every one of them.

## License

MIT, as the rest of sbmlsim-core.
