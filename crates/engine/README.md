# sbmlsim-engine

The engine of [sbmlsim-core](https://github.com/matthiaskoenig/sbmlsim-core): integrates a compiled model with SUNDIALS CVODES (ODEs, with forward sensitivities) and IDA (differential-algebraic systems), with the events, delays and stochastic simulation of SBML. A model is anything which implements `ModelFns` (the native models of `sbmlsim-c`, or a WebAssembly module of the contract `model/2`), a `SimulationRequest` of `sbmlsim-abi` is answered with a `SimulationResult`.

The crates of sbmlsim-core are released together: depend on the same version of every one of them.

The crate links `sbmlsim-csolvers`, which compiles SUNDIALS: see its requirements.

## License

MIT, as the rest of sbmlsim-core.
