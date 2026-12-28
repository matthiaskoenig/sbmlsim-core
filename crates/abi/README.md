# sbmlsim-abi

The contracts of [sbmlsim-core](https://github.com/matthiaskoenig/sbmlsim-core), the simulation engine of SBML models: the description of a compiled model (`model/2`), the request and the result of a simulation (`simulation/1`) and the batched kernel (`kernel/2`), as serde types. A compiler writes them and an engine or a host reads them, so the crate has no code of either.

The crates of sbmlsim-core are released together: depend on the same version of every one of them.

## License

MIT, as the rest of sbmlsim-core.
