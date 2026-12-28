# sbmlsim-reader

A lossless, namespace-aware reader of [SBML](https://sbml.org) in pure Rust, part of [sbmlsim-core](https://github.com/matthiaskoenig/sbmlsim-core): it reads a document into the data model of `sbmlsim-document` and keeps what an author wrote (annotations, notes, RDF, the packages), for reports and equation analysis. It has no file system or network access. The reader of the simulation engine is `sbmlsim-sbml`.

The crates of sbmlsim-core are released together: depend on the same version of every one of them.

## License

MIT, as the rest of sbmlsim-core.
