<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/matthiaskoenig/sbmlsim-core/develop/docs/images/brand/logo-dark.svg">
  <img src="https://raw.githubusercontent.com/matthiaskoenig/sbmlsim-core/develop/docs/images/brand/logo.svg" width="438" height="96" alt="sbmlsim-core">
</picture>

# sbmlsim-core

[![ci](https://github.com/matthiaskoenig/sbmlsim-core/actions/workflows/ci.yml/badge.svg)](https://github.com/matthiaskoenig/sbmlsim-core/actions/workflows/ci.yml)
[![docs](https://github.com/matthiaskoenig/sbmlsim-core/actions/workflows/docs.yml/badge.svg)](https://matthiaskoenig.github.io/sbmlsim-core/)
[![PyPI](https://img.shields.io/pypi/v/sbmlsim-core.svg?logo=pypi&logoColor=white&label=PyPI)](https://pypi.org/project/sbmlsim-core/)
[![npm](https://img.shields.io/npm/v/sbmlsim-core.svg?logo=npm&logoColor=white&label=npm)](https://www.npmjs.com/package/sbmlsim-core)
[![python](https://img.shields.io/pypi/pyversions/sbmlsim-core.svg?logo=python&logoColor=white&label=python)](https://pypi.org/project/sbmlsim-core/)
[![license](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

An SBML to WebAssembly compiler and a CVODE/IDA simulation engine with its own sparse direct solver, written in Rust. It compiles an SBML core model of any level and version into a WebAssembly module and simulates it with the same `engine.wasm` in wasmtime, Node and browsers, with bitwise identical results on every host. The python wheel and Rust also run models as native code, compiled in the process by a JIT. It is the simulation core of [sbmlsim](https://matthiaskoenig.github.io/sbmlsim/): the semantics are those of sbmlsim (PEtab v2), the integrator and solvers those of libroadrunner.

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
| Parameter optimization | [Fitting](docs/fitting.md), [Fit problems](docs/fitproblem.md), [PEtab](docs/petab.md), [PEtab SciML](docs/petab_sciml.md), the [PEtab dashboard](https://petab.de/) in the browser |
| Uncertainty quantification | [Sensitivity analysis](docs/sensitivity.md), [Sampling](docs/sampling.md), [Uncertainty](docs/uncertainty.md), [Statistics](docs/stats.md) |
| Figures | [Figures](docs/plot.md), [Charts](docs/chart.md) |
| Hosts | [Python](docs/python.md), [JavaScript](docs/javascript.md), [Rust](docs/rust.md) |
| Testing | [Benchmarks](docs/benchmarks.md), [Test suite](docs/testsuite.md): 1754 of 1789 cases of the SBML Test Suite pass |

[sbmlsim-compare](https://github.com/matthiaskoenig/sbmlsim-compare) compares the engine with libroadrunner, COPASI, AMICI and OpenCOR ([dashboard](https://matthiaskoenig.github.io/sbmlsim-compare/dashboard/)).

The [PEtab dashboard](https://petab.de/) ([documentation](https://petab.de/docs/), [matthiaskoenig/petab](https://github.com/matthiaskoenig/petab)) explores and fits PEtab problems in the browser on the npm package of sbmlsim-core.

## Development

```bash
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-features          # builds engine.wasm, needs WASI_SDK_PATH
node --test js/test
```

The full set of checks and the python package tests are in [Installation](docs/installation.md#checks) and [CONTRIBUTING.md](CONTRIBUTING.md#continuous-integration).

## Libraries and technology

- **Rust workspace.** Every part is a crate of one [Rust](https://www.rust-lang.org) workspace (`crates/`, the toolchain pinned in `rust-toolchain.toml`), so the python package, the JavaScript package, the command line and the pages run the same implementation.
- **From SBML to code.** The reader parses SBML with [roxmltree](https://github.com/RazrFalcon/roxmltree) into one model representation, which the compiler emits as a WebAssembly module (`model.wasm`, with [wasm-encoder](https://github.com/bytecodealliance/wasm-tools)) or as native code: compiled in the process by a JIT with [Cranelift](https://github.com/bytecodealliance/wasmtime/tree/main/cranelift), the default of the python package and Rust, or as C built with the C compiler of the machine and loaded ([libloading](https://github.com/nagisa/rust_libloading)), with the same bits. [MiniJinja](https://github.com/mitsuhiko/minijinja) renders the ODE exports.
- **Integration.** [SUNDIALS](https://github.com/LLNL/sundials) CVODES (ODEs with forward sensitivities) and IDA (DAEs), with the sparse direct solver of `crates/sparse-lu` (block triangular form, left-looking LU with threshold partial pivoting, refactorization on the kept pivot sequence; the ordering AMD of [SuiteSparse](https://github.com/DrTimothyAldenDavis/SuiteSparse), ported to Rust), built into `engine.wasm` with [wasi-sdk](https://github.com/WebAssembly/wasi-sdk) and natively with the C compiler. The math of the models is `mathlib.wasm` ([libm](https://github.com/rust-lang/compiler-builtins/tree/main/libm) and ports of ARM optimized-routines), so every host computes the same bits.
- **Hosts.** Natively [Wasmtime](https://github.com/bytecodealliance/wasmtime) runs the modules (`sbmlsim-host`, the command line) and batches run on [rayon](https://github.com/rayon-rs/rayon) threads. In Node and browsers the JavaScript host (plain ES modules, no npm dependencies) runs the same modules on a pool of workers (`js/pool.mjs`); `compiler.wasm` compiles SBML and fits PEtab problems in a page, `plot.wasm` draws the figures. The python package is a [PyO3](https://github.com/PyO3/pyo3) extension with [rust-numpy](https://github.com/PyO3/rust-numpy), built with [maturin](https://github.com/PyO3/maturin), which runs the models as native code.
- **Analyses.** [PEtab](https://petab.readthedocs.io) v2 problems, fits (the trust region reflective and the differential evolution of scipy, reimplemented, and the optimizers of [basin](https://github.com/jolars/basin) [4.2.1](https://github.com/jolars/basin/releases/tag/v4.2.1), [Larsson 2026](https://doi.org/10.48550/arXiv.2608.11279)), profile likelihoods and identifiability, Markov chain Monte Carlo (adaptive Metropolis, parallel tempering, the affine-invariant ensemble and, in the native hosts, the No-U-Turn sampler of [nuts-rs](https://github.com/pymc-devs/nuts-rs)), global sensitivity analysis (Saltelli, extended FAST, Morris), scans and sampling, polynomial chaos and the statistics of a fit; the non-compartmental analysis of [pkpdutils-core](https://github.com/matthiaskoenig/pkpdutils-core). JSON contracts ([serde](https://serde.rs)) connect every host.
- **Figures.** [charton](https://github.com/wangjiawen2013/charton) lays out SVG; the python package rasterizes PNG with [resvg](https://github.com/linebender/resvg) and the bundled fonts Inter, Noto Sans Mono and Noto Sans Math.

### Dependencies

The main third-party code, with the versions of `Cargo.lock`, `third_party` and the package files of this revision, and where it ships: in the python wheel, in the npm package (the WebAssembly modules, which the wheel embeds as well) or only in builds from source. [THIRD_PARTY.md](THIRD_PARTY.md) has the notices and license texts.

| Dependency | Used for | Ships in | Version | License |
| --- | --- | --- | --- | --- |
| [SUNDIALS](https://github.com/LLNL/sundials) (CVODES, IDA) | the integrators; submodule `third_party/sundials` | wheel, npm | 7.9.0 | BSD-3-Clause |
| [SuiteSparse](https://github.com/DrTimothyAldenDavis/SuiteSparse) (AMD) | the fill-reducing ordering of the sparse direct solver; ported to Rust in `crates/sparse-lu/src/amd.rs` | wheel, npm | 7.14.1 (AMD 3.3.4) | BSD-3-Clause |
| [wasi-libc](https://github.com/WebAssembly/wasi-libc) of [wasi-sdk](https://github.com/WebAssembly/wasi-sdk) | the C library of `engine.wasm` and `plot.wasm`; wasi-sdk is the C toolchain of the modules | wheel, npm | wasi-sdk 35.0 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT, parts of musl MIT |
| [Rust standard library](https://github.com/rust-lang/rust) | every crate | wheel, npm | `rust-toolchain.toml` | MIT OR Apache-2.0 |
| [ARM optimized-routines](https://github.com/ARM-software/optimized-routines) | `exp`, `log`, `pow` of `mathlib.wasm`, ported to Rust | wheel, npm | commit 20859d3 | MIT OR Apache-2.0 WITH LLVM-exception, used under MIT |
| [basin](https://github.com/jolars/basin) | the optimizers of a fit besides the trust region and the differential evolution | wheel, npm | [4.2.1](https://github.com/jolars/basin/releases/tag/v4.2.1) | MIT OR Apache-2.0 |
| [nuts-rs](https://github.com/pymc-devs/nuts-rs) | the No-U-Turn sampler of the posterior of a fit | wheel | 0.19.1 | MIT |
| [libm](https://github.com/rust-lang/compiler-builtins/tree/main/libm) | the portable math of `mathlib.wasm`, the statistics, the sensitivity analysis and the fit | wheel, npm | 0.2.16 | MIT |
| [serde](https://github.com/serde-rs/serde), [serde_json](https://github.com/serde-rs/json) | the JSON contracts (`model/2`, `simulation/1`, `fit/1`, ...) | wheel, npm | 1.0.230, 1.0.157 | MIT OR Apache-2.0 |
| [charton](https://github.com/wangjiawen2013/charton) | the SVG of the figures | wheel, npm | 0.10.1 | Apache-2.0 |
| [MiniJinja](https://github.com/mitsuhiko/minijinja), [roxmltree](https://github.com/RazrFalcon/roxmltree) | the templates of the ODE exports, the XML of SBML | wheel, npm | 3.1.0, 0.21.3 | Apache-2.0, MIT OR Apache-2.0 |
| [pkpdutils-core](https://github.com/matthiaskoenig/pkpdutils-core) | the non-compartmental (PK) analysis of the scans and the fit | wheel, npm | 0.7.1 | MIT |
| [rayon](https://github.com/rayon-rs/rayon) | the threads of a batch, of the starts of a fit and of the analyses | wheel | 1.12.0 | MIT OR Apache-2.0 |
| [PyO3](https://github.com/PyO3/pyo3), [rust-numpy](https://github.com/PyO3/rust-numpy), [pythonize](https://github.com/davidhewitt/pythonize) | the python extension `sbmlsim_core._core` and its arrays | wheel | 0.30.1, 0.30.0, 0.30.0 | MIT OR Apache-2.0, BSD-2-Clause, MIT |
| [resvg](https://github.com/linebender/resvg), [tiny-skia](https://github.com/linebender/tiny-skia) and their crates | the PNG of the figures | wheel | 0.51.0, 0.12.0 | Apache-2.0 OR MIT, BSD-3-Clause; the others below |
| Inter, Noto Sans Mono, Noto Sans Math | the fonts of the PNG | wheel | 4.001, 2.006, 2.001 | OFL-1.1 |
| [mimalloc](https://github.com/microsoft/mimalloc) | the allocator of the python extension (not on macOS) | wheel | 2.3.2 (crate 0.1.52) | MIT |
| Sobol' direction numbers of [Joe and Kuo](https://web.maths.unsw.edu.au/~fkuo/sobol/) | the designs of the sensitivity analysis | wheel | new-joe-kuo-6.21201 | BSD-3-Clause |
| [NumPy](https://numpy.org) | the arrays of the results, the one runtime dependency of the wheel (installed, not shipped) | | >=1.16.0 | BSD-3-Clause |
| [Wasmtime](https://github.com/bytecodealliance/wasmtime) | runs the modules in the native hosts (`sbmlsim-host` with `wasm-runtime`, the command line) | source builds | 52.0.1 | Apache-2.0 WITH LLVM-exception |
| [Zstandard](https://github.com/facebook/zstd) ([zstd](https://github.com/gyscos/zstd-rs)) | the compression of the compilation cache of Wasmtime | source builds | 1.6.0 (crate 0.14.6) | BSD-3-Clause |
| [option-ext](https://github.com/soc/option-ext), [directories](https://github.com/soc/directories-rs) | the directory of the compilation cache of Wasmtime | source builds | 0.2.0, 6.0.0 | MPL-2.0, MIT OR Apache-2.0 |
| [maturin](https://github.com/PyO3/maturin), esbuild, linkedom | build the wheel, the inline build of the JavaScript host, the DOM of its tests (build and test time only) | | >=1.16, 0.28.2, 0.18.15 | MIT OR Apache-2.0, MIT, ISC |


### Licenses of every third-party crate

Every crate compiled into the wheel (the extension, for every platform, and the modules it embeds) and into the npm package (`engine.wasm`, `mathlib.wasm`, `compiler.wasm`, `plot.wasm`), from `Cargo.lock` without build dependencies and procedural macros. `python3 scripts/third_party.py --write` writes the table and CI checks it.

<!-- third-party crates: written by scripts/third_party.py, do not edit -->
| License | Ships in | Crates |
| --- | --- | --- |
| MIT OR Apache-2.0 | wheel, npm | base64 0.23.1, basin 4.2.1, bitflags 2.13.2, block-buffer 0.12.3, cfg-if 1.0.5, cobs 0.3.0, crypto-common 0.2.2, deranged 0.5.9, digest 0.11.3, dyn-clone 1.0.20, hashbrown 0.17.2, hdf5-pure 0.48.0, hdf5-pure-core 0.48.0, hdf5-pure-filter 0.48.0, hdf5-pure-format 0.48.0, hdf5-pure-space 0.48.0, hybrid-array 0.4.16, itoa 1.0.19, leb128fmt 0.1.0, num-complex 0.4.6, num-conv 0.2.2, num-traits 0.2.19, postcard 1.2.0, powerfmt 0.2.1, ppv-lite86 0.2.21, rand 0.10.5, rand_chacha 0.10.1, rand_core 0.10.1, rand_distr 0.6.0, rand_pcg 0.10.3, ref-cast 1.0.27, regex 1.13.2, regex-automata 0.4.19, regex-syntax 0.8.12, roxmltree 0.21.3, serde 1.0.230, serde_core 1.0.230, serde_json 1.0.157, serde_norway 0.9.42, serde_path_to_error 0.1.20, sha1 0.11.0, sha2 0.11.3, thiserror 2.0.24, time 0.3.55, time-core 0.1.9, typenum 1.20.1 |
| MIT OR Apache-2.0 | wheel | allocator-api2 0.2.22, anyhow 1.0.105, arbitrary 1.5.0, arrayvec 0.7.9, bumpalo 3.20.4, chacha20 0.10.2, chrono 0.4.46, cpufeatures 0.3.2, crc32fast 1.5.6, crossbeam-deque 0.8.8, crossbeam-epoch 0.9.21, crossbeam-utils 0.8.23, data-url 0.3.2, either 1.19.0, errno 0.3.15, fdeflate 0.3.7, flate2 1.1.11, font-types 0.12.7, generativity 1.2.1, getrandom 0.4.4, gif 0.14.2, gimli 0.33.0, hashbrown 0.16.1, image-webp 0.2.5, itertools 0.15.0, js-sys 0.3.108, libc 0.2.192, log 0.4.35, md-5 0.11.0, memmap2 0.9.12, ndarray 0.17.2, num-bigint 0.4.8, num-integer 0.1.47, num-rational 0.4.2, once_cell 1.21.4, png 0.18.1, polycool 0.4.0, pyo3 0.30.1, pyo3-ffi 0.30.1, rayon 1.12.0, rayon-core 1.13.0, read-fonts 0.47.0, siphasher 1.0.6, skrifa 0.50.0, smallvec 1.16.7, stable_deref_trait 1.2.1, tempfile 3.27.0, unicode-bidi 0.3.18, unicode-script 0.5.9, wasm-bindgen 0.2.131, wasm-bindgen-shared 0.2.131, weezl 0.1.12, windows-link 0.101.0, windows-link 0.2.1, windows-sys 0.101.0, windows-sys 0.52.0, windows-sys 0.61.2, windows-targets 0.52.6, windows_aarch64_gnullvm 0.52.6, windows_aarch64_msvc 0.52.6, windows_i686_gnu 0.52.6, windows_i686_gnullvm 0.52.6, windows_i686_msvc 0.52.6, windows_x86_64_gnu 0.52.6, windows_x86_64_gnullvm 0.52.6, windows_x86_64_msvc 0.52.6 |
| MIT | wheel, npm | libm 0.2.16, pkpdutils-abi (git) 0.7.1, pkpdutils-core (git) 0.7.1, pkpdutils-units (git) 0.7.1, schemars 1.2.3, unsafe-libyaml-norway 0.2.15, zmij 1.0.23 |
| MIT | wheel | color_quant 1.1.0, dyn-stack 0.13.2, equator 0.2.2, equator 0.6.0, faer 0.24.4, faer-traits 0.24.0, float-cmp 0.9.0, fontdb 0.24.0, gemm 0.19.0, gemm-c32 0.19.0, gemm-c64 0.19.0, gemm-common 0.19.0, gemm-f32 0.19.0, gemm-f64 0.19.0, harfrust 0.16.2, imagesize 0.15.0, libmimalloc-sys 0.1.49, mimalloc 0.1.52, nano-gemm 0.2.2, nano-gemm-c32 0.2.1, nano-gemm-c64 0.2.1, nano-gemm-core 0.2.1, nano-gemm-f32 0.2.1, nano-gemm-f64 0.2.1, nuts-rs 0.19.1, nuts-storable 0.3.0, pico-args 0.5.0, pulp 0.22.3, pulp-wasm-simd-flag 0.1.1, pythonize 0.30.0, qd 0.8.0, raw-cpuid 11.6.0, reborrow 0.5.5, region 3.0.2, rgb 0.8.53, simd-adler32 0.3.10, strict-num 0.1.1, tokio 1.55.0, xmlwriter 0.1.0 |
| Apache-2.0 OR MIT | wheel, npm | const-oid 0.10.3, equivalent 1.0.3, indexmap 2.15.0 |
| Apache-2.0 OR MIT | wheel | fastrand 2.5.0, fearless_simd 1.4.0, filtra 0.1.1, filtra_core 0.1.1, filtra_kernels 0.1.1, filtra_types 0.1.1, kurbo 0.13.2, pin-project-lite 0.2.19, portable-atomic 1.15.0, portable-atomic-util 0.2.8, resvg 0.51.0, rustc-hash 2.1.5, simplecss 0.2.2, svgtypes 0.16.2, usvg 0.51.0 |
| Apache-2.0 WITH LLVM-exception | wheel | cranelift-assembler-x64 0.139.1, cranelift-bforest 0.139.1, cranelift-bitset 0.139.1, cranelift-codegen 0.139.1, cranelift-codegen-shared 0.139.1, cranelift-control 0.139.1, cranelift-entity 0.139.1, cranelift-frontend 0.139.1, cranelift-jit 0.139.1, cranelift-module 0.139.1, cranelift-native 0.139.1, regalloc2 0.15.4, target-lexicon 0.13.6, wasmtime-internal-core 52.0.1, wasmtime-internal-jit-icache-coherence 52.0.1 |
| MIT/Apache-2.0 | wheel | bitflags 1.3.2, matrixmultiply 0.3.11, quick-error 2.0.1, rawpointer 0.2.1, unicode-vo 0.1.0 |
| Unlicense OR MIT | wheel, npm | aho-corasick 1.1.5, byteorder 1.5.1, memchr 2.8.4 |
| Unlicense OR MIT | wheel | byteorder-lite 0.1.0 |
| Apache-2.0 | wheel, npm | charton 0.10.1, minijinja 3.1.0, minijinja-contrib 3.1.0 |
| Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | wheel, npm | wasm-encoder 0.264.0 |
| Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | wheel | linux-raw-sys 0.12.1, rustix 1.1.7 |
| Zlib | wheel | foldhash 0.2.0, slotmap 1.1.1, zlib-rs 0.6.10 |
| BSD-2-Clause | wheel | arrayref 0.3.9, numpy 0.30.0 |
| BSD-2-Clause OR MIT OR Apache-2.0 | wheel | mach2 0.4.3, mach2 0.6.0 |
| BSD-3-Clause | wheel | tiny-skia 0.12.0, tiny-skia-path 0.12.0 |
| MIT OR Apache-2.0 OR Zlib | wheel | zune-core 0.5.6, zune-jpeg 0.5.19 |
| MIT OR Zlib OR Apache-2.0 | wheel | miniz_oxide 0.8.9, miniz_oxide 0.9.1 |
| Unicode-3.0 | wheel | yoke 0.8.4, zerofrom 0.1.8 |
| Zlib OR Apache-2.0 OR MIT | wheel | bytemuck 1.25.2, tinyvec 1.13.3 |
| (MIT OR Apache-2.0) AND Unicode-3.0 | wheel | unicode-ident 1.0.27 |
| 0BSD OR MIT OR Apache-2.0 | wheel | adler2 2.0.1 |
| Apache-2.0 / MIT | wheel | fnv 1.0.7 |
| Apache-2.0 OR BSL-1.0 | wheel, npm | ryu 1.0.23 |
| Apache-2.0 OR GPL-2.0-only | wheel | self_cell 1.3.0 |
| BSD-2-Clause OR Apache-2.0 OR MIT | wheel, npm | zerocopy 0.8.66 |
| ISC | wheel | libloading 0.9.1 |
| MIT OR Apache-2.0 OR LGPL-2.1-or-later | wheel | r-efi 7.2.0 |
<!-- end of the third-party crates -->

## How to cite

sbmlsim-core has no publication of its own. When you use it, please cite the standards and the methods it runs; [References](docs/references.md) lists them with every other method of the pages:

- SBML, the format of the models: [Hucka et al. 2003](docs/references.md#hucka2003), [Keating et al. 2020](docs/references.md#keating2020).
- SUNDIALS, whose CVODES and IDA integrate every simulation: [Hindmarsh et al. 2005](docs/references.md#hindmarsh2005), [Gardner et al. 2022](docs/references.md#gardner2022); with forward sensitivities also [Serban and Hindmarsh 2005](docs/references.md#serban2005).
- PEtab, when you run PEtab problems: [Schmiester et al. 2021](docs/references.md#schmiester2021) and, for PEtab v2, [Pathirana et al. 2026a](docs/references.md#pathirana2026a); for a model selection PEtab Select, [Pathirana et al. 2026b](docs/references.md#pathirana2026b).
- sbmlsim, when you run sbmlsim-core through it: [sbmlsim](docs/references.md#sbmlsim).
- basin, when you fit with an optimizer of basin (every optimizer but the trust region and the differential evolution): [Larsson 2026](docs/references.md#larsson2026) and the software, [basin 4.2.1](docs/references.md#basin) ([github.com/jolars/basin](https://github.com/jolars/basin)).
- nuts-rs, when you sample a posterior with the No-U-Turn sampler: [Hoffman and Gelman 2014](docs/references.md#hoffman2014) and the software, [nuts-rs 0.19.1](docs/references.md#nutsrs) ([github.com/pymc-devs/nuts-rs](https://github.com/pymc-devs/nuts-rs)).
- The methods of the analyses you run, such as the optimizer of a fit, the sampler of a posterior or the design and estimator of a sensitivity analysis, as their pages cite them.

## License

The code of sbmlsim-core is MIT licensed (`LICENSE`), and its packages declare `MIT`: the crates (`Cargo.toml`; `MIT AND BSD-3-Clause` for `sbmlsim-sparse-lu`, which contains the port of AMD), the python package (`pyproject.toml`) and the npm package (`package.json`). The wheel and the npm package also contain the third-party code of the tables above, which keeps its own licenses. Both ship `THIRD_PARTY.md` with its notices and license texts (the wheel as a license file, the npm package as `runtime/THIRD_PARTY.md`), as those licenses ask of a binary distribution: BSD-3-Clause (SUNDIALS, AMD, tiny-skia) to reproduce its notice, Apache-2.0 a copy of the license, and MIT, BSD-2-Clause, Unicode-3.0 and OFL-1.1 their notices. `sbmlsim-core runtime -o DIR` writes `THIRD_PARTY.md` next to the modules, and `sbmlsim_host::THIRD_PARTY_NOTICES` is its text. SUNDIALS is compiled with patches of `crates/csolvers/build.rs`: one of its root finding and one of the weights of the sensitivities, which change results, and three which fuse vector operations of CVODES without changing a bit (see `THIRD_PARTY.md`).
