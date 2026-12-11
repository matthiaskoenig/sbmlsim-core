# sbmlsim-core

[![ci](https://github.com/matthiaskoenig/sbmlsim-core/actions/workflows/ci.yml/badge.svg)](https://github.com/matthiaskoenig/sbmlsim-core/actions/workflows/ci.yml)
[![docs](https://github.com/matthiaskoenig/sbmlsim-core/actions/workflows/docs.yml/badge.svg)](https://matthiaskoenig.github.io/sbmlsim-core/)
[![PyPI](https://img.shields.io/pypi/v/sbmlsim-core.svg?logo=pypi&logoColor=white&label=PyPI)](https://pypi.org/project/sbmlsim-core/)
[![npm](https://img.shields.io/npm/v/sbmlsim-core.svg?logo=npm&logoColor=white&label=npm)](https://www.npmjs.com/package/sbmlsim-core)
[![python](https://img.shields.io/pypi/pyversions/sbmlsim-core.svg?logo=python&logoColor=white&label=python)](https://pypi.org/project/sbmlsim-core/)
[![license](https://img.shields.io/badge/license-MIT%20AND%20BSD--3--Clause%20AND%20LGPL--2.1--or--later%20AND%20Apache--2.0%20AND%20BSD--2--Clause%20AND%20Zlib%20AND%20Unicode--3.0%20AND%20OFL--1.1-blue.svg)](THIRD_PARTY.md)

An SBML to WebAssembly compiler and a CVODE/IDA simulation engine with KLU, written in Rust. It compiles an SBML core model of any level and version into a WebAssembly module and simulates it with the same `engine.wasm` in wasmtime, Node and browsers, with bitwise identical results on every host. The python wheel and Rust also run models as native code. It is the simulation core of [sbmlsim](https://matthiaskoenig.github.io/sbmlsim/): the semantics are those of sbmlsim (PEtab v2), the integrator and solvers those of libroadrunner.

**Documentation: https://matthiaskoenig.github.io/sbmlsim-core/** (built from `docs/`). The release process and the continuous integration are described in [CONTRIBUTING.md](CONTRIBUTING.md).

## Install

```bash
pip install sbmlsim-core   # python 3.12 or newer, one abi3 wheel per platform
npm install sbmlsim-core   # the JavaScript host with its runtime, for Node and browsers
```

Building from source needs Rust, wasmtime and wasi-sdk; see [Installation](docs/installation.md).

## Quick start

The command line compiles an SBML file into a model directory (`model.wasm` and its description `model.json`) and simulates it with a request of `simulation/1`, writing CSV:

```bash
cargo run -p sbmlsim-cli -- compile crates/host/tests/decay.xml -o decay-model
cargo run -p sbmlsim-cli -- simulate decay-model crates/host/tests/decay-model/request.json -o out.csv
```

In python:

```python
import sbmlsim_core

compiled = sbmlsim_core.compile_sbml(sbml_text)
runtime = sbmlsim_core.Runtime()
model = runtime.load_compiled(compiled)
out = model.instance().simulate(request)  # request: a dict of simulation/1
out.columns, out.values  # names, float64 array (rows, columns)
results = model.simulate_many(requests)  # a batch on all threads, in request order
```

In JavaScript:

```js
import { createRuntime } from "sbmlsim-core";
const runtime = await createRuntime({ engine, mathlib }); // WebAssembly.Modules or their bytes
const instance = await runtime.instantiate(modelWasm, modelJson);
const { columns, nRows, values } = instance.simulate(request); // values: a Float64Array, row major
```

## What it covers

| Area | Pages |
| --- | --- |
| Models | [Compiling](docs/compiling.md), [Units](docs/units.md), [Delay equations](docs/delays.md), [Semantics](docs/semantics.md) and known differences, [ODE exports](docs/odes.md) |
| Simulation | [Simulating](docs/simulating.md) (`model/2`, `simulation/1`), [Scans](docs/scan.md) |
| Parameter optimization | [Fitting](docs/fitting.md), [Fit problems](docs/fitproblem.md), [PEtab](docs/petab.md) |
| Uncertainty quantification | [Sensitivity analysis](docs/sensitivity.md), [Sampling](docs/sampling.md), [Uncertainty](docs/uncertainty.md), [Statistics](docs/stats.md) |
| Figures | [Figures](docs/plot.md), [Charts](docs/chart.md) |
| Hosts | [Python](docs/python.md), [JavaScript](docs/javascript.md), [Rust](docs/rust.md) |
| Testing | [Benchmarks](docs/benchmarks.md), [Test suite](docs/testsuite.md): 1754 of 1789 cases of the SBML Test Suite pass |

[sbmlsim-compare](https://github.com/matthiaskoenig/sbmlsim-compare) compares the engine with libroadrunner, COPASI, AMICI and OpenCOR ([dashboard](https://matthiaskoenig.github.io/sbmlsim-compare/dashboard/)).

## Development

```bash
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-features          # builds engine.wasm, needs WASI_SDK_PATH
node --test js/test
```

The full set of checks and the python package tests are in [Installation](docs/installation.md#checks) and [CONTRIBUTING.md](CONTRIBUTING.md#continuous-integration).

## Dependencies

The main third-party code sbmlsim-core runs on, with the versions of `Cargo.lock`, the submodules and the package files of this revision. [THIRD_PARTY.md](THIRD_PARTY.md) lists everything that is compiled into the distributed modules, with the license texts.

| Dependency | Used for | Version | License |
| --- | --- | --- | --- |
| [SUNDIALS](https://github.com/LLNL/sundials) (CVODES, IDA) | the integrators of `engine.wasm` and the native engine; submodule `third_party/sundials`, built from source | 7.9.0 | BSD-3-Clause |
| [SuiteSparse](https://github.com/DrTimothyAldenDavis/SuiteSparse) (KLU, BTF, AMD, COLAMD) | the sparse direct linear solver of the integrators; submodule `third_party/SuiteSparse`, built from source | 7.14.1 (KLU 2.3.6) | KLU, BTF: LGPL-2.1-or-later; AMD, COLAMD: BSD-3-Clause |
| [basin](https://github.com/jolars/basin) | the optimizers of a fit besides the trust region and the differential evolution (`sbmlsim-fit`), natively and in `compiler.wasm` | 4.1.0 | MIT OR Apache-2.0 |
| [Wasmtime](https://github.com/bytecodealliance/wasmtime) | runs `engine.wasm` and the models in the native hosts (Rust, the command line, python) | 50.0.1 | Apache-2.0 WITH LLVM-exception |
| [wasi-sdk](https://github.com/WebAssembly/wasi-sdk) | the C toolchain and wasi-libc which build `engine.wasm` and `mathlib.wasm` (build time only); the Rust targets `wasm32-wasip1` and `wasm32-unknown-unknown` build the other modules, without wasm-bindgen | 34.0 | Apache-2.0 WITH LLVM-exception |
| [libm](https://github.com/rust-lang/compiler-builtins/tree/main/libm) | the portable math of `mathlib.wasm`, the statistics, the sensitivity analysis and the fit, the same bits on every target | 0.2.16 | MIT |
| [rayon](https://github.com/rayon-rs/rayon) | the threads of a batch of simulations, of the starts of a fit and of the analyses | 1.12.0 | MIT OR Apache-2.0 |
| [serde](https://github.com/serde-rs/serde), [serde_json](https://github.com/serde-rs/json) | the JSON contracts (`model/2`, `simulation/1`, `fit/1`, ...) on every host | 1.0.229, 1.0.154 | MIT OR Apache-2.0 |
| [PyO3](https://github.com/PyO3/pyo3), [rust-numpy](https://github.com/PyO3/rust-numpy), [pythonize](https://github.com/davidhewitt/pythonize) | the python extension `sbmlsim_core._core` and its arrays | 0.30.1, 0.30.0, 0.30.0 | MIT OR Apache-2.0, BSD-2-Clause, MIT |
| [maturin](https://github.com/PyO3/maturin) | builds the python wheel (build time only) | >=1.16, <2 | MIT OR Apache-2.0 |
| [NumPy](https://numpy.org) | the arrays of the results in python, the one runtime dependency of the wheel | >=1.16.0 | BSD-3-Clause |
| [charton](https://github.com/wangjiawen2013/charton), [resvg](https://github.com/linebender/resvg) | the figures: `plot.wasm` renders SVG with charton, the python package also PNG with resvg | 0.9.1, 0.50.0 | Apache-2.0, Apache-2.0 OR MIT |
| [MiniJinja](https://github.com/mitsuhiko/minijinja), [roxmltree](https://github.com/RazrFalcon/roxmltree) | the templates of the ODE exports and the XML of SBML | 3.1.0, 0.20.0 and 0.21.2 | Apache-2.0, MIT OR Apache-2.0 |
| [pkpdutils-core](https://github.com/matthiaskoenig/pkpdutils-core) | the non-compartmental (PK) analysis of the scans and the fit | 0.7.1 | MIT |
| [mimalloc](https://github.com/microsoft/mimalloc), [zstd](https://github.com/gyscos/zstd-rs) | the allocator of the python extension (not on macOS), the compression of the compilation cache of the native hosts | 2.3.2 (crate 0.1.52), 1.5.7 (crate 0.13.5) | MIT, BSD-3-Clause |

The JavaScript package has no runtime dependencies of npm: it is the modules of `runtime/` and plain ES modules. Its development uses esbuild 0.28.2 (MIT), the inline build, and linkedom 0.18.15 (ISC), the DOM of the tests.

## License

The code of sbmlsim-core is MIT licensed, see `LICENSE`. `engine.wasm` statically links SUNDIALS 7.9.0 (BSD-3-Clause) and, from SuiteSparse 7.14.1, KLU and BTF (LGPL-2.1-or-later) and AMD, COLAMD and SuiteSparse_config (BSD-3-Clause), built from the submodules in `third_party` (the root finding of SUNDIALS with one modification, `ROOTFIND_PATCH` in `crates/csolvers/build.rs`). So `engine.wasm` and the packages which build or embed it (`sbmlsim-csolvers`, `sbmlsim-host`, `sbmlsim-cli`, the python package and the JavaScript package with its runtime) are under `MIT AND BSD-3-Clause AND LGPL-2.1-or-later`. `plot.wasm`, the renderer of the figures, contains charton (Apache-2.0), so `sbmlsim-host`, `sbmlsim-cli` and the JavaScript package, which carry it, are under `MIT AND BSD-3-Clause AND LGPL-2.1-or-later AND Apache-2.0`; the python package also links the renderer natively with its PNG (resvg and its crates, the font Inter) and is under `MIT AND BSD-3-Clause AND LGPL-2.1-or-later AND Apache-2.0 AND BSD-2-Clause AND Zlib AND Unicode-3.0 AND OFL-1.1`. `THIRD_PARTY.md` has the versions, the commits of the submodules, the license texts and how to rebuild `engine.wasm` with a modified KLU or BTF; `sbmlsim-core runtime -o DIR` writes it next to `engine.wasm` and `mathlib.wasm`, and `sbmlsim_host::THIRD_PARTY_NOTICES` is its text.
