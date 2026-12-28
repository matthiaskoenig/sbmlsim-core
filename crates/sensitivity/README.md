# sbmlsim-sensitivity

The global sensitivity analysis of [sbmlsim-core](https://github.com/matthiaskoenig/sbmlsim-core): the designs of Saltelli (Sobol' sequences), the extended FAST and Morris, and the estimators of their indices with bootstrap intervals. One seed gives one answer natively and in WebAssembly.

The crates of sbmlsim-core are released together: depend on the same version of every one of them.

## License

MIT for the code of the crate. The direction numbers of the Sobol' sequence of Joe and Kuo (`data/new-joe-kuo-6.2048`) keep their BSD-3-Clause license (`data/LICENSE-joe-kuo`).
