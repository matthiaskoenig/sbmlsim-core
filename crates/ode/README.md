# sbmlsim-ode

The equation analysis of an [SBML](https://sbml.org) model and its source code generation, part of [sbmlsim-core](https://github.com/matthiaskoenig/sbmlsim-core): the differential equations of a document read by `sbmlsim-reader`, as linked LaTeX and Typst and as code from templates (Python, diffrax, Julia, R, markdown, LaTeX, Typst). Pure Rust, without file system access unless the feature `filesystem` is on.

The crates of sbmlsim-core are released together: depend on the same version of every one of them.

## License

MIT, as the rest of sbmlsim-core.
