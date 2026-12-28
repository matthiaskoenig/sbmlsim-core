# sbmlsim-c

The native targets of [sbmlsim-core](https://github.com/matthiaskoenig/sbmlsim-core): the functions of an SBML model as native code for the engine `sbmlsim-engine`, without WebAssembly. A model is compiled in the process with Cranelift (the JIT target, no C compiler needed), written as C and compiled with the C compiler of the machine (the C target), written with a Rosenbrock integrator as a libCEED QFunction, or with Rodas3 as a CUDA kernel. Every target gives the bits of the WebAssembly model.

The crates of sbmlsim-core are released together: depend on the same version of every one of them.

The crate links `sbmlsim-csolvers`, which compiles SUNDIALS: see its requirements.

## License

MIT, as the rest of sbmlsim-core.
