# sbmlsim-ir

The model representation of [sbmlsim-core](https://github.com/matthiaskoenig/sbmlsim-core): `build` turns the document of the reader `sbmlsim-sbml` into the states, parameters, rules, rates and events of a model with resolved symbols, which the code generation (`sbmlsim-codegen`, `sbmlsim-c`) emits. It has the optimizer, the symbolic derivatives of the Jacobian and a native evaluation, and does no file system or OS access.

The crates of sbmlsim-core are released together: depend on the same version of every one of them.

## License

MIT, as the rest of sbmlsim-core.
